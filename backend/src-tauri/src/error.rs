// ============================================================================
// FILE SUMMARY: Unified `AppError` type serializable across Tauri v2 IPC so
// frontend React handlers receive clean, path-safe error strings.
// CONNECTIONS:
//   - Wraps errors from: crates/{privacy-types, storage, egress, lane-local}.
//   - Returned by: every #[tauri::command] in backend/src-tauri/src/commands/**.
// ============================================================================

use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Privacy error: {0}")]
    Privacy(#[from] privacy_types::PrivacyError),
    #[error("Storage error: {0}")]
    Storage(#[from] storage::StorageError),
    #[error("Network egress error: {0}")]
    Egress(#[from] egress::EgressError),
    #[error("Local LLM error: {0}")]
    LocalLlm(#[from] lane_local::loopback_llm::LoopbackError),
    #[error("Validation error: {0}")]
    Validation(String),
    #[error("Operation blocked: {0}")]
    Blocked(String),
    #[error("Internal error: {0}")]
    Internal(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        // AppError::serialize() converts backend errors into a safe display string for Tauri IPC responses
        // Called from: Tauri v2 command response serializer
        // Connects to: frontend/src/shared/lib/tauriClient.ts error handlers
        serializer.serialize_str(&self.to_string())
    }
}
