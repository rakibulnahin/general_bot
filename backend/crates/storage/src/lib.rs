// ============================================================================
// FILE SUMMARY: Entry point for crates/storage defining `LocalText` (air-gapped
// device text with zero conversion to PublicText) and `StoragePools` managing
// the split `app.db` (FULL sync) and `index.db` (NORMAL sync) SQLite pools.
// CONNECTIONS:
//   - Submodules: migrate.rs, backup.rs, scrub.rs, and repo/*.rs.
//   - Imported by: crates/lane-local/src/** and src-tauri/src/**.
//   - Never imported by: crates/egress or crates/lane-web.
// ============================================================================

pub mod backup;
pub mod migrate;
pub mod repo;
pub mod scrub;

use backup::{check_db_integrity, find_newest_backup};
use chrono::Utc;
use migrate::{migrate_app_db, migrate_index_db};
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Connection pool error: {0}")]
    Pool(#[from] r2d2::Error),
    #[error("Filesystem I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Database schema version {found} is newer than supported version {supported}; downgrade refused")]
    UnsupportedDowngrade { found: i32, supported: i32 },
    #[error("Encryption error: {0}")]
    Crypto(String),
    #[error("Requested record not found: {0}")]
    NotFound(String),
}

/// Text originating from local files, local chunks, or local-derived summaries/memories.
/// Intentionally implements NO `Display`, NO `serde::Serialize`, NO `Into<String>`, and
/// NO conversion into `privacy_types::PublicText` or `WebQuery` (§6.2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalText(String);

impl LocalText {
    pub fn from_local_source(raw: impl Into<String>) -> Self {
        // LocalText::from_local_source(raw) wraps sensitive device-originated text inside Lane L
        // Called from: crates/storage/src/repo/{index_repo,chats_repo}.rs and crates/lane-local/src/**
        // Connects to: consumed strictly by crates/lane-local/src/loopback_llm.rs and src-tauri/src/orchestrator/engine.rs
        Self(raw.into())
    }

    pub fn expose_within_local_lane(&self) -> &str {
        // LocalText::expose_within_local_lane() borrows local text strictly for local LLM / local UI rendering
        // Called from: crates/lane-local/src/loopback_llm.rs and src-tauri/src/orchestrator/{engine,verifier}.rs
        // Connects to: 127.0.0.1 loopback prompt builder and Tauri local IPC SourceCard display
        &self.0
    }
}

#[derive(Clone)]
pub struct StoragePools {
    pub app: Pool<SqliteConnectionManager>,
    pub index: Pool<SqliteConnectionManager>,
    pub data_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub app_recovered_from_backup: Option<String>,
    pub index_was_rebuilt: bool,
}

impl StoragePools {
    pub fn open_and_init(data_dir: &Path, sqlcipher_hex_key: Option<&str>) -> Result<Self, StorageError> {
        // StoragePools::open_and_init() opens app.db + index.db, verifies integrity, runs migrations, and builds r2d2 pools
        // Called from: src-tauri/src/state.rs during application boot
        // Connects to: migrate::{migrate_app_db,migrate_index_db} and backup::{check_db_integrity,find_newest_backup}
        fs::create_dir_all(data_dir)?;
        let backups_dir = data_dir.join("backups");
        fs::create_dir_all(&backups_dir)?;

        let app_path = data_dir.join("app.db");
        let index_path = data_dir.join("index.db");

        let mut app_recovered_from_backup = None;
        if app_path.exists() {
            let probe = Self::open_raw_connection(&app_path, true, sqlcipher_hex_key);
            let healthy = probe.as_ref().map(check_db_integrity).unwrap_or(false);
            if !healthy {
                let ts = Utc::now().timestamp();
                let corrupt_copy = data_dir.join(format!("app.db.corrupt-{ts}"));
                let _ = fs::rename(&app_path, &corrupt_copy);
                if let Some(newest) = find_newest_backup(&backups_dir) {
                    fs::copy(&newest, &app_path)?;
                    app_recovered_from_backup = Some(newest.display().to_string());
                }
            }
        }

        let mut index_was_rebuilt = false;
        if index_path.exists() {
            let probe = Self::open_raw_connection(&index_path, false, sqlcipher_hex_key);
            let healthy = probe.as_ref().map(check_db_integrity).unwrap_or(false);
            if !healthy {
                let ts = Utc::now().timestamp();
                let corrupt_copy = data_dir.join(format!("index.db.corrupt-{ts}"));
                let _ = fs::rename(&index_path, &corrupt_copy);
                index_was_rebuilt = true;
            }
        }

        {
            let mut app_conn = Self::open_raw_connection(&app_path, true, sqlcipher_hex_key)?;
            migrate_app_db(&mut app_conn, &app_path, &backups_dir)?;
        }
        {
            let mut idx_conn = Self::open_raw_connection(&index_path, false, sqlcipher_hex_key)?;
            migrate_index_db(&mut idx_conn)?;
        }

        let app_key_owned = sqlcipher_hex_key.map(|s| s.to_string());
        let app_mgr = SqliteConnectionManager::file(&app_path).with_init(move |conn| {
            Self::apply_pragmas(conn, true, app_key_owned.as_deref())
        });
        let app_pool = Pool::builder().max_size(8).build(app_mgr)?;

        let idx_key_owned = sqlcipher_hex_key.map(|s| s.to_string());
        let idx_mgr = SqliteConnectionManager::file(&index_path).with_init(move |conn| {
            Self::apply_pragmas(conn, false, idx_key_owned.as_deref())
        });
        let idx_pool = Pool::builder().max_size(8).build(idx_mgr)?;

        Ok(Self {
            app: app_pool,
            index: idx_pool,
            data_dir: data_dir.to_path_buf(),
            backups_dir,
            app_recovered_from_backup,
            index_was_rebuilt,
        })
    }

    fn open_raw_connection(
        path: &Path,
        is_app_db: bool,
        sqlcipher_hex_key: Option<&str>,
    ) -> Result<Connection, StorageError> {
        // StoragePools::open_raw_connection() opens a single SQLite file and applies mandatory pragmas
        // Called from: StoragePools::open_and_init() in crates/storage/src/lib.rs
        // Connects to: StoragePools::apply_pragmas()
        let conn = Connection::open(path)?;
        Self::apply_pragmas(&conn, is_app_db, sqlcipher_hex_key)?;
        Ok(conn)
    }

    fn apply_pragmas(
        conn: &Connection,
        is_app_db: bool,
        sqlcipher_hex_key: Option<&str>,
    ) -> Result<(), rusqlite::Error> {
        // StoragePools::apply_pragmas() configures WAL, foreign_keys, secure_delete, and per-DB synchronous level (§5.2)
        // Called from: SqliteConnectionManager::with_init and open_raw_connection in crates/storage/src/lib.rs
        // Connects to: SQLite engine configuration for app.db and index.db
        if cfg!(feature = "sqlcipher") {
            if let Some(hex_key) = sqlcipher_hex_key {
                conn.pragma_update(None, "key", format!("x'{hex_key}'"))?;
            }
        }
        let sync_pragma = if is_app_db {
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA secure_delete = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = FULL;
             PRAGMA cache_size = -8000;"
        } else {
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA secure_delete = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -16000;
             PRAGMA mmap_size = 268435456;"
        };
        conn.execute_batch(sync_pragma)?;
        Ok(())
    }

    pub fn checkpoint_all(&self) {
        // StoragePools::checkpoint_all() truncates WAL files on both app.db and index.db during CleanQuit or delete
        // Called from: src-tauri/src/lib.rs (CleanQuit hook) and src-tauri/src/commands/chat.rs (delete_chat)
        // Connects to: app.db and index.db SQLite WAL journals
        if let Ok(conn) = self.app.get() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
        if let Ok(conn) = self.index.get() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }
}
