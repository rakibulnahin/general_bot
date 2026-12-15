// ============================================================================
// FILE SUMMARY: Crate root for `crates/lane-web` re-exporting public Web search,
// SSRF-safe page fetching, Web-only Gemini summarization, and Web-only MCP tools.
// CONNECTIONS:
//   - Submodules: fetch_page, gemini_summarizer, mcp_manager, search.
//   - Imported by: src-tauri/src/** (zero access to crates/lane-local or storage).
// ============================================================================

pub mod fetch_page;
pub mod gemini_summarizer;
pub mod mcp_manager;
pub mod search;
