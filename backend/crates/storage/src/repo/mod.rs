// ============================================================================
// FILE SUMMARY: Module registry re-exporting all typed SQLite repositories for
// app.db and index.db.
// CONNECTIONS:
//   - Re-exported by: crates/storage/src/lib.rs
//   - Submodules: audit_repo, chats_repo, egress_repo, feedback_repo,
//     index_repo, llm_repo, rules_repo, settings_repo.
// ============================================================================

pub mod audit_repo;
pub mod chats_repo;
pub mod egress_repo;
pub mod feedback_repo;
pub mod index_repo;
pub mod llm_repo;
pub mod rules_repo;
pub mod settings_repo;
