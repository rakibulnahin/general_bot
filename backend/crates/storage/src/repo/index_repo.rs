// ============================================================================
// FILE SUMMARY: Repository for index.db managing watched_folders, indexed_files,
// file_chunks, FTS5 BM25 keyword retrieval, and 384-dim cosine vector search.
// CONNECTIONS:
//   - Called by: crates/lane-local/src/indexer/**, crates/lane-local/src/hybrid_ranker.rs,
//     crates/lane-local/src/tools.rs, and src-tauri/src/commands/{indexer,window}.rs.
//   - Connects to: index.db tables `watched_folders`, `indexed_files`,
//     `file_chunks`, `file_chunks_fts`, and `file_chunk_vectors`.
// ============================================================================

use crate::{LocalText, StorageError, StoragePools};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFolderRow {
    pub id: String,
    pub path: String,
    pub volume_id: String,
    pub recursive: bool,
    pub enabled: bool,
    pub availability: String,
    pub last_scanned_at: Option<i64>,
    pub indexed_file_count: i64,
}

#[derive(Debug, Clone)]
pub struct ChunkInput {
    pub chunk_index: usize,
    pub location_type: String,
    pub line_start: Option<i64>,
    pub line_end: Option<i64>,
    pub page_num: Option<i64>,
    pub section_title: String,
    pub content: String,
    pub token_count: i64,
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct FileUpsertInput {
    pub folder_id: String,
    pub path: String,
    pub path_key: String,
    pub file_name: String,
    pub parent_dir: String,
    pub extension: String,
    pub file_kind: String,
    pub size_bytes: i64,
    pub content_hash: String,
    pub fs_identity: String,
    pub modified_at: i64,
    pub index_status: String,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RawChunkCandidate {
    pub chunk_id: i64,
    pub file_id: String,
    pub path: String,
    pub path_key: String,
    pub fs_identity: String,
    pub file_name: String,
    pub extension: String,
    pub content_hash: String,
    pub modified_at: i64,
    pub availability: String,
    pub location_type: String,
    pub line_start: Option<i64>,
    pub line_end: Option<i64>,
    pub page_num: Option<i64>,
    pub section_title: String,
    pub content: LocalText,
}

pub fn add_watched_folder(
    pools: &StoragePools,
    canonical_path: &str,
    volume_id: &str,
    recursive: bool,
) -> Result<WatchedFolderRow, StorageError> {
    // add_watched_folder() registers an opt-in user folder in index.db for background indexing
    // Called from: src-tauri/src/commands/indexer.rs
    // Connects to: index.db table `watched_folders`
    let conn = pools.index.get()?;
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO watched_folders (id, path, volume_id, recursive, enabled, availability, added_at)
         VALUES (?1, ?2, ?3, ?4, 1, 'online', ?5)
         ON CONFLICT(path) DO UPDATE SET enabled = 1, availability = 'online'",
        params![id, canonical_path, volume_id, i64::from(recursive), now],
    )?;
    let actual_id: String = conn.query_row(
        "SELECT id FROM watched_folders WHERE path = ?1",
        params![canonical_path],
        |r| r.get(0),
    )?;
    Ok(WatchedFolderRow {
        id: actual_id,
        path: canonical_path.to_string(),
        volume_id: volume_id.to_string(),
        recursive,
        enabled: true,
        availability: "online".to_string(),
        last_scanned_at: None,
        indexed_file_count: 0,
    })
}

pub fn remove_watched_folder(pools: &StoragePools, path: &str) -> Result<(), StorageError> {
    // remove_watched_folder() deletes a watched folder (cascading indexed_files, chunks, FTS5, vectors)
    // Called from: src-tauri/src/commands/indexer.rs
    // Connects to: index.db table `watched_folders`
    let conn = pools.index.get()?;
    conn.execute("DELETE FROM watched_folders WHERE path = ?1", params![path])?;
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    Ok(())
}

pub fn list_watched_folders(pools: &StoragePools) -> Result<Vec<WatchedFolderRow>, StorageError> {
    // list_watched_folders() returns watched folders with their current indexed file counts
    // Called from: src-tauri/src/commands/indexer.rs and crates/lane-local/src/indexer/watcher.rs
    // Connects to: index.db tables `watched_folders` and `indexed_files`
    let conn = pools.index.get()?;
    let mut stmt = conn.prepare(
        "SELECT wf.id, wf.path, wf.volume_id, wf.recursive, wf.enabled, wf.availability, wf.last_scanned_at,
                (SELECT COUNT(*) FROM indexed_files f WHERE f.folder_id = wf.id)
         FROM watched_folders wf ORDER BY wf.added_at ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(WatchedFolderRow {
            id: r.get(0)?,
            path: r.get(1)?,
            volume_id: r.get(2)?,
            recursive: r.get::<_, i64>(3)? != 0,
            enabled: r.get::<_, i64>(4)? != 0,
            availability: r.get(5)?,
            last_scanned_at: r.get(6)?,
            indexed_file_count: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn delete_indexed_file(pools: &StoragePools, path_key: &str) -> Result<(), StorageError> {
    // delete_indexed_file() removes one deleted file from the index (chunks, FTS5 and vectors cascade) without touching chat history
    // Called from: FolderWatcher event loop in crates/lane-local/src/indexer.rs when a watched file disappears
    // Connects to: index.db table `indexed_files` (cascades to file_chunks, file_chunks_fts, file_chunk_vectors)
    let conn = pools.index.get()?;
    conn.execute("DELETE FROM indexed_files WHERE path_key = ?1", params![path_key])?;
    Ok(())
}

pub fn set_folder_availability(pools: &StoragePools, folder_id: &str, online: bool) -> Result<(), StorageError> {
    // set_folder_availability() marks removable volumes online/offline without purging indexed data (§6.5-F)
    // Called from: crates/lane-local/src/indexer/volumes.rs
    // Connects to: index.db table `watched_folders`
    let conn = pools.index.get()?;
    let state = if online { "online" } else { "offline" };
    conn.execute(
        "UPDATE watched_folders SET availability = ?1 WHERE id = ?2",
        params![state, folder_id],
    )?;
    Ok(())
}

pub fn get_existing_file_state(
    pools: &StoragePools,
    path_key: &str,
    fs_identity: &str,
) -> Result<Option<(String, String, i64, String)>, StorageError> {
    // get_existing_file_state() checks if a file already exists by path_key or fs_identity (rename detection)
    // Called from: crates/lane-local/src/indexer/crawler.rs
    // Connects to: index.db table `indexed_files`
    let conn = pools.index.get()?;
    let by_key = conn
        .query_row(
            "SELECT id, content_hash, modified_at, path FROM indexed_files WHERE path_key = ?1",
            params![path_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    if by_key.is_some() {
        return Ok(by_key);
    }
    conn.query_row(
        "SELECT id, content_hash, modified_at, path FROM indexed_files WHERE fs_identity = ?1",
        params![fs_identity],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()
    .map_err(StorageError::from)
}

pub fn get_indexed_file_freshness(
    pools: &StoragePools,
    path_key: &str,
) -> Result<Option<(String, i64, i64, String)>, StorageError> {
    // get_indexed_file_freshness() returns (content_hash, modified_at, size_bytes, availability) for stale-badge check
    // Called from: src-tauri/src/commands/window.rs and src-tauri/src/orchestrator/verifier.rs
    // Connects to: index.db tables `indexed_files` and `watched_folders`
    let conn = pools.index.get()?;
    conn.query_row(
        "SELECT f.content_hash, f.modified_at, f.size_bytes, wf.availability
         FROM indexed_files f
         JOIN watched_folders wf ON wf.id = f.folder_id
         WHERE f.path_key = ?1",
        params![path_key],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()
    .map_err(StorageError::from)
}

pub fn handle_file_rename(
    pools: &StoragePools,
    file_id: &str,
    new_path: &str,
    new_path_key: &str,
    new_file_name: &str,
    new_parent_dir: &str,
) -> Result<(), StorageError> {
    // handle_file_rename() updates a moved/renamed file without re-embedding (trg_files_rename syncs FTS5)
    // Called from: crates/lane-local/src/indexer/crawler.rs
    // Connects to: index.db table `indexed_files` and trigger `trg_files_rename`
    let conn = pools.index.get()?;
    conn.execute(
        "UPDATE indexed_files SET path = ?1, path_key = ?2, file_name = ?3, parent_dir = ?4 WHERE id = ?5",
        params![new_path, new_path_key, new_file_name, new_parent_dir, file_id],
    )?;
    Ok(())
}

pub fn upsert_file_with_chunks(
    pools: &StoragePools,
    file: &FileUpsertInput,
    chunks: &[ChunkInput],
) -> Result<String, StorageError> {
    // upsert_file_with_chunks() atomically writes indexed_files, file_chunks, FTS5 triggers, and 384-d vector blobs
    // Called from: crates/lane-local/src/indexer/crawler.rs
    // Connects to: index.db tables `indexed_files`, `file_chunks`, `file_chunks_fts`, and `file_chunk_vectors`
    let mut conn = pools.index.get()?;
    let tx = conn.transaction()?;
    let now = Utc::now().timestamp();

    let existing_id: Option<String> = tx
        .query_row(
            "SELECT id FROM indexed_files WHERE path = ?1",
            params![file.path],
            |r| r.get(0),
        )
        .optional()?;

    let file_id = existing_id.unwrap_or_else(|| Uuid::new_v4().to_string());

    tx.execute(
        "INSERT INTO indexed_files (id, folder_id, path, path_key, file_name, parent_dir, extension, file_kind,
            size_bytes, content_hash, fs_identity, modified_at, indexed_at, index_status, error_message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(id) DO UPDATE SET
            path = excluded.path,
            path_key = excluded.path_key,
            file_name = excluded.file_name,
            parent_dir = excluded.parent_dir,
            size_bytes = excluded.size_bytes,
            content_hash = excluded.content_hash,
            fs_identity = excluded.fs_identity,
            modified_at = excluded.modified_at,
            indexed_at = excluded.indexed_at,
            index_status = excluded.index_status,
            error_message = excluded.error_message",
        params![
            file_id,
            file.folder_id,
            file.path,
            file.path_key,
            file.file_name,
            file.parent_dir,
            file.extension,
            file.file_kind,
            file.size_bytes,
            file.content_hash,
            file.fs_identity,
            file.modified_at,
            now,
            file.index_status,
            file.error_message
        ],
    )?;

    tx.execute("DELETE FROM file_chunks WHERE file_id = ?1", params![file_id])?;

    for ch in chunks {
        tx.execute(
            "INSERT INTO file_chunks (file_id, chunk_index, location_type, line_start, line_end, page_num, section_title, content, token_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                file_id,
                ch.chunk_index as i64,
                ch.location_type,
                ch.line_start,
                ch.line_end,
                ch.page_num,
                ch.section_title,
                ch.content,
                ch.token_count
            ],
        )?;
        let chunk_id = tx.last_insert_rowid();
        if !ch.embedding.is_empty() {
            let blob = floats_to_le_bytes(&ch.embedding);
            tx.execute(
                "INSERT INTO file_chunk_vectors (chunk_id, embedding) VALUES (?1, ?2)",
                params![chunk_id, blob],
            )?;
        }
    }

    tx.commit()?;
    Ok(file_id)
}

fn floats_to_le_bytes(vec: &[f32]) -> Vec<u8> {
    // floats_to_le_bytes() serializes a 384-d f32 embedding slice into little-endian bytes for SQLite BLOB storage
    // Called from: upsert_file_with_chunks() in crates/storage/src/repo/index_repo.rs
    // Connects to: index.db table `file_chunk_vectors`
    let mut bytes = Vec::with_capacity(vec.len() * 4);
    for f in vec {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    bytes
}

fn le_bytes_to_cosine(blob: &[u8], query_vec: &[f32]) -> f32 {
    // le_bytes_to_cosine() computes dot-product cosine similarity over L2-normalized 384-d embeddings
    // Called from: search_vectors_top_k() in crates/storage/src/repo/index_repo.rs
    // Connects to: hybrid_ranker.rs semantic leg scoring
    if blob.len() != query_vec.len() * 4 {
        return -1.0;
    }
    let mut dot = 0.0_f32;
    for (i, qv) in query_vec.iter().enumerate() {
        let off = i * 4;
        let fv = f32::from_le_bytes([blob[off], blob[off + 1], blob[off + 2], blob[off + 3]]);
        dot += fv * (*qv);
    }
    dot
}

pub fn search_fts_top_k(
    pools: &StoragePools,
    fts_match_expr: &str,
    limit: usize,
) -> Result<Vec<RawChunkCandidate>, StorageError> {
    // search_fts_top_k() runs BM25 keyword search (content 1x, file_name 3x, section_title 2x) over-fetching k=50
    // Called from: crates/lane-local/src/hybrid_ranker.rs
    // Connects to: index.db virtual table `file_chunks_fts` joined with `file_chunks` and `indexed_files`
    if fts_match_expr.trim().is_empty() {
        return Ok(Vec::new());
    }
    let conn = pools.index.get()?;
    let mut stmt = conn.prepare(
        "SELECT c.id, f.id, f.path, f.path_key, f.fs_identity, f.file_name, f.extension, f.content_hash,
                f.modified_at, wf.availability, c.location_type, c.line_start, c.line_end, c.page_num,
                c.section_title, c.content
         FROM file_chunks_fts fts
         JOIN file_chunks c ON c.id = fts.rowid
         JOIN indexed_files f ON f.id = c.file_id
         JOIN watched_folders wf ON wf.id = f.folder_id
         WHERE file_chunks_fts MATCH ?1
         ORDER BY bm25(file_chunks_fts, 1.0, 3.0, 2.0) ASC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![fts_match_expr, limit as i64], map_raw_candidate)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn search_vectors_top_k(
    pools: &StoragePools,
    query_vec: &[f32],
    limit: usize,
) -> Result<Vec<(RawChunkCandidate, f32)>, StorageError> {
    // search_vectors_top_k() finds top-k nearest semantic chunks by cosine similarity in index.db
    // Called from: crates/lane-local/src/hybrid_ranker.rs
    // Connects to: index.db table `file_chunk_vectors` joined with `file_chunks` and `indexed_files`
    if query_vec.is_empty() {
        return Ok(Vec::new());
    }
    let conn = pools.index.get()?;
    let mut stmt = conn.prepare("SELECT chunk_id, embedding FROM file_chunk_vectors")?;
    let mut scored: Vec<(i64, f32)> = stmt
        .query_map([], |r| {
            let cid: i64 = r.get(0)?;
            let blob: Vec<u8> = r.get(1)?;
            Ok((cid, le_bytes_to_cosine(&blob, query_vec)))
        })?
        .filter_map(|res| res.ok())
        .filter(|(_, sim)| *sim > 0.15)
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(limit);

    let mut out = Vec::with_capacity(scored.len());
    let mut detail_stmt = conn.prepare(
        "SELECT c.id, f.id, f.path, f.path_key, f.fs_identity, f.file_name, f.extension, f.content_hash,
                f.modified_at, wf.availability, c.location_type, c.line_start, c.line_end, c.page_num,
                c.section_title, c.content
         FROM file_chunks c
         JOIN indexed_files f ON f.id = c.file_id
         JOIN watched_folders wf ON wf.id = f.folder_id
         WHERE c.id = ?1",
    )?;

    for (cid, sim) in scored {
        if let Some(cand) = detail_stmt.query_row(params![cid], map_raw_candidate).optional()? {
            out.push((cand, sim));
        }
    }
    Ok(out)
}

pub fn read_file_chunk_by_locator(
    pools: &StoragePools,
    file_id: &str,
    line_or_page_start: i64,
) -> Result<Option<RawChunkCandidate>, StorageError> {
    // read_file_chunk_by_locator() fetches a specific chunk inside an allowed file_id for `read_file_chunk` tool
    // Called from: crates/lane-local/src/tools.rs
    // Connects to: index.db tables `file_chunks` and `indexed_files`
    let conn = pools.index.get()?;
    conn.query_row(
        "SELECT c.id, f.id, f.path, f.path_key, f.fs_identity, f.file_name, f.extension, f.content_hash,
                f.modified_at, wf.availability, c.location_type, c.line_start, c.line_end, c.page_num,
                c.section_title, c.content
         FROM file_chunks c
         JOIN indexed_files f ON f.id = c.file_id
         JOIN watched_folders wf ON wf.id = f.folder_id
         WHERE c.file_id = ?1
           AND (IFNULL(c.page_num, 0) >= ?2 OR IFNULL(c.line_end, 0) >= ?2)
         ORDER BY c.chunk_index ASC LIMIT 1",
        params![file_id, line_or_page_start],
        map_raw_candidate,
    )
    .optional()
    .map_err(StorageError::from)
}

pub fn total_indexed_chunks(pools: &StoragePools) -> Result<i64, StorageError> {
    // total_indexed_chunks() counts total indexed chunks to enforce the 500k brute-force scale warning (§6.5-G)
    // Called from: src-tauri/src/commands/indexer.rs
    // Connects to: index.db table `file_chunks`
    let conn = pools.index.get()?;
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM file_chunks", [], |r| r.get(0))?;
    Ok(count)
}

fn map_raw_candidate(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawChunkCandidate> {
    // map_raw_candidate() converts a joined chunk/file row into RawChunkCandidate wrapping content in LocalText
    // Called from: search_fts_top_k, search_vectors_top_k, and read_file_chunk_by_locator in index_repo.rs
    // Connects to: LocalText::from_local_source() in crates/storage/src/lib.rs
    let text: String = r.get(15)?;
    Ok(RawChunkCandidate {
        chunk_id: r.get(0)?,
        file_id: r.get(1)?,
        path: r.get(2)?,
        path_key: r.get(3)?,
        fs_identity: r.get(4)?,
        file_name: r.get(5)?,
        extension: r.get(6)?,
        content_hash: r.get(7)?,
        modified_at: r.get(8)?,
        availability: r.get(9)?,
        location_type: r.get(10)?,
        line_start: r.get(11)?,
        line_end: r.get(12)?,
        page_num: r.get(13)?,
        section_title: r.get(14)?,
        content: LocalText::from_local_source(text),
    })
}
