// ============================================================================
// FILE SUMMARY: Chat lifecycle & streaming turn IPC commands (`get_app_info`,
// `send_message`, `cancel_turn`, `list_chats`, `create_chat`, `get_chat`,
// `toggle_pin_chat`, `delete_chat`) matching §7.2 of architecture.md.
// CONNECTIONS:
//   - Invoked by: frontend/src/shared/lib/tauriClient.ts and
//     frontend/src/features/chat/{useChatStore,useChatStream}.ts.
//   - Calls: src-tauri/src/orchestrator/engine.rs and
//     crates/storage/src/repo/chats_repo.rs.
// ============================================================================

use crate::error::AppError;
use crate::orchestrator::engine::run_chat_turn;
use crate::orchestrator::ChatStreamEvent;
use crate::sidecar::default_recommended_model_id;
use crate::state::AppState;
use serde::Serialize;
use storage::repo::chats_repo::{
    create_chat as db_create_chat, delete_chat_cascade, get_chat_detail, list_chats as db_list_chats,
    toggle_pin_chat as db_toggle_pin, ChatDetail, ChatSummary,
};
use storage::repo::settings_repo::get_setting_string;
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
    // Called from: frontend/src/features/chat/useChatStream.ts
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
    // Called from: frontend/src/features/chat/ChatSidebar.tsx
    // Connects to: storage::repo::chats_repo::list_chats()
    Ok(db_list_chats(&state.pools, search_query.as_deref())?)
}

#[tauri::command]
pub fn create_chat(
    state: State<'_, AppState>,
    local_model: Option<String>,
    web_summarizer: Option<String>,
) -> Result<ChatDetail, AppError> {
    // create_chat() creates and persists a fresh untainted chat session
    // Called from: frontend/src/features/chat/{ChatSidebar,useChatStore}.ts
    // Connects to: storage::repo::chats_repo::{create_chat,get_chat_detail}
    let model = local_model
        .filter(|s| !s.trim().is_empty())
        .or_else(|| get_setting_string(&state.pools, "local_model").ok().flatten())
        .unwrap_or_else(default_recommended_model_id);
    let web_sum = web_summarizer
        .filter(|s| !s.trim().is_empty())
        .or_else(|| get_setting_string(&state.pools, "web_summarizer").ok().flatten())
        .unwrap_or_else(|| "local".to_string());
    let summary = db_create_chat(&state.pools, "New Chat", &model, &web_sum, "gemini-2.5-flash")?;
    Ok(get_chat_detail(&state.pools, &summary.id)?)
}

#[tauri::command]
pub fn get_chat(state: State<'_, AppState>, chat_id: String) -> Result<ChatDetail, AppError> {
    // get_chat() loads full messages, verified citation cards, and laneTaint badge for a chat
    // Called from: frontend/src/features/chat/useChatStore.ts
    // Connects to: storage::repo::chats_repo::get_chat_detail()
    Ok(get_chat_detail(&state.pools, &chat_id)?)
}

#[tauri::command]
pub fn toggle_pin_chat(
    state: State<'_, AppState>,
    chat_id: String,
    pinned: bool,
) -> Result<(), AppError> {
    // toggle_pin_chat() pins or unpins a saved chat so it stays at the top across reboots
    // Called from: frontend/src/features/chat/ChatSidebar.tsx
    // Connects to: storage::repo::chats_repo::toggle_pin_chat()
    Ok(db_toggle_pin(&state.pools, &chat_id, pinned)?)
}

#[tauri::command]
pub fn delete_chat(state: State<'_, AppState>, chat_id: String) -> Result<(), AppError> {
    // delete_chat() wipes a chat via ON DELETE CASCADE + secure_delete zeroing + WAL truncation
    // Called from: frontend/src/features/chat/ChatSidebar.tsx
    // Connects to: storage::repo::chats_repo::delete_chat_cascade()
    if let Some((_, tok)) = state.active_turns.remove(&chat_id) {
        tok.cancel();
    }
    Ok(delete_chat_cascade(&state.pools, &chat_id)?)
}
