// ============================================================================
// FILE SUMMARY: Device Indexer & No-LLM "Find Mode" IPC commands (`search_files`,
// `manage_watched_folders`, `set_indexing_state`, `get_index_stats`).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/search-citations/FindModePanel.tsx and
//     frontend/src/features/settings/SettingsModal.tsx.
//   - Calls: crates/lane-local/src/{hybrid_ranker,indexer,fs_identity,path_policy}.rs,
//     crates/storage/src/{repo/index_repo,scrub}.rs, and src-tauri/src/orchestrator/verifier.rs.
// ============================================================================

use crate::error::AppError;
use crate::orchestrator::verifier::{
    check_local_file_freshness, is_executable_or_active_content,
};
use crate::orchestrator::SourceCardDto;
use crate::state::AppState;
use lane_local::fs_identity::volume_id_for_path;
use lane_local::hybrid_ranker::hybrid_search_local;
use lane_local::indexer::{
    crawl_all_watched_folders, sync_recent_top_level_changes, IndexProgressSnapshot,
};
use lane_local::path_policy::expand_and_normalize_path;
use std::path::Path;
use std::sync::atomic::Ordering;
use storage::repo::chats_repo::StoredSourceRow;
use storage::repo::index_repo::{
    add_watched_folder, list_watched_folders, remove_watched_folder, total_indexed_chunks,
    WatchedFolderRow,
};
use storage::scrub::execute_retroactive_scrub;
use tauri::State;
use uuid::Uuid;

#[tauri::command]
pub async fn search_files(
    state: State<'_, AppState>,
    query: String,
    folder_hint: Option<String>,
    ext: Option<String>,
) -> Result<Vec<SourceCardDto>, AppError> {
    // search_files() syncs brand-new downloads, then runs standalone No-LLM "Find Mode" (§1.1 Job 1, §6.6)
    // Called from: frontend/src/features/search-citations/FindModePanel.tsx
    // Connects to: sync_recent_top_level_changes(), hybrid_search_local(), and AppState.find_mode_sources
    if !state.ollama_runtime.is_local_setup_completed() {
        return Err(AppError::Blocked(
            "LOCAL_SETUP_REQUIRED: Set up or connect Ollama in the AI tab before using local filesystem search."
                .to_string(),
        ));
    }
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    sync_recent_top_level_changes(
        &state.pools,
        &state.rules,
        &state.embedder,
        &state.indexer_state,
    )
    .await;
    let rule_snap = state.rules.load();
    let hits = hybrid_search_local(
        &state.pools,
        &rule_snap,
        &state.embedder,
        None,
        &query,
        folder_hint.as_deref(),
        ext.as_deref(),
        15,
    )?;

    if state.find_mode_sources.len() > 500 {
        state.find_mode_sources.clear();
    }

    let mut cards = Vec::with_capacity(hits.len());
    for (idx, h) in hits.into_iter().enumerate() {
        if h.requires_ask_rule_id.is_some() {
            continue;
        }
        let source_id = Uuid::new_v4().to_string();
        let snippet_str: String = h
            .snippet
            .expose_within_local_lane()
            .chars()
            .take(320)
            .collect();
        let (stale, offline) =
            check_local_file_freshness(&state.pools, &h.path, Some(&h.path_key));
        let open_allowed = !is_executable_or_active_content(Path::new(&h.path));

        state.find_mode_sources.insert(
            source_id.clone(),
            StoredSourceRow {
                source_id: source_id.clone(),
                message_id: String::new(),
                citation_num: (idx + 1) as u32,
                source_type: "local_file".to_string(),
                title: h.file_name.clone(),
                location: h.path.clone(),
                path_key: Some(h.path_key.clone()),
                locator_detail: Some(h.locator_detail.clone()),
                snippet: snippet_str.clone(),
                content_hash_at_index: Some(h.content_hash.clone()),
                support_level: "supported".to_string(),
                quote_span: None,
            },
        );

        cards.push(SourceCardDto {
            source_id,
            citation_num: (idx + 1) as u32,
            source_type: "local_file".to_string(),
            title: h.file_name,
            location: h.path,
            locator_detail: Some(h.locator_detail),
            snippet: snippet_str,
            quote_span: None,
            support_level: "supported".to_string(),
            stale,
            offline,
            open_allowed,
        });
    }

    Ok(cards)
}

#[tauri::command]
pub async fn manage_watched_folders(
    state: State<'_, AppState>,
    action: String, // "list" | "add" | "remove" | "reindex"
    path: Option<String>,
) -> Result<Vec<WatchedFolderRow>, AppError> {
    // manage_watched_folders() lists, adds, removes (with retroactive scrub), or re-indexes watched folders
    // Called from: frontend/src/features/{settings/SettingsModal,onboarding/OnboardingWizard}.tsx
    // Connects to: storage::repo::index_repo and crawl_all_watched_folders() in crates/lane-local/src/indexer.rs
    match action.as_str() {
        "add" => {
            if !state.ollama_runtime.is_local_setup_completed() {
                return Err(AppError::Blocked(
                    "LOCAL_SETUP_REQUIRED: Set up or connect Ollama before adding watched device folders."
                        .to_string(),
                ));
            }
            let raw = path.ok_or_else(|| AppError::Validation("Missing folder path".to_string()))?;
            let norm = expand_and_normalize_path(&raw);
            let disk_path = Path::new(&norm.display_path);
            if !disk_path.is_dir() {
                return Err(AppError::Validation("Selected path is not an existing folder".to_string()));
            }
            let vol = volume_id_for_path(disk_path);
            add_watched_folder(&state.pools, &norm.display_path, &vol, true)?;
            state.sync_folder_watcher();
            spawn_reindex_task(&state);
        }
        "remove" => {
            let raw = path.ok_or_else(|| AppError::Validation("Missing folder path".to_string()))?;
            let norm = expand_and_normalize_path(&raw);
            remove_watched_folder(&state.pools, &norm.display_path)?;
            state.sync_folder_watcher();
            execute_retroactive_scrub(&state.pools, &norm.path_key, &[])?;
        }
        "reindex" => {
            if !state.ollama_runtime.is_local_setup_completed() {
                return Err(AppError::Blocked(
                    "LOCAL_SETUP_REQUIRED: Set up or connect Ollama before indexing local folders."
                        .to_string(),
                ));
            }
            state.sync_folder_watcher();
            spawn_reindex_task(&state);
        }
        _ => {}
    }

    Ok(list_watched_folders(&state.pools)?)
}

fn spawn_reindex_task(state: &AppState) {
    // spawn_reindex_task() launches background folder crawling without blocking the UI thread
    // Called from: manage_watched_folders() in backend/src-tauri/src/commands/indexer.rs
    // Connects to: crawl_all_watched_folders() in crates/lane-local/src/indexer.rs
    let pools = state.pools.clone();
    let rules = state.rules.clone();
    let embedder = state.embedder.clone();
    let idx_state = state.indexer_state.clone();
    let cancel = state.app_cancel.child_token();
    tokio::spawn(async move {
        crawl_all_watched_folders(pools, rules, embedder, idx_state, cancel).await;
    });
}

#[tauri::command]
pub fn set_indexing_state(
    state: State<'_, AppState>,
    paused: bool,
) -> Result<IndexProgressSnapshot, AppError> {
    // set_indexing_state() pauses or resumes background crawling and embedding
    // Called from: frontend/src/features/settings/SettingsModal.tsx and Tray menu
    // Connects to: IndexerState.paused AtomicBool in crates/lane-local/src/indexer.rs
    state.indexer_state.paused.store(paused, Ordering::Relaxed);
    get_index_stats(state)
}

#[tauri::command]
pub fn get_index_stats(state: State<'_, AppState>) -> Result<IndexProgressSnapshot, AppError> {
    // get_index_stats() returns live indexing progress, chunk count, and pause status
    // Called from: frontend/src/features/settings/SettingsModal.tsx and CollapsedPill.tsx
    // Connects to: IndexerState atomics and storage::repo::index_repo::total_indexed_chunks()
    let paused = state.indexer_state.paused.load(Ordering::Relaxed);
    let total_chunks = total_indexed_chunks(&state.pools).unwrap_or(0);
    let pause_reason = if paused {
        Some("Paused by user".to_string())
    } else if total_chunks > 500_000 {
        Some("Warning: >500k chunks indexed; consider narrowing watched folders".to_string())
    } else {
        None
    };

    Ok(IndexProgressSnapshot {
        paused,
        pause_reason,
        files_processed: state.indexer_state.files_processed.load(Ordering::Relaxed),
        files_queued: state.indexer_state.files_queued.load(Ordering::Relaxed),
        total_chunks,
    })
}
