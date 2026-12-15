// ============================================================================
// FILE SUMMARY: Hybrid Retrieval & Reciprocal Rank Fusion (RRF) Engine (§6.6)
// combining FTS5 BM25 (k=50) + 384-d cosine vectors (k=50), over-fetch rule
// filtering, filename boosts, recency tie-breakers, and Bayesian feedback weights.
// Also powers No-LLM "Find Mode" (`search_files` IPC command).
// CONNECTIONS:
//   - Uses: crates/lane-local/src/{embedder,path_policy}.rs and
//     crates/storage/src/repo/{index_repo,feedback_repo}.rs.
//   - Called by: crates/lane-local/src/tools.rs (`search_local`) and
//     src-tauri/src/commands/indexer.rs (`search_files` Find mode).
// ============================================================================

use crate::embedder::LocalEmbedder;
use crate::path_policy::{PathVerdict, RuleCache};
use chrono::Utc;
use std::collections::HashMap;
use storage::repo::feedback_repo::load_source_weights;
use storage::repo::index_repo::{search_fts_top_k, search_vectors_top_k, RawChunkCandidate};
use storage::{LocalText, StorageError, StoragePools};

#[derive(Debug, Clone)]
pub struct RankedLocalHit {
    pub chunk_id: i64,
    pub file_id: String,
    pub path: String,
    pub path_key: String,
    pub fs_identity: String,
    pub file_name: String,
    pub extension: String,
    pub content_hash: String,
    pub availability: String,
    pub locator_detail: String,
    pub snippet: LocalText,
    pub final_score: f64,
    pub requires_ask_rule_id: Option<String>,
}

pub fn build_fts_query(raw_query: &str) -> String {
    // build_fts_query() sanitizes arbitrary user query text into a safe FTS5 prefix/OR expression
    // Called from: hybrid_search_local() in crates/lane-local/src/hybrid_ranker.rs
    // Connects to: storage::repo::index_repo::search_fts_top_k()
    let tokens: Vec<String> = raw_query
        .split_whitespace()
        .map(|t| {
            t.chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
                .collect::<String>()
        })
        .filter(|t| t.len() >= 2)
        .take(10)
        .map(|t| format!("\"{t}\"*"))
        .collect();
    tokens.join(" OR ")
}

pub fn format_locator_detail(cand: &RawChunkCandidate) -> String {
    // format_locator_detail() formats page, line range, slide, or sheet metadata for SourceCard display
    // Called from: hybrid_search_local() in crates/lane-local/src/hybrid_ranker.rs
    // Connects to: SourceCard.locatorDetail in frontend/src/shared/types/ipc.ts
    match cand.location_type.as_str() {
        "page" => format!("page {}", cand.page_num.unwrap_or(1)),
        "slide" => format!("slide {}", cand.page_num.unwrap_or(1)),
        "sheet" => format!(
            "{} rows {}-{}",
            if cand.section_title.is_empty() {
                "Sheet"
            } else {
                &cand.section_title
            },
            cand.line_start.unwrap_or(1),
            cand.line_end.unwrap_or(1)
        ),
        "lines" => format!(
            "lines {}-{}",
            cand.line_start.unwrap_or(1),
            cand.line_end.unwrap_or(1)
        ),
        "filename_only" => "filename match".to_string(),
        _ => {
            if cand.section_title.is_empty() {
                "document section".to_string()
            } else {
                cand.section_title.clone()
            }
        }
    }
}

pub fn hybrid_search_local(
    pools: &StoragePools,
    rules: &RuleCache,
    embedder: &LocalEmbedder,
    active_chat_id: Option<&str>,
    query: &str,
    folder_hint: Option<&str>,
    file_ext: Option<&str>,
    top_k: usize,
) -> Result<Vec<RankedLocalHit>, StorageError> {
    // hybrid_search_local() executes §6.6 over-fetch (k=50) + rule filter + RRF fusion * feedback * recency
    // Called from: crates/lane-local/src/tools.rs and src-tauri/src/commands/indexer.rs (`search_files`)
    // Connects to: index.db FTS5 + vectors and app.db `source_scores`
    let fts_expr = build_fts_query(query);
    let fts_raw = search_fts_top_k(pools, &fts_expr, 50)?;
    let query_vec = embedder.embed_text(query);
    let vec_raw = search_vectors_top_k(pools, &query_vec, 50)?;

    let folder_filter = folder_hint.map(|f| f.to_lowercase());
    let ext_filter = file_ext.map(|e| e.trim_start_matches('.').to_lowercase());

    let mut candidate_map: HashMap<i64, (RawChunkCandidate, Option<usize>, Option<usize>, Option<String>)> =
        HashMap::new();

    let mut fts_kept = 0_usize;
    for cand in fts_raw {
        if fts_kept >= 25 {
            break;
        }
        if !passes_optional_filters(&cand, folder_filter.as_deref(), ext_filter.as_deref()) {
            continue;
        }
        match rules.evaluate_key_and_identity(&cand.path_key, Some(&cand.fs_identity), active_chat_id)
        {
            PathVerdict::Deny => continue,
            PathVerdict::Ask { rule_id, .. } => {
                fts_kept += 1;
                candidate_map.insert(cand.chunk_id, (cand, Some(fts_kept), None, Some(rule_id)));
            }
            PathVerdict::Allow => {
                fts_kept += 1;
                candidate_map.insert(cand.chunk_id, (cand, Some(fts_kept), None, None));
            }
        }
    }

    let mut vec_kept = 0_usize;
    for (cand, _sim) in vec_raw {
        if vec_kept >= 25 {
            break;
        }
        if !passes_optional_filters(&cand, folder_filter.as_deref(), ext_filter.as_deref()) {
            continue;
        }
        match rules.evaluate_key_and_identity(&cand.path_key, Some(&cand.fs_identity), active_chat_id)
        {
            PathVerdict::Deny => continue,
            PathVerdict::Ask { rule_id, .. } => {
                vec_kept += 1;
                candidate_map
                    .entry(cand.chunk_id)
                    .and_modify(|e| e.2 = Some(vec_kept))
                    .or_insert((cand, None, Some(vec_kept), Some(rule_id)));
            }
            PathVerdict::Allow => {
                vec_kept += 1;
                candidate_map
                    .entry(cand.chunk_id)
                    .and_modify(|e| e.2 = Some(vec_kept))
                    .or_insert((cand, None, Some(vec_kept), None));
            }
        }
    }

    let path_keys: Vec<String> = candidate_map
        .values()
        .map(|(c, _, _, _)| c.path_key.clone())
        .collect();
    let feedback_weights = load_source_weights(pools, &path_keys)?;

    let query_tokens: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .filter(|t| t.len() >= 2)
        .map(str::to_string)
        .collect();
    let now_epoch = Utc::now().timestamp();

    let mut ranked: Vec<RankedLocalHit> = candidate_map
        .into_values()
        .filter(|(c, _, _, _)| c.availability == "online")
        .map(|(cand, r_fts, r_vec, ask_rule)| {
            let fts_term = r_fts.map(|r| 1.0 / (60.0 + r as f64)).unwrap_or(0.0);
            let vec_term = r_vec.map(|r| 1.0 / (60.0 + r as f64)).unwrap_or(0.0);
            let lower_name = cand.file_name.to_lowercase();
            let b_name = if query_tokens.iter().any(|qt| lower_name.contains(qt)) {
                0.015
            } else {
                0.0
            };

            let w_feedback = *feedback_weights.get(&cand.path_key).unwrap_or(&1.0);
            let age_days = ((now_epoch - cand.modified_at).max(0) as f64) / 86_400.0;
            let w_recency = 1.0 + 0.05 * (-age_days / 30.0).exp();

            let final_score = (fts_term + vec_term + b_name) * w_feedback * w_recency;
            let locator_detail = format_locator_detail(&cand);

            RankedLocalHit {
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
                snippet: cand.content,
                final_score,
                requires_ask_rule_id: ask_rule,
            }
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.final_score
            .partial_cmp(&a.final_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ranked.truncate(top_k);
    Ok(ranked)
}

fn passes_optional_filters(
    cand: &RawChunkCandidate,
    folder_hint: Option<&str>,
    ext_filter: Option<&str>,
) -> bool {
    // passes_optional_filters() checks optional folder substring and file extension hints
    // Called from: hybrid_search_local() in crates/lane-local/src/hybrid_ranker.rs
    // Connects to: search_local tool arguments
    if let Some(fh) = folder_hint.filter(|s| !s.is_empty()) {
        if !cand.path_key.contains(fh) {
            return false;
        }
    }
    if let Some(ext) = ext_filter.filter(|s| !s.is_empty()) {
        if cand.extension != ext {
            return false;
        }
    }
    true
}
