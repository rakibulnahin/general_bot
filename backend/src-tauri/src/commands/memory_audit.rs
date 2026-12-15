// ============================================================================
// FILE SUMMARY: Per-Chat Memory Inspector & Audit Log IPC commands
// (`get_chat_memories`, `delete_chat_memory`, `get_chat_audit_log`) and
// user feedback command (`submit_feedback`).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/memory-audit/{MemoryDrawer,AuditLogDrawer}.tsx
//     and frontend/src/features/chat/FeedbackBar.tsx.
//   - Calls: crates/storage/src/repo/{chats_repo,audit_repo,feedback_repo}.rs.
// ============================================================================

use crate::error::AppError;
use crate::state::AppState;
use serde::Serialize;
use storage::repo::audit_repo::{list_chat_audit_events, AuditEventRow};
use storage::repo::chats_repo::{
    delete_chat_memory as db_del_mem, get_chat_summaries, list_chat_memories, ChatMemoryRow,
};
use tauri::State;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMemoriesDto {
    pub summary_public: String,
    pub summary_local: String,
    pub facts: Vec<ChatMemoryRow>,
}

#[tauri::command]
pub fn get_chat_memories(
    state: State<'_, AppState>,
    chat_id: String,
) -> Result<ChatMemoriesDto, AppError> {
    // get_chat_memories() loads split public/local rolling summaries and origin-badged facts for MemoryDrawer.tsx
    // Called from: frontend/src/features/memory-audit/MemoryDrawer.tsx
    // Connects to: storage::repo::chats_repo::{get_chat_summaries,list_chat_memories}
    let (summary_public, summary_local) = get_chat_summaries(&state.pools, &chat_id)?;
    let facts = list_chat_memories(&state.pools, &chat_id)?;
    Ok(ChatMemoriesDto {
        summary_public,
        summary_local,
        facts,
    })
}

#[tauri::command]
pub fn delete_chat_memory(
    state: State<'_, AppState>,
    memory_id: String,
) -> Result<(), AppError> {
    // delete_chat_memory() deletes one stored memory item and checkpoints WAL
    // Called from: frontend/src/features/memory-audit/MemoryDrawer.tsx
    // Connects to: storage::repo::chats_repo::delete_chat_memory()
    Ok(db_del_mem(&state.pools, &memory_id)?)
}

#[tauri::command]
pub fn get_chat_audit_log(
    state: State<'_, AppState>,
    chat_id: String,
) -> Result<Vec<AuditEventRow>, AppError> {
    // get_chat_audit_log() returns chronological tool, lane, scrub, and guardrail events for AuditLogDrawer.tsx
    // Called from: frontend/src/features/memory-audit/AuditLogDrawer.tsx
    // Connects to: storage::repo::audit_repo::list_chat_audit_events()
    Ok(list_chat_audit_events(&state.pools, &chat_id)?)
}
