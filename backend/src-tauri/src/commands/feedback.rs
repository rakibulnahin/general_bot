// ============================================================================
// FILE SUMMARY: Thumbs-up / Thumbs-down feedback IPC handler updating
// `message_feedback` and Bayesian `source_scores` retrieval weights.
// CONNECTIONS:
//   - Invoked by: frontend/src/features/chat/FeedbackBar.tsx.
//   - Calls: crates/storage/src/repo/feedback_repo.rs (`submit_message_feedback`).
// ============================================================================

use crate::error::AppError;
use crate::state::AppState;
use storage::repo::feedback_repo::submit_message_feedback;
use tauri::State;

#[tauri::command]
pub fn submit_feedback(
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
    rating: i32,
    reason_tag: Option<String>,
    comment: Option<String>,
) -> Result<(), AppError> {
    // submit_feedback() persists user rating (+1/-1) and adjusts source_scores weights for future retrieval
    // Called from: frontend/src/features/chat/FeedbackBar.tsx
    // Connects to: storage::repo::feedback_repo::submit_message_feedback() -> app.db
    Ok(submit_message_feedback(
        &state.pools,
        &chat_id,
        &message_id,
        rating,
        reason_tag.as_deref(),
        comment.as_deref(),
    )?)
}
