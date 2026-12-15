-- ============================================================================
-- FILE SUMMARY: Initial schema migration (user_version = 1) for index.db storing
-- rebuildable file index state: watched_folders, indexed_files, file_chunks,
-- FTS5 keyword index (with rename re-sync trigger), and 384-d vector table.
-- CONNECTIONS:
--   - Executed by: crates/storage/src/migrate.rs on index.db startup.
--   - Queried/Mutated by: crates/storage/src/repo/index_repo.rs,
--     crates/storage/src/scrub.rs, and crates/lane-local/src/hybrid_ranker.rs.
-- ============================================================================

CREATE TABLE IF NOT EXISTS embedding_meta (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    model_name TEXT NOT NULL,
    dimensions INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS watched_folders (
    id              TEXT PRIMARY KEY,
    path            TEXT NOT NULL UNIQUE,
    volume_id       TEXT NOT NULL,
    recursive       INTEGER NOT NULL DEFAULT 1,
    enabled         INTEGER NOT NULL DEFAULT 1,
    availability    TEXT NOT NULL DEFAULT 'online' CHECK (availability IN ('online', 'offline')),
    last_scanned_at INTEGER,
    added_at        INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS indexed_files (
    id            TEXT PRIMARY KEY,
    folder_id     TEXT NOT NULL REFERENCES watched_folders(id) ON DELETE CASCADE,
    path          TEXT NOT NULL UNIQUE,
    path_key      TEXT NOT NULL,
    file_name     TEXT NOT NULL,
    parent_dir    TEXT NOT NULL,
    extension     TEXT NOT NULL,
    file_kind     TEXT NOT NULL,
    size_bytes    INTEGER NOT NULL,
    content_hash  TEXT NOT NULL,
    fs_identity   TEXT NOT NULL,
    modified_at   INTEGER NOT NULL,
    indexed_at    INTEGER NOT NULL,
    index_status  TEXT NOT NULL CHECK (index_status IN
                  ('indexed','metadata_only','failed','skipped_cloud_placeholder','too_large')),
    error_message TEXT
);
CREATE INDEX IF NOT EXISTS idx_files_key    ON indexed_files(path_key);
CREATE INDEX IF NOT EXISTS idx_files_parent ON indexed_files(parent_dir);
CREATE INDEX IF NOT EXISTS idx_files_mtime  ON indexed_files(modified_at DESC);
CREATE INDEX IF NOT EXISTS idx_files_ident  ON indexed_files(fs_identity);

CREATE TABLE IF NOT EXISTS file_chunks (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    file_id       TEXT NOT NULL REFERENCES indexed_files(id) ON DELETE CASCADE,
    chunk_index   INTEGER NOT NULL,
    location_type TEXT NOT NULL CHECK (location_type IN ('lines','page','section','sheet','slide','filename_only')),
    line_start    INTEGER,
    line_end      INTEGER,
    page_num      INTEGER,
    section_title TEXT NOT NULL DEFAULT '',
    content       TEXT NOT NULL,
    token_count   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_chunks_file ON file_chunks(file_id, chunk_index);

CREATE VIRTUAL TABLE IF NOT EXISTS file_chunks_fts USING fts5(
    content,
    file_name,
    section_title,
    file_id UNINDEXED,
    tokenize = 'porter unicode61'
);

CREATE TABLE IF NOT EXISTS file_chunk_vectors (
    chunk_id  INTEGER PRIMARY KEY REFERENCES file_chunks(id) ON DELETE CASCADE,
    embedding BLOB NOT NULL
);

CREATE TRIGGER IF NOT EXISTS trg_chunks_ai AFTER INSERT ON file_chunks
BEGIN
    INSERT INTO file_chunks_fts(rowid, content, file_name, section_title, file_id)
    SELECT NEW.id, NEW.content, f.file_name, NEW.section_title, NEW.file_id
    FROM indexed_files f WHERE f.id = NEW.file_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_chunks_ad AFTER DELETE ON file_chunks
BEGIN
    DELETE FROM file_chunks_fts WHERE rowid = OLD.id;
    DELETE FROM file_chunk_vectors WHERE chunk_id = OLD.id;
END;

CREATE TRIGGER IF NOT EXISTS trg_files_rename AFTER UPDATE OF file_name ON indexed_files
WHEN OLD.file_name <> NEW.file_name
BEGIN
    DELETE FROM file_chunks_fts WHERE file_id = OLD.id;
    INSERT INTO file_chunks_fts(rowid, content, file_name, section_title, file_id)
    SELECT c.id, c.content, NEW.file_name, c.section_title, c.file_id
    FROM file_chunks c WHERE c.file_id = NEW.id;
END;
