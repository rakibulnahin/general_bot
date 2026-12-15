// ============================================================================
// FILE SUMMARY: Guardrail & Approval Modal IPC commands (`resolve_permission`,
// `list_path_rules`, `upsert_path_rule`, `promote_path_rule`, `remove_path_rule`)
// triggering index quarantine and retroactive scrub on global deny (§6.2.7, §6.4-E).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/guardrails/{PermissionModal,GuardrailsManager}.tsx
//     and frontend/src/features/privacy/QueryPreviewModal.tsx.
//   - Calls: src-tauri/src/approval_gate.rs, crates/lane-local/src/{path_policy,fs_identity,indexer}.rs,
//     and crates/storage/src/{repo/rules_repo,scrub}.rs.
// ============================================================================

use crate::approval_gate::ApprovalDecision;
use crate::error::AppError;
use crate::state::AppState;
use lane_local::fs_identity::collect_child_file_identities;
use lane_local::indexer::crawl_all_watched_folders;
use lane_local::path_policy::{expand_and_normalize_path, refresh_rule_cache};
use std::path::Path;
use storage::repo::rules_repo::{
    list_rules_for_ui, promote_rule_to_global, remove_path_rule as db_remove_rule,
    upsert_path_rule as db_upsert_rule, PathRuleRow,
};
use storage::scrub::execute_retroactive_scrub;
use tauri::State;

#[tauri::command]
pub fn resolve_permission(
    state: State<'_, AppState>,
    request_id: String,
    decision: String, // "approve" | "deny"
    edited_query: Option<String>,
) -> Result<(), AppError> {
    // resolve_permission() resumes a paused turn waiting on PermissionModal or QueryPreviewModal
    // Called from: frontend/src/features/guardrails/PermissionModal.tsx and QueryPreviewModal.tsx
    // Connects to: ApprovalGate::resolve() in backend/src-tauri/src/approval_gate.rs
    let outcome = if decision == "approve" {
        ApprovalDecision::Approved { edited_query }
    } else {
        ApprovalDecision::Denied
    };
    state.approvals.resolve(&request_id, outcome);
    Ok(())
}

#[tauri::command]
pub fn list_path_rules(
    state: State<'_, AppState>,
    chat_id: Option<String>,
) -> Result<Vec<PathRuleRow>, AppError> {
    // list_path_rules() returns all Global rules plus active Per-Chat rules for GuardrailsManager.tsx
    // Called from: frontend/src/features/guardrails/GuardrailsManager.tsx
    // Connects to: storage::repo::rules_repo::list_rules_for_ui()
    Ok(list_rules_for_ui(&state.pools, chat_id.as_deref())?)
}

#[tauri::command]
pub fn upsert_path_rule(
    state: State<'_, AppState>,
    path: String,
    scope: String, // "global" | "chat"
    chat_id: Option<String>,
    policy: String, // "deny" | "ask"
) -> Result<PathRuleRow, AppError> {
    // upsert_path_rule() canonicalizes path, saves rule, hot-swaps RuleCache, and runs retroactive scrub on global deny
    // Called from: frontend/src/features/guardrails/GuardrailsManager.tsx
    // Connects to: storage::repo::rules_repo::upsert_path_rule() and storage::scrub::execute_retroactive_scrub()
    if scope != "global" && scope != "chat" {
        return Err(AppError::Validation("scope must be 'global' or 'chat'".to_string()));
    }
    if policy != "deny" && policy != "ask" {
        return Err(AppError::Validation("policy must be 'deny' or 'ask'".to_string()));
    }
    if scope == "chat" && chat_id.as_deref().unwrap_or("").is_empty() {
        return Err(AppError::Validation("chatId required for per-chat rule".to_string()));
    }

    let norm = expand_and_normalize_path(&path);
    let child_idents = if scope == "global" && policy == "deny" && norm.target_kind == "folder" {
        collect_child_file_identities(Path::new(&norm.display_path), 5_000)
    } else {
        Vec::new()
    };

    let saved = db_upsert_rule(
        &state.pools,
        &scope,
        chat_id.as_deref(),
        &norm.display_path,
        &norm.path_key,
        &norm.target_kind,
        &policy,
        norm.fs_identity.as_deref(),
        norm.pending_path,
        "settings_ui",
        &child_idents,
    )?;

    refresh_rule_cache(&state.rules, &state.pools)?;

    if scope == "global" && policy == "deny" {
        let mut all_idents = child_idents;
        if let Some(fid) = &norm.fs_identity {
            all_idents.push(fid.clone());
        }
        execute_retroactive_scrub(&state.pools, &norm.path_key, &all_idents)?;
    }

    Ok(saved)
}

#[tauri::command]
pub fn promote_path_rule(
    state: State<'_, AppState>,
    rule_id: String,
) -> Result<PathRuleRow, AppError> {
    // promote_path_rule() promotes a Per-Chat rule to Global and executes quarantine/scrub if policy == 'deny'
    // Called from: frontend/src/features/guardrails/{GuardrailBanner,GuardrailsManager}.tsx
    // Connects to: storage::repo::rules_repo::promote_rule_to_global() and execute_retroactive_scrub()
    let promoted = promote_rule_to_global(&state.pools, &rule_id)?;
    refresh_rule_cache(&state.rules, &state.pools)?;
    if promoted.policy == "deny" {
        let mut idents = collect_child_file_identities(Path::new(&promoted.target_path), 5_000);
        if let Some(fid) = &promoted.fs_identity {
            idents.push(fid.clone());
        }
        execute_retroactive_scrub(&state.pools, &promoted.path_key, &idents)?;
    }
    Ok(promoted)
}

#[tauri::command]
pub async fn remove_path_rule(
    state: State<'_, AppState>,
    rule_id: String,
    reindex_if_watched: bool,
) -> Result<(), AppError> {
    // remove_path_rule() removes a path guardrail, updates RuleCache, and optionally triggers re-indexing
    // Called from: frontend/src/features/guardrails/{GuardrailBanner,GuardrailsManager}.tsx
    // Connects to: storage::repo::rules_repo::remove_path_rule() and crawl_all_watched_folders()
    let _removed = db_remove_rule(&state.pools, &rule_id)?;
    refresh_rule_cache(&state.rules, &state.pools)?;

    if reindex_if_watched {
        let pools = state.pools.clone();
        let rules = state.rules.clone();
        let embedder = state.embedder.clone();
        let idx_state = state.indexer_state.clone();
        let cancel = state.app_cancel.child_token();
        tokio::spawn(async move {
            crawl_all_watched_folders(pools, rules, embedder, idx_state, cancel).await;
        });
    }
    Ok(())
}
