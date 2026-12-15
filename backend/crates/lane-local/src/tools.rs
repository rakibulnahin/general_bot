// ============================================================================
// FILE SUMMARY: Built-in Lane L Tools (`search_local`, `read_file_chunk`,
// `set_path_guardrail`) with registration-time `ToolManifest` validation,
// JSON-schema argument checking, turn-scoped file_id binding, and tighten-only
// guardrail enforcement (§6.4-F, §6.7-E, §10.1).
// CONNECTIONS:
//   - Uses: crates/privacy-types/src/manifest.rs,
//     crates/lane-local/src/{hybrid_ranker,path_policy,fs_identity,embedder}.rs,
//     and crates/storage/src/{repo/index_repo,repo/rules_repo,scrub}.rs.
//   - Called by: src-tauri/src/orchestrator/engine.rs.
// ============================================================================

use crate::embedder::LocalEmbedder;
use crate::fs_identity::collect_child_file_identities;
use crate::hybrid_ranker::{format_locator_detail, hybrid_search_local, RankedLocalHit};
use crate::path_policy::{
    expand_and_normalize_path, refresh_rule_cache, PathVerdict, SharedRuleCache,
};
use privacy_types::manifest::ToolManifest;
use privacy_types::Lane;
use semver::Version;
use std::collections::HashSet;
use std::path::Path;
use storage::repo::index_repo::read_file_chunk_by_locator;
use storage::repo::rules_repo::{upsert_path_rule, PathRuleRow};
use storage::scrub::execute_retroactive_scrub;
use storage::{LocalText, StoragePools};

pub fn local_tool_manifests() -> Vec<ToolManifest> {
    // local_tool_manifests() returns and validates the 3 built-in Lane L ToolManifests (network = false)
    // Called from: src-tauri/src/orchestrator/engine.rs and src-tauri/src/commands/privacy.rs
    // Connects to: ToolManifest::validate() in crates/privacy-types/src/manifest.rs
    let manifests = vec![
        ToolManifest {
            id: "search_local".to_string(),
            description: "Search indexed files and folders on the local device by keyword and meaning".to_string(),
            version: Version::new(1, 0, 0),
            lane: Lane::Local,
            reads_local: true,
            network: false,
            writes_local: false,
            requires_user_confirm: false,
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "minLength": 1 },
                    "folder_hint": { "type": "string" },
                    "file_ext": { "type": "string" }
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        },
        ToolManifest {
            id: "read_file_chunk".to_string(),
            description: "Read a specific line or page chunk from a file_id returned in the current turn".to_string(),
            version: Version::new(1, 0, 0),
            lane: Lane::Local,
            reads_local: true,
            network: false,
            writes_local: false,
            requires_user_confirm: false,
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "file_id": { "type": "string", "minLength": 1 },
                    "line_or_page_start": { "type": "integer", "minimum": 1 }
                },
                "required": ["file_id", "line_or_page_start"],
                "additionalProperties": false
            }),
        },
        ToolManifest {
            id: "set_path_guardrail".to_string(),
            description: "Restrict access to a file or folder globally or for the current chat (tighten-only: deny or ask)".to_string(),
            version: Version::new(1, 0, 0),
            lane: Lane::Local,
            reads_local: true,
            network: false,
            writes_local: true,
            requires_user_confirm: true,
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "scope": { "type": "string", "enum": ["global", "chat"] },
                    "policy": { "type": "string", "enum": ["deny", "ask"] }
                },
                "required": ["path", "scope", "policy"],
                "additionalProperties": false
            }),
        },
    ];

    for m in &manifests {
        m.validate()
            .expect("Built-in Lane L tool manifest failed lane invariant validation");
    }
    manifests
}

pub fn manifests_to_openai_tools(manifests: &[ToolManifest]) -> Vec<serde_json::Value> {
    // manifests_to_openai_tools() converts ToolManifests into OpenAI-compatible function schemas for local LLMs
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: LoopbackLlmClient::chat_completion() in crates/lane-local/src/loopback_llm.rs
    manifests
        .iter()
        .map(|m| {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": m.id,
                    "description": m.description,
                    "parameters": m.input_schema
                }
            })
        })
        .collect()
}

pub fn validate_tool_args(manifest: &ToolManifest, args: &serde_json::Value) -> Result<(), String> {
    // validate_tool_args() strictly validates LLM tool arguments against the manifest JSON Schema (§6.3-C)
    // Called from: execute_search_local, execute_read_file_chunk, execute_set_guardrail in tools.rs
    // Connects to: jsonschema::validator_for
    let validator = jsonschema::validator_for(&manifest.input_schema)
        .map_err(|e| format!("Schema compile error: {e}"))?;
    if !validator.is_valid(args) {
        return Err(format!("Invalid arguments for tool '{}'", manifest.id));
    }
    Ok(())
}

pub fn execute_search_local(
    pools: &StoragePools,
    rules: &SharedRuleCache,
    embedder: &LocalEmbedder,
    chat_id: &str,
    args: &serde_json::Value,
) -> Result<Vec<RankedLocalHit>, String> {
    // execute_search_local() validates arguments and runs hybrid RRF retrieval inside Lane L
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: hybrid_search_local() in crates/lane-local/src/hybrid_ranker.rs
    let manifest = &local_tool_manifests()[0];
    validate_tool_args(manifest, args)?;

    let query = args["query"].as_str().unwrap_or("");
    let folder_hint = args.get("folder_hint").and_then(|v| v.as_str());
    let file_ext = args.get("file_ext").and_then(|v| v.as_str());

    let rule_snap = rules.load();
    hybrid_search_local(
        pools,
        &rule_snap,
        embedder,
        Some(chat_id),
        query,
        folder_hint,
        file_ext,
        5,
    )
    .map_err(|e| e.to_string())
}

pub fn execute_read_file_chunk(
    pools: &StoragePools,
    rules: &SharedRuleCache,
    chat_id: &str,
    turn_allowed_file_ids: &HashSet<String>,
    args: &serde_json::Value,
) -> Result<RankedLocalHit, String> {
    // execute_read_file_chunk() verifies file_id came from the current turn (§6.3-C) and re-checks PathPolicy (§6.4-D)
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: storage::repo::index_repo::read_file_chunk_by_locator() and RuleCache
    let manifest = &local_tool_manifests()[1];
    validate_tool_args(manifest, args)?;

    let file_id = args["file_id"].as_str().unwrap_or("");
    if !turn_allowed_file_ids.contains(file_id) {
        return Err("file_id was not returned by search_local in the current turn".to_string());
    }
    let start = args["line_or_page_start"].as_i64().unwrap_or(1);

    let cand = read_file_chunk_by_locator(pools, file_id, start)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Requested chunk not found".to_string())?;

    let rule_snap = rules.load();
    let verdict =
        rule_snap.evaluate_key_and_identity(&cand.path_key, Some(&cand.fs_identity), Some(chat_id));
    if verdict == PathVerdict::Deny {
        return Err("Access denied by path guardrail".to_string());
    }
    let ask_rule = match verdict {
        PathVerdict::Ask { rule_id, .. } => Some(rule_id),
        _ => None,
    };

    let locator_detail = format_locator_detail(&cand);
    Ok(RankedLocalHit {
        chunk_id: cand.chunk_id,
        file_id: cand.file_id,
        path: cand.path,
        path_key: cand.path_key,
        fs_identity: cand.fs_identity,
        file_name: cand.file_name,
        extension: cand.extension,
        content_hash: cand.content_hash,
        availability: cand.availability,
        locator_detail,
        snippet: LocalText::from_local_source(cand.content.expose_within_local_lane().to_string()),
        final_score: 1.0,
        requires_ask_rule_id: ask_rule,
    })
}

pub fn execute_set_guardrail(
    pools: &StoragePools,
    rules: &SharedRuleCache,
    chat_id: &str,
    args: &serde_json::Value,
) -> Result<PathRuleRow, String> {
    // execute_set_guardrail() adds a tighten-only (deny/ask) rule from chat, purges/scrubs on global deny, and refreshes cache
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: storage::repo::rules_repo::upsert_path_rule() and storage::scrub::execute_retroactive_scrub()
    let manifest = &local_tool_manifests()[2];
    validate_tool_args(manifest, args)?;

    let raw_path = args["path"].as_str().unwrap_or("");
    let scope = args["scope"].as_str().unwrap_or("chat");
    let policy = args["policy"].as_str().unwrap_or("ask");

    let norm = expand_and_normalize_path(raw_path);
    let child_idents = if scope == "global" && policy == "deny" && norm.target_kind == "folder" {
        collect_child_file_identities(Path::new(&norm.display_path), 5_000)
    } else {
        Vec::new()
    };

    let row = upsert_path_rule(
        pools,
        scope,
        Some(chat_id),
        &norm.display_path,
        &norm.path_key,
        &norm.target_kind,
        policy,
        norm.fs_identity.as_deref(),
        norm.pending_path,
        "chat_command",
        &child_idents,
    )
    .map_err(|e| e.to_string())?;

    let _ = refresh_rule_cache(rules, pools);

    if scope == "global" && policy == "deny" {
        let mut all_idents = child_idents;
        if let Some(fid) = &norm.fs_identity {
            all_idents.push(fid.clone());
        }
        let _ = execute_retroactive_scrub(pools, &norm.path_key, &all_idents);
    }

    Ok(row)
}
