// ============================================================================
// FILE SUMMARY: Module registry for all `#[tauri::command]` IPC handlers exposed
// by `backend/src-tauri` to `frontend/src/shared/lib/tauriClient.ts`.
// CONNECTIONS:
//   - Registered in: backend/src-tauri/src/lib.rs (`tauri::generate_handler!`).
//   - Submodules: backup, chat, feedback, indexer, memory_audit, models,
//     ollama_setup, permissions, privacy, settings, window.
// ============================================================================

pub mod backup;
pub mod chat;
pub mod feedback;
pub mod indexer;
pub mod memory_audit;
pub mod models;
pub mod ollama_setup;
pub mod permissions;
pub mod privacy;
pub mod settings;
pub mod window;
