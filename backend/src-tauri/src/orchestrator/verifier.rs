// ============================================================================
// FILE SUMMARY: Two-Level Citation Verifier & Safe-Open Executable Classifier
// (§6.3-B, §6.8-C) performing:
//   - Level 1: Strict `[1]..[K]` slot binding to Rust-owned paths/URLs and
//     stripping out-of-range markers.
//   - Level 2: Claim grounding (hard numeric/date check + >=50% lexical overlap
//     OR >=0.60 embedding cosine similarity) producing `supported` / `weak`
//     badges, `quoteSpan`, `stale`, `offline`, and `openAllowed` flags.
// CONNECTIONS:
//   - Called by: src-tauri/src/orchestrator/engine.rs,
//     src-tauri/src/commands/{indexer,window}.rs.
//   - Uses: crates/lane-local/src/embedder.rs and
//     crates/storage/src/repo/{chats_repo,index_repo}.rs.
// ============================================================================

use crate::orchestrator::SourceCardDto;
use lane_local::embedder::LocalEmbedder;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;
use storage::repo::chats_repo::StoredSourceRow;
use storage::repo::index_repo::get_indexed_file_freshness;
use storage::StoragePools;
use uuid::Uuid;

static CITATION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d+)\]").unwrap());
static NUMBER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d+(?:[.,]\d+)?\b").unwrap());

#[derive(Debug, Clone)]
pub struct CandidateSourceSlot {
    pub citation_num: u32,
    pub source_type: String, // "local_file" | "web"
    pub title: String,
    pub location: String,
    pub path_key: Option<String>,
    pub locator_detail: Option<String>,
    pub snippet_plain: String,
    pub content_hash_at_index: Option<String>,
}

pub fn is_executable_or_active_content(path: &Path) -> bool {
    // is_executable_or_active_content() identifies executables/scripts/bundles that MUST be Reveal-only (§6.3-B)
    // Called from: verify_and_build_sources() in verifier.rs and open_source() in commands/window.rs
    // Connects to: SourceCardDto.open_allowed and OS open blocker
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    let blocked_exts = [
        "exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "vbe", "js", "jse", "wsf", "hta",
        "lnk", "reg", "jar", "cpl", "pif", "app", "command", "pkg", "dmg", "tool", "workflow",
        "scpt", "sh", "appx", "msix", "bin", "dylib", "dll", "so",
    ];
    if blocked_exts.contains(&ext.as_str()) {
        return true;
    }

    if path
        .to_string_lossy()
        .to_lowercase()
        .contains(".app/contents/")
    {
        return true;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let safe_doc_exts = [
            "pdf", "md", "txt", "docx", "pptx", "xlsx", "xls", "ods", "csv", "tsv", "png", "jpg",
            "jpeg", "webp", "gif", "avif", "heic", "svg", "bmp", "tiff", "ico", "mp3", "mp4",
            "mov", "wav", "rtf", "log", "xml", "yml", "html", "htm", "json", "yaml", "toml",
        ];
        if !safe_doc_exts.contains(&ext.as_str()) {
            if let Ok(meta) = fs::metadata(path) {
                if (meta.permissions().mode() & 0o111) != 0 {
                    return true;
                }
            }
        }
    }

    false
}

pub fn check_local_file_freshness(
    pools: &StoragePools,
    location: &str,
    path_key: Option<&str>,
) -> (bool, bool) {
    // check_local_file_freshness() returns (stale, offline) by comparing live mtime/size against index.db (§6.3-B)
    // Called from: verify_and_build_sources() in verifier.rs and search_files() in commands/indexer.rs
    // Connects to: storage::repo::index_repo::get_indexed_file_freshness()
    let Some(pk) = path_key else {
        return (false, false);
    };
    let Ok(Some((_hash, idx_mtime, idx_size, availability))) =
        get_indexed_file_freshness(pools, pk)
    else {
        return (false, false);
    };
    if availability != "online" {
        return (false, true);
    }
    let disk_path = Path::new(location);
    let Ok(meta) = fs::metadata(disk_path) else {
        return (true, false);
    };
    let live_size = meta.len() as i64;
    let live_mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(idx_mtime);

    let is_stale = live_size != idx_size || live_mtime != idx_mtime;
    (is_stale, false)
}

pub fn verify_and_build_sources(
    pools: &StoragePools,
    embedder: &LocalEmbedder,
    message_id: &str,
    raw_answer: &str,
    slots: &[CandidateSourceSlot],
) -> (String, Vec<StoredSourceRow>, Vec<SourceCardDto>) {
    // verify_and_build_sources() strips invalid [n] citations, prunes uncited noise slots, renumbers [1..M], and computes Level-2 grounding
    // Called from: run_chat_turn() in backend/src-tauri/src/orchestrator/engine.rs
    // Connects to: StoredSourceRow (persisted in app.db) and SourceCardDto (streamed to React UI)
    let slot_map: HashMap<u32, &CandidateSourceSlot> =
        slots.iter().map(|s| (s.citation_num, s)).collect();

    // Collect valid cited slot numbers in order of first appearance in the model's answer
    let mut cited_order: Vec<u32> = Vec::new();
    for caps in CITATION_RE.captures_iter(raw_answer) {
        let num = caps[1].parse::<u32>().unwrap_or(0);
        if slot_map.contains_key(&num) && !cited_order.contains(&num) {
            cited_order.push(num);
        }
    }

    // If the model explicitly cited specific sources (e.g. [3]), keep ONLY those cited sources and renumber cleanly [1..M]
    let selected_slots: Vec<(&CandidateSourceSlot, u32)> = if !cited_order.is_empty() {
        cited_order
            .iter()
            .enumerate()
            .filter_map(|(idx, old_num)| slot_map.get(old_num).map(|s| (*s, (idx + 1) as u32)))
            .collect()
    } else {
        let mut seen_locs = std::collections::HashSet::new();
        let mut kept = Vec::new();
        for s in slots {
            if seen_locs.insert(s.location.clone()) {
                let new_num = (kept.len() + 1) as u32;
                kept.push((s, new_num));
            }
        }
        kept
    };

    let renumber_map: HashMap<u32, u32> = selected_slots
        .iter()
        .map(|(s, new_num)| (s.citation_num, *new_num))
        .collect();

    let cleaned_answer = CITATION_RE
        .replace_all(raw_answer, |caps: &regex::Captures<'_>| {
            let num = caps[1].parse::<u32>().unwrap_or(0);
            if let Some(new_num) = renumber_map.get(&num) {
                format!("[{new_num}]")
            } else {
                String::new()
            }
        })
        .into_owned();

    let sentences: Vec<&str> = cleaned_answer
        .split(['.', '\n', '!', '?'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    let mut stored_rows = Vec::new();
    let mut ui_cards = Vec::new();

    for (slot, display_num) in selected_slots {
        let tag = format!("[{display_num}]");
        let citing_sentences: Vec<&str> = sentences
            .iter()
            .copied()
            .filter(|s| s.contains(&tag))
            .collect();

        let (support_level, quote_span) = if citing_sentences.is_empty() {
            ("unchecked".to_string(), None)
        } else {
            evaluate_claim_grounding(embedder, &citing_sentences, &slot.snippet_plain)
        };

        let (stale, offline, open_allowed) = if slot.source_type == "local_file" {
            let (st, off) =
                check_local_file_freshness(pools, &slot.location, slot.path_key.as_deref());
            let allow_open = !is_executable_or_active_content(Path::new(&slot.location));
            (st, off, allow_open)
        } else {
            (false, false, true)
        };

        let source_id = Uuid::new_v4().to_string();
        stored_rows.push(StoredSourceRow {
            source_id: source_id.clone(),
            message_id: message_id.to_string(),
            citation_num: display_num,
            source_type: slot.source_type.clone(),
            title: slot.title.clone(),
            location: slot.location.clone(),
            path_key: slot.path_key.clone(),
            locator_detail: slot.locator_detail.clone(),
            snippet: slot.snippet_plain.clone(),
            content_hash_at_index: slot.content_hash_at_index.clone(),
            support_level: support_level.clone(),
            quote_span: quote_span.clone(),
        });

        ui_cards.push(SourceCardDto {
            source_id,
            citation_num: display_num,
            source_type: slot.source_type.clone(),
            title: slot.title.clone(),
            location: slot.location.clone(),
            locator_detail: slot.locator_detail.clone(),
            snippet: slot.snippet_plain.clone(),
            quote_span,
            support_level,
            stale,
            offline,
            open_allowed,
        });
    }

    (cleaned_answer, stored_rows, ui_cards)
}

fn evaluate_claim_grounding(
    embedder: &LocalEmbedder,
    citing_sentences: &[&str],
    chunk_text: &str,
) -> (String, Option<String>) {
    // evaluate_claim_grounding() applies §6.8-C numeric hard check + >=50% lexical OR >=0.60 semantic overlap
    // Called from: verify_and_build_sources() in backend/src-tauri/src/orchestrator/verifier.rs
    // Connects to: LocalEmbedder::embed_text() and SourceCardDto.{support_level,quote_span}
    let combined_claim = citing_sentences.join(". ");
    let chunk_lower = chunk_text.to_lowercase();

    for num_match in NUMBER_RE.find_iter(&combined_claim) {
        let num_str = num_match.as_str();
        let is_citation_idx = combined_claim.contains(&format!("[{num_str}]"));
        if !is_citation_idx && !chunk_text.contains(num_str) {
            return (
                "weak".to_string(),
                best_matching_quote_span(&combined_claim, chunk_text),
            );
        }
    }

    let claim_words: Vec<String> = combined_claim
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 4)
        .map(str::to_string)
        .collect();

    let lexical_ratio = if claim_words.is_empty() {
        1.0
    } else {
        let hits = claim_words
            .iter()
            .filter(|w| chunk_lower.contains(w.as_str()))
            .count();
        (hits as f64) / (claim_words.len() as f64)
    };

    let semantic_ok = if lexical_ratio >= 0.50 {
        true
    } else {
        let v_claim = embedder.embed_text(&combined_claim);
        let v_chunk = embedder.embed_text(chunk_text);
        LocalEmbedder::cosine_similarity(&v_claim, &v_chunk) >= 0.60
    };

    let best_span = best_matching_quote_span(&combined_claim, chunk_text);
    if lexical_ratio >= 0.50 || semantic_ok {
        ("supported".to_string(), best_span)
    } else {
        ("weak".to_string(), best_span)
    }
}

fn best_matching_quote_span(claim: &str, chunk_text: &str) -> Option<String> {
    // best_matching_quote_span() selects the sentence inside chunk_text with highest word overlap for [Show quote]
    // Called from: evaluate_claim_grounding() in backend/src-tauri/src/orchestrator/verifier.rs
    // Connects to: SourceCardDto.quote_span displayed in SourceCardList.tsx
    let claim_terms: HashSet<String> = claim
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 4)
        .map(str::to_string)
        .collect();

    chunk_text
        .split(['.', '\n'])
        .map(str::trim)
        .filter(|s| s.len() >= 15)
        .max_by_key(|cand| {
            let lower = cand.to_lowercase();
            claim_terms
                .iter()
                .filter(|t| lower.contains(t.as_str()))
                .count()
        })
        .map(|s| s.chars().take(240).collect::<String>())
}
