// ============================================================================
// FILE SUMMARY: Crate root for `crates/lane-web` re-exporting free & API Web
// search, SSRF-safe page fetching, multi-provider Web-only Cloud LLM clients,
// and Web-only MCP tools.
// CONNECTIONS:
//   - Submodules: cloud_llm, fetch_page, mcp_manager, search.
//   - Imported by: src-tauri/src/** (zero access to crates/lane-local or storage).
// ============================================================================

pub mod cloud_llm;
pub mod fetch_page;
pub mod mcp_manager;
pub mod search;
