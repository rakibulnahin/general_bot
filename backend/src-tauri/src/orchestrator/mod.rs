// ============================================================================
// FILE SUMMARY: Orchestrator module root, per-response `ProvenanceDto` types,
// and shared streaming IPC event types (`SourceCardDto`, `ChatStreamEvent`,
// `LanePlan`) matching §7.1 of architecture.md.
// CONNECTIONS:
//   - Submodules: engine, lane_router, memory, verifier.
//   - Serialized over Tauri `Channel<ChatStreamEvent>` and `get_chat` to:
//     frontend/src/features/chat/{useChatStore.ts,ProvenanceBar.tsx,MessageList.tsx}.
// ============================================================================

pub mod engine;
pub mod lane_router;
pub mod memory;
pub mod verifier;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanePlan {
    Local,
    Web,
    Hybrid,
}

impl LanePlan {
    pub fn as_db_str(&self) -> &'static str {
        // LanePlan::as_db_str() maps LanePlan variants to app.db messages.lane CHECK values
        // Called from: src-tauri/src/orchestrator/engine.rs
        // Connects to: crates/storage/src/repo/chats_repo.rs (insert_message)
        match self {
            Self::Local => "local",
            Self::Web => "web",
            Self::Hybrid => "hybrid",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCardDto {
    pub source_id: String,
    pub citation_num: u32,
    pub source_type: String, // "local_file" | "web"
    pub title: String,
    pub location: String,
    pub locator_detail: Option<String>,
    pub snippet: String,
    pub quote_span: Option<String>,
    pub support_level: String, // "supported" | "weak" | "unchecked"
    pub stale: bool,
    pub offline: bool,
    pub open_allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnsweredByDto {
    pub kind: String, // "local_model" | "cloud_model" | "none"
    pub name: String,
    pub model: String,
    pub key_source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebProvenanceDto {
    pub provider: String,
    pub hits: usize,
    pub query: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceDto {
    pub plan: LanePlan,
    pub routing: String,
    pub answered_by: AnsweredByDto,
    pub web: Option<WebProvenanceDto>,
    pub device_files: usize,
    pub notes: Vec<String>,
    pub offer_web: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum ChatStreamEvent {
    #[serde(rename_all = "camelCase")]
    TurnStarted {
        message_id: String,
        plan: LanePlan,
        local_model: Option<String>,
        web_summarizer: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ToolStarted {
        tool_name: String,
        lane: String,
        query_summary: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolCompleted {
        tool_name: String,
        hit_count: usize,
        latency_ms: u64,
    },
    #[serde(rename_all = "camelCase")]
    QueryPreview {
        request_id: String,
        query_text: String,
        destination: String,
        rewritten: bool,
        strict: bool,
        pii_warnings: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    PermissionRequired {
        request_id: String,
        kind: String, // "protected_path" | "mcp_trust"
        destination: String,
        reason: String,
        preview: String,
    },
    #[serde(rename_all = "camelCase")]
    GuardrailRuleAdded {
        rule_id: String,
        scope: String,
        target_path: String,
        policy: String,
    },
    #[serde(rename_all = "camelCase")]
    EgressRecorded {
        purpose: String,
        host: String,
        bytes_out: usize,
    },
    #[serde(rename_all = "camelCase")]
    Token {
        delta: String,
    },
    #[serde(rename_all = "camelCase")]
    SourcesChecked {
        sources: Vec<SourceCardDto>,
    },
    #[serde(rename_all = "camelCase")]
    TurnCompleted {
        message_id: String,
        total_latency_ms: u64,
        provenance: Option<ProvenanceDto>,
    },
    #[serde(rename_all = "camelCase")]
    TurnError {
        message: String,
        recoverable: bool,
    },
}
