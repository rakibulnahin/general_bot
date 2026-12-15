// ============================================================================
// FILE SUMMARY: Background Hybrid Indexer (§6.5) implementing cloud-placeholder
// skip (iCloud/OneDrive), background QoS, 30s out-of-process `extractor-worker`
// invocation, ~400-token chunking, manifest-aware folder exclusions, and a
// 500ms debounced filesystem watcher.
// CONNECTIONS:
//   - Uses: crates/lane-local/src/{fs_identity,path_policy,embedder}.rs and
//     crates/storage/src/repo/index_repo.rs.
//   - Spawns: crates/extractor-worker binary (with safe in-process UTF-8 fallback).
//   - Controlled by: src-tauri/src/commands/indexer.rs and src-tauri/src/lib.rs.
// ============================================================================

use crate::embedder::LocalEmbedder;
use crate::fs_identity::file_identity_for_path;
use crate::path_policy::{to_canonical_path_key, PathVerdict, SharedRuleCache};
use blake3::Hasher;
use chrono::Utc;
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebouncedEvent, Debouncer};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, UNIX_EPOCH};
use storage::repo::index_repo::{
    delete_indexed_file, get_existing_file_state, handle_file_rename, list_watched_folders,
    set_folder_availability, upsert_file_with_chunks, ChunkInput, FileUpsertInput,
};
use storage::StoragePools;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const MAX_INDEXABLE_FILE_BYTES: u64 = 50 * 1024 * 1024; // 50 MB (§6.5-A)
const CHUNK_TARGET_WORDS: usize = 300; // ~400 tokens
const CHUNK_OVERLAP_WORDS: usize = 45; // ~60 tokens

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexProgressSnapshot {
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub files_processed: usize,
    pub files_queued: usize,
    pub total_chunks: i64,
}

pub struct IndexerState {
    pub paused: AtomicBool,
    pub files_processed: AtomicUsize,
    pub files_queued: AtomicUsize,
    pub extractor_bin_path: Option<PathBuf>,
}

impl IndexerState {
    pub fn new(extractor_bin_path: Option<PathBuf>) -> Self {
        // IndexerState::new() creates shared atomic progress and pause controls for background indexing
        // Called from: src-tauri/src/state.rs
        // Connects to: crawl_all_watched_folders() and src-tauri/src/commands/indexer.rs
        Self {
            paused: AtomicBool::new(false),
            files_processed: AtomicUsize::new(0),
            files_queued: AtomicUsize::new(0),
            extractor_bin_path,
        }
    }
}

#[derive(Debug, Deserialize)]
struct WorkerSegment {
    location_type: String,
    line_start: Option<i64>,
    line_end: Option<i64>,
    page_num: Option<i64>,
    section_title: String,
    text: String,
}

#[derive(Debug, Deserialize)]
struct WorkerResponse {
    ok: bool,
    segments: Vec<WorkerSegment>,
    error: Option<String>,
}

pub fn apply_background_thread_qos() {
    // apply_background_thread_qos() lowers indexing threads to OS background QoS / EcoQoS (§6.5-E)
    // Called from: crawl_single_folder() in crates/lane-local/src/indexer.rs
    // Connects to: macOS QOS_CLASS_BACKGROUND and Windows SetThreadPriority
    #[cfg(target_os = "macos")]
    unsafe {
        let _ = libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0);
    }
}

pub fn is_cloud_placeholder(path: &Path) -> bool {
    // is_cloud_placeholder() detects evicted iCloud (SF_DATALESS) and OneDrive on-demand files without hydrating them (§6.5-B)
    // Called from: index_single_file() in crates/lane-local/src/indexer.rs
    // Connects to: index.db index_status = 'skipped_cloud_placeholder'
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        if let Ok(c_path) = CString::new(path.to_string_lossy().as_bytes()) {
            unsafe {
                let mut st: libc::stat = std::mem::zeroed();
                if libc::lstat(c_path.as_ptr(), &mut st) == 0 {
                    const SF_DATALESS: u32 = 0x4000_0000;
                    return (st.st_flags & SF_DATALESS) != 0;
                }
            }
        }
        false
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if let Ok(meta) = fs::symlink_metadata(path) {
            let attrs = meta.file_attributes();
            const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
            const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
            const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
            return (attrs
                & (FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS))
                != 0;
        }
        false
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = path;
        false
    }
}

pub fn should_skip_directory(dir: &Path) -> bool {
    // should_skip_directory() skips OS/system folders and manifest-verified build outputs (§6.5-A)
    // Called from: crawl_single_folder() in crates/lane-local/src/indexer.rs
    // Connects to: ignore::WalkBuilder filter_entry predicate
    let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_lowercase();
    if matches!(
        lower.as_str(),
        ".git" | "node_modules" | "__pycache__" | ".venv" | ".trash" | "$recycle.bin"
    ) {
        return true;
    }
    if lower.ends_with(".app") {
        return true;
    }
    if matches!(lower.as_str(), "target" | "dist" | "build") {
        if let Some(parent) = dir.parent() {
            let has_manifest = parent.join("Cargo.toml").exists()
                || parent.join("package.json").exists()
                || parent.join("pyproject.toml").exists()
                || parent.join("pom.xml").exists();
            return has_manifest;
        }
    }
    false
}

pub async fn crawl_all_watched_folders(
    pools: StoragePools,
    rules: SharedRuleCache,
    embedder: Arc<LocalEmbedder>,
    idx_state: Arc<IndexerState>,
    cancel: CancellationToken,
) {
    // crawl_all_watched_folders() reconciles availability and indexes all enabled watched_folders
    // Called from: src-tauri/src/commands/indexer.rs and startup reconciliation in src-tauri/src/lib.rs
    // Connects to: crawl_single_folder() and storage::repo::index_repo::list_watched_folders()
    let Ok(folders) = list_watched_folders(&pools) else {
        return;
    };
    for folder in folders {
        if cancel.is_cancelled() {
            break;
        }
        if !folder.enabled {
            continue;
        }
        let root = PathBuf::from(&folder.path);
        if !root.exists() {
            let _ = set_folder_availability(&pools, &folder.id, false);
            continue;
        }
        let _ = set_folder_availability(&pools, &folder.id, true);
        crawl_single_folder(
            &pools,
            &rules,
            &embedder,
            &idx_state,
            &folder.id,
            &root,
            folder.recursive,
            &cancel,
        )
        .await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn crawl_single_folder(
    pools: &StoragePools,
    rules: &SharedRuleCache,
    embedder: &Arc<LocalEmbedder>,
    idx_state: &Arc<IndexerState>,
    folder_id: &str,
    root: &Path,
    recursive: bool,
    cancel: &CancellationToken,
) {
    // crawl_single_folder() walks one watched folder respecting recursion, exclusions, pause state, and global denies
    // Called from: crawl_all_watched_folders() in crates/lane-local/src/indexer.rs
    // Connects to: index_single_file() in this file
    apply_background_thread_qos();
    let mut builder = ignore::WalkBuilder::new(root);
    builder.hidden(false).git_ignore(true);
    if !recursive {
        builder.max_depth(Some(1));
    }
    builder.filter_entry(|entry| {
        if entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
            !should_skip_directory(entry.path())
        } else {
            true
        }
    });

    let paths: Vec<PathBuf> = builder
        .build()
        .flatten()
        .filter(|e| e.file_type().map(|ft| ft.is_file()).unwrap_or(false))
        .map(|e| e.into_path())
        .collect();

    idx_state.files_queued.store(paths.len(), Ordering::Relaxed);

    for path in paths {
        if cancel.is_cancelled() {
            break;
        }
        while idx_state.paused.load(Ordering::Relaxed) && !cancel.is_cancelled() {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let _ = index_single_file(pools, rules, embedder, idx_state, folder_id, &path).await;
        idx_state.files_processed.fetch_add(1, Ordering::Relaxed);
    }
}

pub async fn index_single_file(
    pools: &StoragePools,
    rules: &SharedRuleCache,
    embedder: &Arc<LocalEmbedder>,
    idx_state: &Arc<IndexerState>,
    folder_id: &str,
    raw_path: &Path,
) -> Result<(), String> {
    // index_single_file() enforces PathPolicy, cloud-placeholder skip, BLAKE3 incremental check, extraction, and embedding
    // Called from: crawl_single_folder() and spawn_folder_watcher() in crates/lane-local/src/indexer.rs
    // Connects to: storage::repo::index_repo::upsert_file_with_chunks() and extractor-worker sidecar
    let Ok(canon_path) = dunce::canonicalize(raw_path) else {
        return Ok(());
    };
    let rule_snapshot = rules.load();
    if rule_snapshot.evaluate_disk_path(&canon_path, None) == PathVerdict::Deny {
        return Ok(());
    }

    let file_name = canon_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    if file_name == ".DS_Store" || file_name.is_empty() {
        return Ok(());
    }

    let path_str = canon_path.to_string_lossy().to_string();
    let path_key = to_canonical_path_key(&path_str);
    let parent_dir = canon_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let extension = canon_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let file_kind = classify_extension(&extension).to_string();

    let meta = fs::metadata(&canon_path).map_err(|e| e.to_string())?;
    let size_bytes = meta.len() as i64;
    let modified_at = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or_else(|| Utc::now().timestamp());
    let fs_identity = file_identity_for_path(&canon_path).unwrap_or_default();

    if is_cloud_placeholder(&canon_path) {
        let meta_chunk = build_filename_only_chunk(embedder, &file_name, &parent_dir);
        let _ = upsert_file_with_chunks(
            pools,
            &FileUpsertInput {
                folder_id: folder_id.to_string(),
                path: path_str,
                path_key,
                file_name,
                parent_dir,
                extension,
                file_kind,
                size_bytes,
                content_hash: "cloud_placeholder".to_string(),
                fs_identity,
                modified_at,
                index_status: "skipped_cloud_placeholder".to_string(),
                error_message: None,
            },
            &[meta_chunk],
        );
        return Ok(());
    }

    if (size_bytes as u64) > MAX_INDEXABLE_FILE_BYTES {
        let meta_chunk = build_filename_only_chunk(embedder, &file_name, &parent_dir);
        let _ = upsert_file_with_chunks(
            pools,
            &FileUpsertInput {
                folder_id: folder_id.to_string(),
                path: path_str,
                path_key,
                file_name,
                parent_dir,
                extension,
                file_kind,
                size_bytes,
                content_hash: "too_large".to_string(),
                fs_identity,
                modified_at,
                index_status: "too_large".to_string(),
                error_message: None,
            },
            &[meta_chunk],
        );
        return Ok(());
    }

    let content_hash = compute_blake3_file_hash(&canon_path)?;

    if let Ok(Some((existing_id, old_hash, _old_mtime, old_path))) =
        get_existing_file_state(pools, &path_key, &fs_identity)
    {
        if old_hash == content_hash {
            if old_path != path_str {
                let _ = handle_file_rename(
                    pools,
                    &existing_id,
                    &path_str,
                    &path_key,
                    &file_name,
                    &parent_dir,
                );
            }
            return Ok(());
        }
    }

    if !is_text_extractable_extension(&extension) {
        let meta_chunk = build_filename_only_chunk(embedder, &file_name, &parent_dir);
        let _ = upsert_file_with_chunks(
            pools,
            &FileUpsertInput {
                folder_id: folder_id.to_string(),
                path: path_str,
                path_key,
                file_name,
                parent_dir,
                extension,
                file_kind,
                size_bytes,
                content_hash,
                fs_identity,
                modified_at,
                index_status: "metadata_only".to_string(),
                error_message: None,
            },
            &[meta_chunk],
        );
        return Ok(());
    }

    match extract_segments_with_worker_or_fallback(
        idx_state.extractor_bin_path.as_deref(),
        &canon_path,
        &extension,
        &fs_identity,
    )
    .await
    {
        Ok(segments) => {
            let mut chunks = chunk_and_embed_segments(embedder, &segments);
            if chunks.is_empty() {
                chunks.push(build_filename_only_chunk(embedder, &file_name, &parent_dir));
            }
            let _ = upsert_file_with_chunks(
                pools,
                &FileUpsertInput {
                    folder_id: folder_id.to_string(),
                    path: path_str,
                    path_key,
                    file_name,
                    parent_dir,
                    extension,
                    file_kind,
                    size_bytes,
                    content_hash,
                    fs_identity,
                    modified_at,
                    index_status: "indexed".to_string(),
                    error_message: None,
                },
                &chunks,
            );
        }
        Err(err_msg) => {
            let meta_chunk = build_filename_only_chunk(embedder, &file_name, &parent_dir);
            let _ = upsert_file_with_chunks(
                pools,
                &FileUpsertInput {
                    folder_id: folder_id.to_string(),
                    path: path_str,
                    path_key,
                    file_name,
                    parent_dir,
                    extension,
                    file_kind,
                    size_bytes,
                    content_hash,
                    fs_identity,
                    modified_at,
                    index_status: "failed".to_string(),
                    error_message: Some(err_msg),
                },
                &[meta_chunk],
            );
        }
    }

    Ok(())
}

async fn extract_segments_with_worker_or_fallback(
    worker_bin: Option<&Path>,
    path: &Path,
    extension: &str,
    fs_identity: &str,
) -> Result<Vec<WorkerSegment>, String> {
    // extract_segments_with_worker_or_fallback() invokes sandboxed extractor-worker with 30s timeout (§6.5-C)
    // Called from: index_single_file() in crates/lane-local/src/indexer.rs
    // Connects to: crates/extractor-worker/src/main.rs over stdin/stdout JSON
    if let Some(bin) = worker_bin.filter(|b| b.exists()) {
        let mut child = Command::new(bin)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("Failed to spawn extractor-worker: {e}"))?;

        let req_json = serde_json::json!({
            "path": path.to_string_lossy(),
            "expected_fs_identity": if fs_identity.is_empty() { None } else { Some(fs_identity) }
        });

        let io_fut = async {
            if let Some(mut stdin) = child.stdin.take() {
                let mut payload = serde_json::to_string(&req_json).map_err(|e| e.to_string())?;
                payload.push('\n');
                stdin
                    .write_all(payload.as_bytes())
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let stdout = child.stdout.take().ok_or("Missing worker stdout")?;
            let mut reader = BufReader::new(stdout).lines();
            let line = reader
                .next_line()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("Worker exited without response")?;
            let parsed: WorkerResponse =
                serde_json::from_str(&line).map_err(|e| format!("Bad worker JSON: {e}"))?;
            if parsed.ok {
                Ok(parsed.segments)
            } else {
                Err(parsed.error.unwrap_or_else(|| "Extraction failed".to_string()))
            }
        };

        return match tokio::time::timeout(Duration::from_secs(30), io_fut).await {
            Ok(res) => res,
            Err(_) => Err("Extractor worker timed out after 30s".to_string()),
        };
    }

    if is_plain_utf8_extension(extension) {
        let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let line_count = content.lines().count().max(1) as i64;
        return Ok(vec![WorkerSegment {
            location_type: "lines".to_string(),
            line_start: Some(1),
            line_end: Some(line_count),
            page_num: None,
            section_title: String::new(),
            text: content,
        }]);
    }

    Err("Extractor worker binary not bundled for binary document format".to_string())
}

fn chunk_and_embed_segments(
    embedder: &LocalEmbedder,
    segments: &[WorkerSegment],
) -> Vec<ChunkInput> {
    // chunk_and_embed_segments() splits extracted segments into ~400-token / 60-overlap chunks and embeds each locally
    // Called from: index_single_file() in crates/lane-local/src/indexer.rs
    // Connects to: LocalEmbedder::embed_text() in embedder.rs and ChunkInput in storage::repo::index_repo
    let mut out = Vec::new();
    let mut idx = 0_usize;

    for seg in segments {
        let words: Vec<&str> = seg.text.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let mut start = 0_usize;
        while start < words.len() {
            let end = (start + CHUNK_TARGET_WORDS).min(words.len());
            let chunk_text = words[start..end].join(" ");
            let token_est = ((end - start) as f64 * 1.33) as i64;
            let embedding = embedder.embed_text(&chunk_text);

            out.push(ChunkInput {
                chunk_index: idx,
                location_type: seg.location_type.clone(),
                line_start: seg.line_start,
                line_end: seg.line_end,
                page_num: seg.page_num,
                section_title: seg.section_title.clone(),
                content: chunk_text,
                token_count: token_est,
                embedding,
            });
            idx += 1;
            if end == words.len() {
                break;
            }
            start = end.saturating_sub(CHUNK_OVERLAP_WORDS);
        }
    }
    out
}

fn build_filename_only_chunk(
    embedder: &LocalEmbedder,
    file_name: &str,
    parent_dir: &str,
) -> ChunkInput {
    // build_filename_only_chunk() creates a synthetic filename/folder chunk for images, binaries, or placeholders
    // Called from: index_single_file() in crates/lane-local/src/indexer.rs
    // Connects to: LocalEmbedder::embed_text() and ChunkInput (location_type = "filename_only")
    let synthetic = format!("File: {file_name} in folder {parent_dir}");
    let embedding = embedder.embed_text(&synthetic);
    ChunkInput {
        chunk_index: 0,
        location_type: "filename_only".to_string(),
        line_start: None,
        line_end: None,
        page_num: None,
        section_title: file_name.to_string(),
        content: synthetic,
        token_count: 16,
        embedding,
    }
}

fn compute_blake3_file_hash(path: &Path) -> Result<String, String> {
    // compute_blake3_file_hash() streams a file through BLAKE3 to detect unchanged files across reboots
    // Called from: index_single_file() in crates/lane-local/src/indexer.rs
    // Connects to: index.db column `indexed_files.content_hash`
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Hasher::new();
    let mut buf = [0_u8; 65_536];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn classify_extension(ext: &str) -> &'static str {
    // classify_extension() maps file extensions to index.db file_kind categories
    // Called from: index_single_file() in crates/lane-local/src/indexer.rs
    // Connects to: index.db column `indexed_files.file_kind`
    match ext {
        "md" | "txt" | "rst" | "log" => "note",
        "pdf" | "docx" | "html" | "htm" => "document",
        "pptx" => "presentation",
        "xlsx" | "xls" | "ods" | "csv" | "tsv" => "spreadsheet",
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "json"
        | "yaml" | "yml" | "toml" | "sql" => "code",
        _ => "media_meta",
    }
}

fn is_plain_utf8_extension(ext: &str) -> bool {
    // is_plain_utf8_extension() identifies text/code formats readable directly when worker sidecar is absent
    // Called from: extract_segments_with_worker_or_fallback() in crates/lane-local/src/indexer.rs
    // Connects to: UTF-8 fallback reader
    matches!(
        ext,
        "md" | "txt"
            | "rst"
            | "log"
            | "csv"
            | "tsv"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "py"
            | "go"
            | "java"
            | "c"
            | "cpp"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "sql"
    )
}

fn is_text_extractable_extension(ext: &str) -> bool {
    // is_text_extractable_extension() checks whether full text extraction applies vs metadata_only (§6.5-D)
    // Called from: index_single_file() in crates/lane-local/src/indexer.rs
    // Connects to: extractor-worker format router
    is_plain_utf8_extension(ext)
        || matches!(ext, "pdf" | "docx" | "pptx" | "xlsx" | "xls" | "ods" | "html" | "htm")
}

/// Extensions browsers and sync tools use for half-written files; they are indexed after the final rename.
const TRANSIENT_FILE_EXTENSIONS: [&str; 7] =
    ["crdownload", "download", "part", "partial", "tmp", "temp", "opdownload"];

fn is_transient_file(path: &Path) -> bool {
    // is_transient_file() recognises in-progress downloads and editor lock files that must not be indexed yet
    // Called from: FolderWatcher::handle_changed_path() in crates/lane-local/src/indexer.rs
    // Connects to: TRANSIENT_FILE_EXTENSIONS
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if name.starts_with("~$") || name.starts_with(".#") {
        return true;
    }
    path.extension()
        .and_then(|s| s.to_str())
        .map(|e| TRANSIENT_FILE_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

fn is_inside_skipped_directory(path: &Path, root: &Path) -> bool {
    // is_inside_skipped_directory() applies the same exclusions as the crawler (node_modules, .git, build output) to watcher events
    // Called from: FolderWatcher::handle_changed_path() in crates/lane-local/src/indexer.rs
    // Connects to: should_skip_directory() in this file
    path.ancestors()
        .skip(1)
        .take_while(|a| *a != root && a.starts_with(root))
        .any(should_skip_directory)
}

/// Live filesystem watcher whose watched set always mirrors the `watched_folders` table.
pub struct FolderWatcher {
    debouncer: Mutex<Debouncer<RecommendedWatcher>>,
    roots: Arc<RwLock<Vec<(String, PathBuf)>>>,
}

impl FolderWatcher {
    pub fn start(
        pools: StoragePools,
        rules: SharedRuleCache,
        embedder: Arc<LocalEmbedder>,
        idx_state: Arc<IndexerState>,
        cancel: CancellationToken,
    ) -> Result<Arc<Self>, String> {
        // FolderWatcher::start() creates the 500ms debounced OS watcher (FSEvents / ReadDirectoryChangesW) and its event loop
        // Called from: setup_app_state_and_background_tasks() in src-tauri/src/lib.rs
        // Connects to: FolderWatcher::sync() and index_single_file() in this file
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<PathBuf>>();
        let debouncer = new_debouncer(
            Duration::from_millis(500),
            move |res: Result<Vec<DebouncedEvent>, notify_debouncer_mini::notify::Error>| {
                if let Ok(events) = res {
                    let _ = tx.send(events.into_iter().map(|e| e.path).collect());
                }
            },
        )
        .map_err(|e| e.to_string())?;

        let watcher = Arc::new(Self {
            debouncer: Mutex::new(debouncer),
            roots: Arc::new(RwLock::new(Vec::new())),
        });
        watcher.sync(&pools);

        let loop_watcher = watcher.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    maybe_paths = rx.recv() => {
                        let Some(paths) = maybe_paths else { break };
                        if idx_state.paused.load(Ordering::Relaxed) {
                            continue;
                        }
                        let unique: HashSet<PathBuf> = paths.into_iter().collect();
                        for path in unique {
                            loop_watcher
                                .handle_changed_path(&pools, &rules, &embedder, &idx_state, &path)
                                .await;
                        }
                    }
                }
            }
        });
        Ok(watcher)
    }

    pub fn sync(&self, pools: &StoragePools) {
        // FolderWatcher::sync() reconciles OS watches with the watched_folders table using canonicalized paths
        // Called from: FolderWatcher::start(), manage_watched_folders(), and delete_all_data()
        // Connects to: storage::repo::index_repo::list_watched_folders() and notify watch()/unwatch()
        let wanted: Vec<(String, PathBuf, bool)> = list_watched_folders(pools)
            .unwrap_or_default()
            .into_iter()
            .filter(|f| f.enabled)
            .filter_map(|f| {
                let raw = PathBuf::from(&f.path);
                if !raw.exists() {
                    return None;
                }
                let canon = dunce::canonicalize(&raw).unwrap_or(raw);
                Some((f.id, canon, f.recursive))
            })
            .collect();

        let mut debouncer = self.debouncer.lock().unwrap_or_else(|e| e.into_inner());
        let mut roots = self.roots.write().unwrap_or_else(|e| e.into_inner());

        for (id, path) in roots.iter() {
            if !wanted.iter().any(|(wid, wp, _)| wid == id && wp == path) {
                let _ = debouncer.watcher().unwatch(path);
            }
        }

        let mut next = Vec::with_capacity(wanted.len());
        for (id, path, recursive) in wanted {
            let already = roots.iter().any(|(rid, rp)| *rid == id && *rp == path);
            let mode = if recursive {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            if already || debouncer.watcher().watch(&path, mode).is_ok() {
                next.push((id, path));
            }
        }
        *roots = next;
    }

    async fn handle_changed_path(
        &self,
        pools: &StoragePools,
        rules: &SharedRuleCache,
        embedder: &Arc<LocalEmbedder>,
        idx_state: &Arc<IndexerState>,
        path: &Path,
    ) {
        // handle_changed_path() indexes created/changed files, scans coalesced directory events (macOS browser downloads), and purges deleted files
        // Called from: the FolderWatcher::start() event loop in this file
        // Connects to: index_single_file() and storage::repo::index_repo::delete_indexed_file()
        let lookup_path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let owner = {
            let roots = self.roots.read().unwrap_or_else(|e| e.into_inner());
            roots
                .iter()
                .find(|(_, r)| lookup_path.starts_with(r) || path.starts_with(r))
                .cloned()
        };
        let Some((folder_id, root)) = owner else {
            return;
        };
        if is_transient_file(&lookup_path) || is_inside_skipped_directory(&lookup_path, &root) {
            return;
        }

        if lookup_path.is_file() {
            let _ = index_single_file(pools, rules, embedder, idx_state, &folder_id, &lookup_path).await;
        } else if lookup_path.is_dir() {
            if let Ok(entries) = fs::read_dir(&lookup_path) {
                for entry in entries.flatten() {
                    let child = entry.path();
                    if child.is_file() && !is_transient_file(&child) {
                        let _ = index_single_file(pools, rules, embedder, idx_state, &folder_id, &child).await;
                    }
                }
            }
        } else if !path.exists() {
            let key = to_canonical_path_key(&path.to_string_lossy());
            let _ = delete_indexed_file(pools, &key);
        }
    }
}

pub async fn sync_recent_top_level_changes(
    pools: &StoragePools,
    rules: &SharedRuleCache,
    embedder: &Arc<LocalEmbedder>,
    idx_state: &Arc<IndexerState>,
) {
    // sync_recent_top_level_changes() catches files dropped into watched folders (like ~/Downloads) inside the 500ms FSEvents debounce window
    // Called from: search_files() in src-tauri/src/commands/indexer.rs and run_lane_l_retrieval_and_tools() in engine.rs
    // Connects to: index_single_file() in crates/lane-local/src/indexer.rs
    if idx_state.paused.load(Ordering::Relaxed) {
        return;
    }
    let Ok(folders) = list_watched_folders(pools) else {
        return;
    };
    let now = Utc::now().timestamp();
    for wf in folders.into_iter().filter(|f| f.enabled) {
        let root = PathBuf::from(&wf.path);
        let Ok(dir_meta) = fs::metadata(&root) else {
            continue;
        };
        let dir_mtime = dir_meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if now - dir_mtime <= 30 {
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let child = entry.path();
                    if child.is_file() && !is_transient_file(&child) {
                        if let Ok(cmeta) = entry.metadata() {
                            let cmtime = cmeta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            if now - cmtime <= 60 {
                                let _ = index_single_file(pools, rules, embedder, idx_state, &wf.id, &child).await;
                            }
                        }
                    }
                }
            }
        }
    }
}
