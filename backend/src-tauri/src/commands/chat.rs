// ============================================================================
// FILE SUMMARY: Chat lifecycle & streaming turn IPC commands (`get_app_info`,
// `send_message`, `cancel_turn`, `list_chats`, `create_chat`, `get_chat`,
// `toggle_pin_chat`, `delete_chat`) hydrating persisted messages with live
// `openAllowed` citation flags and per-response `ProvenanceDto` badges.
// CONNECTIONS:
//   - Invoked by: frontend/src/shared/lib/tauriClient.ts and
//     frontend/src/features/chat/useChatStore.ts.
//   - Calls: src-tauri/src/orchestrator/{engine,verifier}.rs and
//     crates/storage/src/repo/chats_repo.rs.
// ============================================================================

use crate::error::AppError;
use crate::orchestrator::engine::run_chat_turn;
use crate::orchestrator::verifier::{
    check_local_file_freshness, is_executable_or_active_content,
};
use crate::orchestrator::{ChatStreamEvent, ProvenanceDto, SourceCardDto};
use crate::ollama_runtime::catalog::default_recommended_model_id;
use crate::state::AppState;
use serde::Serialize;
use std::path::Path;
use storage::repo::chats_repo::{
    create_chat as db_create_chat, delete_chat_cascade, get_chat_detail,
    list_chats as db_list_chats, toggle_pin_chat as db_toggle_pin, ChatDetail, ChatSummary,
};
use storage::repo::settings_repo::get_setting_string;
use storage::StoragePools;
use tauri::ipc::Channel;
use tauri::State;

pub const IPC_API_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoDto {
    pub api_version: u32,
    pub version: String,
    pub os: String,
    pub recovered_from_backup: Option<String>,
    pub index_was_rebuilt: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredMessageDto {
    pub seq: i64,
    pub id: String,
    pub chat_id: String,
    pub role: String,
    pub content: String,
    pub origin_tag: String,
    pub lane: String,
    pub status: String,
    pub scrubbed: bool,
    pub token_count: i64,
    pub created_at: i64,
    pub provenance: Option<ProvenanceDto>,
    pub sources: Vec<SourceCardDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatDetailDto {
    pub chat: ChatSummary,
    pub messages: Vec<StoredMessageDto>,
}

fn hydrate_chat_detail_dto(pools: &StoragePools, detail: ChatDetail) -> ChatDetailDto {
    // hydrate_chat_detail_dto() enriches stored messages with parsed ProvenanceDto and live openAllowed citation flags
    // Called from: create_chat() and get_chat() in backend/src-tauri/src/commands/chat.rs
    // Connects to: check_local_file_freshness() and is_executable_or_active_content() in verifier.rs
    let messages = detail
        .messages
        .into_iter()
        .map(|m| {
            let provenance = if m.provenance_json.trim().is_empty() {
                None
            } else {
                serde_json::from_str::<ProvenanceDto>(&m.provenance_json).ok()
            };
            let sources = m
                .sources
                .into_iter()
                .map(|s| {
                    let (stale, offline, open_allowed) = if s.source_type == "local_file" {
                        let (st, off) =
                            check_local_file_freshness(pools, &s.location, s.path_key.as_deref());
                        let allow = !is_executable_or_active_content(Path::new(&s.location));
                        (st, off, allow)
                    } else {
                        (false, false, true)
                    };
                    SourceCardDto {
                        source_id: s.source_id,
                        citation_num: s.citation_num,
                        source_type: s.source_type,
                        title: s.title,
                        location: s.location,
                        locator_detail: s.locator_detail,
                        snippet: s.snippet,
                        quote_span: s.quote_span,
                        support_level: s.support_level,
                        stale,
                        offline,
                        open_allowed,
                    }
                })
                .collect();

            StoredMessageDto {
                seq: m.seq,
                id: m.id,
                chat_id: m.chat_id,
                role: m.role,
                content: m.content,
                origin_tag: m.origin_tag,
                lane: m.lane,
                status: m.status,
                scrubbed: m.scrubbed,
                token_count: m.token_count,
                created_at: m.created_at,
                provenance,
                sources,
            }
        })
        .collect();

    ChatDetailDto {
        chat: detail.chat,
        messages,
    }
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppInfoDto {
    // get_app_info() returns IPC contract apiVersion, app version, OS, and DB recovery notices (§7.2)
    // Called from: frontend/src/app/App.tsx on initial mount
    // Connects to: AppState.pools recovery status flags
    AppInfoDto {
        api_version: IPC_API_VERSION,
        version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        recovered_from_backup: state.pools.app_recovered_from_backup.clone(),
        index_was_rebuilt: state.pools.index_was_rebuilt,
    }
}

#[tauri::command]
pub async fn send_message(
    state: State<'_, AppState>,
    chat_id: String,
    prompt: String,
    scope: String,
    on_event: Channel<ChatStreamEvent>,
) -> Result<(), AppError> {
    // send_message() registers a turn CancellationToken and runs the Two-Lane orchestrator streaming to on_event
    // Called from: frontend/src/shared/lib/tauriClient.ts (streamChatTurn)
    // Connects to: run_chat_turn() in backend/src-tauri/src/orchestrator/engine.rs
    if let Some((_, prev)) = state.active_turns.remove(&chat_id) {
        prev.cancel();
    }
    let cancel = state.app_cancel.child_token();
    state.active_turns.insert(chat_id.clone(), cancel.clone());

    let result = run_chat_turn(&state, &chat_id, &prompt, &scope, cancel, on_event.clone()).await;
    state.active_turns.remove(&chat_id);

    if let Err(err) = &result {
        let _ = on_event.send(ChatStreamEvent::TurnError {
            message: err.to_string(),
            recoverable: true,
        });
    }
    result
}

#[tauri::command]
pub fn cancel_turn(state: State<'_, AppState>, chat_id: String) {
    // cancel_turn() aborts an active generation stream immediately when user clicks Stop
    // Called from: frontend/src/features/chat/Composer.tsx
    // Connects to: AppState.active_turns CancellationToken
    if let Some((_, tok)) = state.active_turns.remove(&chat_id) {
        tok.cancel();
    }
}

#[tauri::command]
pub fn list_chats(
    state: State<'_, AppState>,
    search_query: Option<String>,
) -> Result<Vec<ChatSummary>, AppError> {
    // list_chats() returns pinned and recent chats optionally filtered by FTS5 chat history
    // Called from: frontend/src/features/chat/useChatStore.ts
    // Connects to: storage::repo::chats_repo::list_chats()
    Ok(db_list_chats(&state.pools, search_query.as_deref())?)
}

#[tauri::command]
pub fn create_chat(
    state: State<'_, AppState>,
    local_model: Option<String>,
) -> Result<ChatDetailDto, AppError> {
    // create_chat() creates and persists a fresh untainted chat session
    // Called from: frontend/src/features/chat/useChatStore.ts
    // Connects to: storage::repo::chats_repo::{create_chat,get_chat_detail} and hydrate_chat_detail_dto()
    let model = local_model
        .filter(|s| !s.trim().is_empty())
        .or_else(|| get_setting_string(&state.pools, "local_model").ok().flatten())
        .unwrap_or_else(default_recommended_model_id);
    let summary = db_create_chat(&state.pools, "New Chat", &model, "local", "")?;
    let detail = get_chat_detail(&state.pools, &summary.id)?;
    Ok(hydrate_chat_detail_dto(&state.pools, detail))
}

#[tauri::command]
pub fn get_chat(state: State<'_, AppState>, chat_id: String) -> Result<ChatDetailDto, AppError> {
    // get_chat() loads full messages, verified citation cards (with openAllowed), provenance badges, and laneTaint
    // Called from: frontend/src/features/chat/useChatStore.ts
    // Connects to: storage::repo::chats_repo::get_chat_detail() and hydrate_chat_detail_dto()
    let detail = get_chat_detail(&state.pools, &chat_id)?;
    Ok(hydrate_chat_detail_dto(&state.pools, detail))
}

#[tauri::command]
pub fn toggle_pin_chat(
    state: State<'_, AppState>,
    chat_id: String,
    pinned: bool,
) -> Result<(), AppError> {
    // toggle_pin_chat() pins or unpins a saved chat so it stays at the top across reboots
    // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
    // Connects to: storage::repo::chats_repo::toggle_pin_chat()
    Ok(db_toggle_pin(&state.pools, &chat_id, pinned)?)
}

#[tauri::command]
pub fn delete_chat(state: State<'_, AppState>, chat_id: String) -> Result<(), AppError> {
    // delete_chat() deletes a chat and cascades messages, FTS5 entries, memories, sources, and per-chat rules
    // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
    // Connects to: storage::repo::chats_repo::delete_chat_cascade()
    if let Some((_, tok)) = state.active_turns.remove(&chat_id) {
        tok.cancel();
    }
    Ok(delete_chat_cascade(&state.pools, &chat_id)?)
}
