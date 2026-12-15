// ============================================================================
// FILE SUMMARY: Core compile-time privacy lane types (PublicText, UserQuery,
// WebQuery, ApprovedPreviewToken, PublicContext, Lane) enforcing Guarantee G1/G2.
// CONNECTIONS:
//   - Imported by: crates/egress/src/lib.rs, crates/lane-web/src/**,
//     crates/storage/src/**, crates/lane-local/src/**, and src-tauri/src/**.
//   - Submodules: crates/privacy-types/src/manifest.rs and
//     crates/privacy-types/src/egress_sink.rs.
// ============================================================================

pub mod egress_sink;
pub mod manifest;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_WEB_QUERY_CHARS: usize = 400;

#[derive(Debug, Error)]
pub enum PrivacyError {
    #[error("Web query cannot be empty")]
    EmptyQuery,
    #[error("Web query exceeds {MAX_WEB_QUERY_CHARS} characters (got {0}); shorten before sending")]
    QueryTooLong(usize),
    #[error("Tool manifest rejected: {0}")]
    InvalidToolManifest(String),
    #[error("Message origin '{0}' is tainted with local data and cannot enter PublicContext")]
    LocalTaintInPublicContext(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Local,
    Web,
}

/// Text verified safe for network transmission (public web excerpts, static prompts,
/// user-typed text, or public-only summaries). Note: `storage::LocalText` lives in
/// `crates/storage` and implements NO conversion into `PublicText`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicText(String);

impl PublicText {
    pub fn new(text: impl Into<String>) -> Self {
        // PublicText::new(text) wraps verified public/non-local text for Web-lane usage
        // Called from: crates/lane-web/src/**, crates/egress/src/lib.rs, src-tauri/src/orchestrator/lane_router.rs
        // Connects to: consumed by crates/egress/src/lib.rs and crates/lane-web/src/gemini_summarizer.rs
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        // PublicText::as_str() borrows the inner UTF-8 string slice
        // Called from: crates/egress/src/lib.rs and crates/lane-web/src/**
        // Connects to: outbound HTTP serialization in crates/egress/src/lib.rs
        &self.0
    }

    pub fn into_inner(self) -> String {
        // PublicText::into_inner() consumes the wrapper and returns the owned String
        // Called from: crates/lane-web/src/** and src-tauri/src/orchestrator/engine.rs
        // Connects to: downstream answer streaming in src-tauri/src/commands/chat.rs
        self.0
    }
}

/// A literal string typed directly by the user on the keyboard during the current turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserQuery(String);

impl UserQuery {
    pub fn from_typed_input(raw: impl Into<String>) -> Result<Self, PrivacyError> {
        // UserQuery::from_typed_input(raw) validates non-empty literal user keyboard input
        // Called from: src-tauri/src/commands/chat.rs when send_message IPC arrives
        // Connects to: WebQuery::from_user_query and PublicContext::new in this file
        let trimmed = raw.into().trim().to_string();
        if trimmed.is_empty() {
            return Err(PrivacyError::EmptyQuery);
        }
        Ok(Self(trimmed))
    }

    pub fn as_str(&self) -> &str {
        // UserQuery::as_str() returns the user's literal typed prompt slice
        // Called from: crates/egress/src/lib.rs and src-tauri/src/orchestrator/lane_router.rs
        // Connects to: egress_log recording in crates/privacy-types/src/egress_sink.rs
        &self.0
    }
}

/// Proof token minted ONLY when the user explicitly clicks [Send] inside QueryPreviewModal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedPreviewToken {
    confirmed_query: String,
}

impl ApprovedPreviewToken {
    pub fn mint_from_user_confirmation(confirmed_text: impl Into<String>) -> Result<Self, PrivacyError> {
        // ApprovedPreviewToken::mint_from_user_confirmation() mints an explicit user-approval token
        // Called from: src-tauri/src/approval_gate.rs when resolve_permission(approve) arrives from UI
        // Connects to: WebQuery::from_user_confirmed_preview() in this file
        let trimmed = confirmed_text.into().trim().to_string();
        if trimmed.is_empty() {
            return Err(PrivacyError::EmptyQuery);
        }
        let char_count = trimmed.chars().count();
        if char_count > MAX_WEB_QUERY_CHARS {
            return Err(PrivacyError::QueryTooLong(char_count));
        }
        Ok(Self {
            confirmed_query: trimmed,
        })
    }
}

/// Outbound search query capped at 400 chars; the ONLY query type accepted by EgressClient::web_search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebQuery(PublicText);

impl WebQuery {
    pub fn from_user_query(user_query: &UserQuery) -> Result<Self, PrivacyError> {
        // WebQuery::from_user_query() builds a 400-char-capped WebQuery from literal user input
        // Called from: src-tauri/src/orchestrator/lane_router.rs
        // Connects to: crates/egress/src/lib.rs (EgressClient::web_search)
        Self::validate_and_wrap(user_query.as_str())
    }

    pub fn from_public_rewrite(_ctx: &PublicContext, rewritten: &str) -> Result<Self, PrivacyError> {
        // WebQuery::from_public_rewrite() builds a WebQuery from a model rewrite given ONLY PublicContext
        // Called from: src-tauri/src/orchestrator/lane_router.rs (clean follow-up path)
        // Connects to: crates/egress/src/lib.rs (EgressClient::web_search)
        Self::validate_and_wrap(rewritten)
    }

    pub fn from_user_confirmed_preview(token: ApprovedPreviewToken) -> Self {
        // WebQuery::from_user_confirmed_preview() upgrades an explicitly user-confirmed preview into a WebQuery
        // Called from: src-tauri/src/orchestrator/lane_router.rs after QueryPreviewModal approval
        // Connects to: crates/egress/src/lib.rs (EgressClient::web_search)
        Self(PublicText::new(token.confirmed_query))
    }

    fn validate_and_wrap(raw: &str) -> Result<Self, PrivacyError> {
        // WebQuery::validate_and_wrap() enforces non-empty and <= 400-character outbound limits
        // Called from: WebQuery::from_user_query and WebQuery::from_public_rewrite in this file
        // Connects to: PrivacyError variants returned to src-tauri/src/orchestrator/lane_router.rs
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(PrivacyError::EmptyQuery);
        }
        let count = trimmed.chars().count();
        if count > MAX_WEB_QUERY_CHARS {
            return Err(PrivacyError::QueryTooLong(count));
        }
        Ok(Self(PublicText::new(trimmed.to_string())))
    }

    pub fn as_str(&self) -> &str {
        // WebQuery::as_str() returns the validated outbound query slice
        // Called from: crates/lane-web/src/search/** and crates/egress/src/lib.rs
        // Connects to: search provider HTTP query params and egress_log.query_text
        self.0.as_str()
    }
}

/// Public message history item eligible for Web-lane query rewriting (never sent to Gemini).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicTurn {
    pub role: String,
    pub content: PublicText,
}

/// Context container exclusively holding non-local data for Lane W operations.
#[derive(Debug, Clone)]
pub struct PublicContext {
    user_query: UserQuery,
    summary_public: PublicText,
    web_excerpts: Vec<PublicText>,
    clean_history: Vec<PublicTurn>,
}

impl PublicContext {
    pub fn new(user_query: UserQuery) -> Self {
        // PublicContext::new() initializes an empty untainted context for Lane W execution
        // Called from: src-tauri/src/orchestrator/lane_router.rs and engine.rs
        // Connects to: crates/lane-web/src/gemini_summarizer.rs and crates/egress/src/lib.rs
        Self {
            user_query,
            summary_public: PublicText::new(String::new()),
            web_excerpts: Vec::new(),
            clean_history: Vec::new(),
        }
    }

    pub fn with_public_history(
        mut self,
        chat_is_clean: bool,
        summary_public: PublicText,
        turns: Vec<(String, String, String)>,
    ) -> Result<Self, PrivacyError> {
        // PublicContext::with_public_history() attaches public history ONLY when chat.lane_taint == 'clean'
        // Called from: src-tauri/src/orchestrator/memory.rs
        // Connects to: storage::repo::chats_repo public summary/messages in app.db
        if !chat_is_clean {
            return Ok(self);
        }
        self.summary_public = summary_public;
        for (role, text, origin_tag) in turns {
            if origin_tag != "user_prompt" && origin_tag != "web_result" {
                return Err(PrivacyError::LocalTaintInPublicContext(origin_tag));
            }
            self.clean_history.push(PublicTurn {
                role,
                content: PublicText::new(text),
            });
        }
        Ok(self)
    }

    pub fn add_web_excerpt(&mut self, excerpt: PublicText) {
        // PublicContext::add_web_excerpt() appends a fetched public web snippet to Lane W context
        // Called from: src-tauri/src/orchestrator/engine.rs after search_web / fetch_page
        // Connects to: crates/lane-web/src/gemini_summarizer.rs
        self.web_excerpts.push(excerpt);
    }

    pub fn user_query(&self) -> &UserQuery {
        // PublicContext::user_query() borrows the current turn's UserQuery
        // Called from: crates/lane-web/src/gemini_summarizer.rs and crates/egress/src/lib.rs
        // Connects to: Gemini summarization payload builder
        &self.user_query
    }

    pub fn web_excerpts(&self) -> &[PublicText] {
        // PublicContext::web_excerpts() returns the collected public web excerpts
        // Called from: crates/lane-web/src/gemini_summarizer.rs
        // Connects to: Gemini / local web summarization prompt builder
        &self.web_excerpts
    }

    pub fn summary_public(&self) -> &PublicText {
        // PublicContext::summary_public() returns the public-only rolling summary (used for local query rewrite only)
        // Called from: src-tauri/src/orchestrator/lane_router.rs
        // Connects to: local context-free query rewrite prompt
        &self.summary_public
    }

    pub fn clean_history(&self) -> &[PublicTurn] {
        // PublicContext::clean_history() borrows verified untainted turns (never sent to Gemini)
        // Called from: src-tauri/src/orchestrator/lane_router.rs
        // Connects to: local context-free query rewrite prompt
        &self.clean_history
    }
}
