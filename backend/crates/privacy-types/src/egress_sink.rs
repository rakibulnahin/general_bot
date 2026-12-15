// ============================================================================
// FILE SUMMARY: Outbound egress purpose taxonomy and EgressSink logging trait
// decoupling crates/egress from crates/storage while logging every network call.
// CONNECTIONS:
//   - Called by: crates/egress/src/lib.rs on every outbound HTTP request.
//   - Implemented by: crates/storage/src/repo/egress_repo.rs (persists to app.db
//     table `egress_log`) and wired in src-tauri/src/state.rs.
// ============================================================================

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressPurpose {
    WebSearch,
    PageFetch,
    GeminiSummarize,
    GeminiGrounding,
    McpHttp,
    ModelDownload,
    UpdateCheck,
}

impl EgressPurpose {
    pub fn as_db_str(&self) -> &'static str {
        // EgressPurpose::as_db_str() maps enum variants to app.db egress_log.purpose CHECK values
        // Called from: crates/storage/src/repo/egress_repo.rs and crates/egress/src/lib.rs
        // Connects to: crates/storage/src/migrations/app/001_init.sql (egress_log table)
        match self {
            Self::WebSearch => "web_search",
            Self::PageFetch => "page_fetch",
            Self::GeminiSummarize => "gemini_summarize",
            Self::GeminiGrounding => "gemini_grounding",
            Self::McpHttp => "mcp_http",
            Self::ModelDownload => "model_download",
            Self::UpdateCheck => "update_check",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EgressRecord {
    pub id: String,
    pub chat_id: Option<String>,
    pub purpose: EgressPurpose,
    pub host: String,
    pub method: String,
    pub bytes_out: usize,
    pub bytes_in: usize,
    pub query_text: Option<String>,
    pub status_code: Option<u16>,
    pub created_at: i64,
}

#[async_trait]
pub trait EgressSink: Send + Sync {
    async fn record_egress(&self, entry: EgressRecord);
}
