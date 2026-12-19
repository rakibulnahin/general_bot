// ============================================================================
// FILE SUMMARY: Dynamic Two-Lane Request Classifier (`RouteDecision`) & Safe
// Outbound `WebQuery` Builder (§6.2.4) routing live/web/general-knowledge
// prompts to Web in Auto mode, device-specific prompts to Local, mixed prompts
// to Hybrid, and marking ambiguous Auto queries so 0-hit device searches can
// offer 1-click Web search.
// CONNECTIONS:
//   - Called by: src-tauri/src/orchestrator/engine.rs.
//   - Uses: crates/privacy-types (`UserQuery`, `WebQuery`, `ApprovedPreviewToken`, `PublicContext`),
//     src-tauri/src/{approval_gate, pii_advisory, state}.rs, and
//     crates/lane-local/src/loopback_llm.rs.
// ============================================================================

use crate::approval_gate::ApprovalDecision;
use crate::error::AppError;
use crate::orchestrator::{ChatStreamEvent, LanePlan};
use crate::pii_advisory::detect_advisory_pii_in_typed_query;
use crate::state::AppState;
use lane_local::loopback_llm::LaneLMessage;
use privacy_types::{ApprovedPreviewToken, PublicContext, UserQuery, WebQuery, MAX_WEB_QUERY_CHARS};
use storage::repo::settings_repo::get_setting_string;
use storage::LocalText;
use tauri::ipc::Channel;

#[derive(Debug, Clone)]
pub struct RouteDecision {
    pub plan: LanePlan,
    pub reason: String,
    pub is_ambiguous_auto: bool,
    pub is_guardrail_command: bool,
}

const LOCAL_FILE_SIGNALS: &[&str] = &[
    "my file",
    "my files",
    "my doc",
    "my docs",
    "my document",
    "my folder",
    "my folders",
    "my contract",
    "my notes",
    "my resume",
    "my cv",
    "my photo",
    "my image",
    "my picture",
    "on my device",
    "on my mac",
    "on my computer",
    "on my laptop",
    "on my pc",
    "in my ",
    "from my ",
    "downloads",
    "desktop",
    "watched folder",
    "where did i save",
    "where is my",
    "find me the ",
    "locate file",
    "~/ ",
    "/users/",
    "c:\\",
    ".pdf",
    ".md",
    ".docx",
    ".xlsx",
    ".pptx",
    ".txt",
    ".csv",
    ".avif",
    ".png",
    ".jpg",
    ".jpeg",
    ".webp",
    ".json",
];

const WEB_TOPIC_SIGNALS: &[&str] = &[
    "web",
    "online",
    "internet",
    "website",
    "https://",
    "http://",
    "google",
    "wikipedia",
    "news",
    "headline",
    "headlines",
    "today",
    "todays",
    "today's",
    "tonight",
    "yesterday",
    "breaking",
    "weather",
    "forecast",
    "temperature in",
    "current price",
    "stock price",
    "exchange rate",
    "bitcoin",
    "score",
    "standings",
    "latest",
    "release date",
    "what is the capital",
    "capital of",
    "population of",
    "president of",
    "prime minister of",
    "ceo of",
    "who is ",
    "who won ",
    "when was ",
    "when did ",
    "how old is ",
    "where is ",
    "search the web",
    "look up online",
];

pub fn classify_turn_plan(prompt: &str, scope: &str) -> RouteDecision {
    // classify_turn_plan() dynamically maps scope ('device' | 'web' | 'auto') and prompt signals to a RouteDecision
    // Called from: run_chat_turn() in backend/src-tauri/src/orchestrator/engine.rs
    // Connects to: LanePlan execution branches and ProvenanceDto.routing in engine.rs
    match scope {
        "device" => {
            return RouteDecision {
                plan: LanePlan::Local,
                reason: "My Files scope selected (100% offline)".to_string(),
                is_ambiguous_auto: false,
                is_guardrail_command: false,
            };
        }
        "web" => {
            return RouteDecision {
                plan: LanePlan::Web,
                reason: "Web scope selected (zero local data)".to_string(),
                is_ambiguous_auto: false,
                is_guardrail_command: false,
            };
        }
        _ => {}
    }

    let lower = prompt.trim().to_lowercase();
    let mentions_guardrail = lower.contains("never enter")
        || lower.contains("never access")
        || lower.contains("block folder")
        || lower.contains("stay out of")
        || lower.contains("restrict folder");
    if mentions_guardrail {
        return RouteDecision {
            plan: LanePlan::Local,
            reason: "Auto → Local (path guardrail command)".to_string(),
            is_ambiguous_auto: false,
            is_guardrail_command: true,
        };
    }

    let wants_local = LOCAL_FILE_SIGNALS.iter().any(|sig| lower.contains(sig));
    let mut wants_web = WEB_TOPIC_SIGNALS.iter().any(|sig| lower.contains(sig));

    // General factual questions ("what is ...", "how does ...", "why does ...") without local signals prefer Web
    if !wants_local
        && !wants_web
        && (lower.starts_with("what is ")
            || lower.starts_with("what are ")
            || lower.starts_with("how does ")
            || lower.starts_with("how to ")
            || lower.starts_with("why is ")
            || lower.starts_with("explain ")
            || lower.starts_with("define "))
    {
        wants_web = true;
    }

    // Disambiguate "where is my ..." (local) vs "where is <city/country>" (web)
    if wants_local && lower.starts_with("where is my") && !lower.contains("web") && !lower.contains("online") {
        wants_web = false;
    }

    match (wants_local, wants_web) {
        (true, true) => RouteDecision {
            plan: LanePlan::Hybrid,
            reason: "Auto → Hybrid (device files + live web)".to_string(),
            is_ambiguous_auto: false,
            is_guardrail_command: false,
        },
        (false, true) => RouteDecision {
            plan: LanePlan::Web,
            reason: "Auto → Web (live web / general knowledge topic)".to_string(),
            is_ambiguous_auto: false,
            is_guardrail_command: false,
        },
        (true, false) => RouteDecision {
            plan: LanePlan::Local,
            reason: "Auto → Local (device files & folders)".to_string(),
            is_ambiguous_auto: false,
            is_guardrail_command: false,
        },
        (false, false) => RouteDecision {
            plan: LanePlan::Local,
            reason: "Auto → Checked device files first".to_string(),
            is_ambiguous_auto: true,
            is_guardrail_command: false,
        },
    }
}

fn needs_pronoun_followup_resolution(prompt: &str) -> bool {
    // needs_pronoun_followup_resolution() checks if a web query references prior context ('them', 'their', 'that vendor')
    // Called from: build_safe_web_query() in backend/src-tauri/src/orchestrator/lane_router.rs
    // Connects to: PublicContext rewrite or local-tainted QueryPreviewModal draft
    let padded = format!(" {} ", prompt.to_lowercase());
    [
        " them ",
        " their ",
        " that company ",
        " that vendor ",
        " second result ",
        " it ",
    ]
    .iter()
    .any(|p| padded.contains(p))
}

#[allow(clippy::too_many_arguments)]
pub async fn build_safe_web_query(
    state: &AppState,
    _chat_id: &str,
    chat_is_clean: bool,
    local_model: &str,
    user_query: &UserQuery,
    public_ctx: &PublicContext,
    local_recent_context_if_tainted: Option<&str>,
    destination_label: &str,
    channel: &Channel<ChatStreamEvent>,
) -> Result<Option<WebQuery>, AppError> {
    // build_safe_web_query() constructs a compile-time WebQuery with zero unconfirmed local leakage (§6.2.4)
    // Called from: run_chat_turn() in backend/src-tauri/src/orchestrator/engine.rs
    // Connects to: QueryPreviewModal.tsx (via Channel) and ApprovalGate::wait_for_decision()
    let strict_mode = get_setting_string(&state.pools, "privacy_mode")
        .ok()
        .flatten()
        .map(|m| m == "strict")
        .unwrap_or(false);

    let pii_warnings: Vec<String> = detect_advisory_pii_in_typed_query(user_query.as_str())
        .into_iter()
        .map(str::to_string)
        .collect();

    let mut candidate_str = user_query.as_str().to_string();
    let mut was_rewritten = false;
    let mut tainted_draft_requires_mandatory_confirm = false;

    if needs_pronoun_followup_resolution(user_query.as_str()) {
        if chat_is_clean && !public_ctx.clean_history().is_empty() {
            if let Some(rewritten) =
                try_public_only_rewrite(state, local_model, user_query, public_ctx).await
            {
                candidate_str = rewritten;
                was_rewritten = true;
            }
        } else if !chat_is_clean {
            tainted_draft_requires_mandatory_confirm = true;
            if let Some(local_ctx) = local_recent_context_if_tainted {
                if let Some(draft) =
                    draft_preview_query_locally(state, local_model, user_query.as_str(), local_ctx)
                        .await
                {
                    candidate_str = draft;
                    was_rewritten = true;
                }
            }
        }
    }

    let trimmed_candidate: String = candidate_str.chars().take(MAX_WEB_QUERY_CHARS).collect();
    let must_preview = strict_mode
        || was_rewritten
        || tainted_draft_requires_mandatory_confirm
        || !pii_warnings.is_empty();

    if !must_preview {
        return Ok(Some(WebQuery::from_user_query(user_query)?));
    }

    let (req_id, rx) = state.approvals.register_prompt();
    let _ = channel.send(ChatStreamEvent::QueryPreview {
        request_id: req_id.clone(),
        query_text: trimmed_candidate.clone(),
        destination: destination_label.to_string(),
        rewritten: was_rewritten,
        strict: strict_mode || tainted_draft_requires_mandatory_confirm,
        pii_warnings,
    });

    match state.approvals.wait_for_decision(&req_id, rx).await {
        ApprovalDecision::Approved { edited_query } => {
            let final_str = edited_query.unwrap_or(trimmed_candidate);
            let token = ApprovedPreviewToken::mint_from_user_confirmation(final_str)?;
            Ok(Some(WebQuery::from_user_confirmed_preview(token)))
        }
        ApprovalDecision::Denied => Ok(None),
    }
}

async fn try_public_only_rewrite(
    state: &AppState,
    local_model: &str,
    user_query: &UserQuery,
    public_ctx: &PublicContext,
) -> Option<String> {
    // try_public_only_rewrite() rewrites a follow-up query on the local LLM given ONLY PublicContext
    // Called from: build_safe_web_query() in backend/src-tauri/src/orchestrator/lane_router.rs
    // Connects to: LoopbackLlmClient::chat_completion() in crates/lane-local/src/loopback_llm.rs
    if local_model.trim().is_empty()
        || !state.ollama_runtime.is_global_local_ai_active()
        || !state.loopback_llm.probe_health().await
    {
        return None;
    }
    state.touch_local_llm_clock();
    let mut history_str = String::new();
    for t in public_ctx.clean_history() {
        history_str.push_str(&format!("{}: {}\n", t.role, t.content.as_str()));
    }
    let prompt = format!(
        "Public summary: {}\nRecent public turns:\n{history_str}\nRewrite this follow-up into a standalone <=12-word web search query (output ONLY the query text): {}",
        public_ctx.summary_public().as_str(),
        user_query.as_str()
    );
    let msgs = vec![LaneLMessage {
        role: "user".to_string(),
        content: LocalText::from_local_source(prompt),
    }];
    state
        .loopback_llm
        .chat_completion(local_model, &msgs, &[], |_| {})
        .await
        .ok()
        .map(|c| c.text.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_WEB_QUERY_CHARS)
}

async fn draft_preview_query_locally(
    state: &AppState,
    local_model: &str,
    raw_prompt: &str,
    local_recent_context: &str,
) -> Option<String> {
    // draft_preview_query_locally() drafts a short candidate web search query locally for mandatory user confirmation
    // Called from: build_safe_web_query() in backend/src-tauri/src/orchestrator/lane_router.rs
    // Connects to: LoopbackLlmClient::chat_completion() -> paused on QueryPreviewModal before any egress
    if local_model.trim().is_empty()
        || !state.ollama_runtime.is_global_local_ai_active()
        || !state.loopback_llm.probe_health().await
    {
        return None;
    }
    state.touch_local_llm_clock();
    let prompt = format!(
        "Context:\n{local_recent_context}\n\nDraft a concise <=10-word web search query for the user's follow-up '{}' so the user can review and confirm it before searching. Output ONLY the search query words:",
        raw_prompt
    );
    let msgs = vec![LaneLMessage {
        role: "user".to_string(),
        content: LocalText::from_local_source(prompt),
    }];
    state
        .loopback_llm
        .chat_completion(local_model, &msgs, &[], |_| {})
        .await
        .ok()
        .map(|c| c.text.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
}
