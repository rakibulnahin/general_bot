// ============================================================================
// FILE SUMMARY: Forward-only SQLite migration runner tracked via PRAGMA user_version
// with pre-migration backup protection and downgrade refusal (§5.3).
// CONNECTIONS:
//   - Called by: crates/storage/src/lib.rs during StoragePools::open_and_init().
//   - Executes: crates/storage/src/migrations/app/001_init.sql and
//     crates/storage/src/migrations/index/001_init.sql.
//   - Calls: crates/storage/src/backup.rs before migrating app.db.
// ============================================================================

use crate::backup::create_online_backup;
use crate::StorageError;
use rusqlite::Connection;
use std::path::Path;

const APP_MIGRATION_V1: &str = include_str!("migrations/app/001_init.sql");
const INDEX_MIGRATION_V1: &str = include_str!("migrations/index/001_init.sql");

pub const CURRENT_APP_DB_VERSION: i32 = 1;
pub const CURRENT_INDEX_DB_VERSION: i32 = 1;

pub fn migrate_app_db(conn: &mut Connection, app_db_path: &Path, backups_dir: &Path) -> Result<(), StorageError> {
    // migrate_app_db() checks PRAGMA user_version on app.db, backs up before upgrading, and refuses downgrades
    // Called from: StoragePools::open_and_init() in crates/storage/src/lib.rs
    // Connects to: migrations/app/001_init.sql and backup::create_online_backup() in backup.rs
    let current_ver: i32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;

    if current_ver > CURRENT_APP_DB_VERSION {
        return Err(StorageError::UnsupportedDowngrade {
            found: current_ver,
            supported: CURRENT_APP_DB_VERSION,
        });
    }

    if current_ver < 1 {
        if app_db_path.exists() && current_ver > 0 {
            let backup_target = backups_dir.join(format!("app-pre-v{}.db", current_ver + 1));
            create_online_backup(conn, &backup_target)?;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(APP_MIGRATION_V1)?;
        tx.pragma_update(None, "user_version", 1)?;
        tx.commit()?;
    }

    Ok(())
}

pub fn migrate_index_db(conn: &mut Connection) -> Result<(), StorageError> {
    // migrate_index_db() runs forward-only schema migrations on rebuildable index.db
    // Called from: StoragePools::open_and_init() and rebuild_index_db() in crates/storage/src/lib.rs
    // Connects to: migrations/index/001_init.sql
    let current_ver: i32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;

    if current_ver > CURRENT_INDEX_DB_VERSION {
        return Err(StorageError::UnsupportedDowngrade {
            found: current_ver,
            supported: CURRENT_INDEX_DB_VERSION,
        });
    }

    if current_ver < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(INDEX_MIGRATION_V1)?;
        tx.pragma_update(None, "user_version", 1)?;
        tx.commit()?;
    }

    Ok(())
}
