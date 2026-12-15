// ============================================================================
// FILE SUMMARY: Online SQLite backup, PRAGMA quick_check integrity verifier,
// corrupt-DB recovery, and ChaCha20-Poly1305 encrypted backup export/restore.
// CONNECTIONS:
//   - Called by: crates/storage/src/lib.rs (startup integrity recovery),
//     crates/storage/src/migrate.rs (pre-migration snapshot), and
//     src-tauri/src/commands/backup.rs (user export/restore commands).
// ============================================================================

use crate::StorageError;
use chacha20poly1305::aead::{Aead, KeyInit, OsRng};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use rand_core::RngCore;
use rusqlite::{backup::Backup, Connection};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn check_db_integrity(conn: &Connection) -> bool {
    // check_db_integrity(conn) executes PRAGMA quick_check and returns true iff result is "ok"
    // Called from: StoragePools::open_and_init() in crates/storage/src/lib.rs
    // Connects to: SQLite PRAGMA quick_check on app.db and index.db
    conn.query_row("PRAGMA quick_check;", [], |row| row.get::<_, String>(0))
        .map(|res| res.eq_ignore_ascii_case("ok"))
        .unwrap_or(false)
}

pub fn create_online_backup(src_conn: &Connection, dest_path: &Path) -> Result<(), StorageError> {
    // create_online_backup() performs a hot, non-blocking SQLite backup to dest_path
    // Called from: crates/storage/src/migrate.rs and src-tauri/src/commands/backup.rs
    // Connects to: rusqlite::backup::Backup writing into backups/ directory
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut dst_conn = Connection::open(dest_path)?;
    let backup = Backup::new(src_conn, &mut dst_conn)?;
    backup.run_to_completion(100, Duration::from_millis(10), None)?;
    Ok(())
}

pub fn find_newest_backup(backups_dir: &Path) -> Option<PathBuf> {
    // find_newest_backup() locates the most recently modified .db snapshot inside backups_dir
    // Called from: StoragePools::open_and_init() when app.db fails PRAGMA quick_check
    // Connects to: backups/ directory in OS app_data_dir
    let entries = fs::read_dir(backups_dir).ok()?;
    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("db"))
        .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
}

pub fn export_encrypted_backup(
    src_conn: &Connection,
    export_file: &Path,
    key_32: &[u8; 32],
) -> Result<(), StorageError> {
    // export_encrypted_backup() snapshots app.db and encrypts it with 256-bit ChaCha20-Poly1305
    // Called from: src-tauri/src/commands/backup.rs (export_backup command)
    // Connects to: create_online_backup() and ChaCha20Poly1305 AEAD cipher
    let tmp_path = export_file.with_extension("tmp_plain.db");
    create_online_backup(src_conn, &tmp_path)?;
    let plaintext = fs::read(&tmp_path)?;
    let _ = fs::remove_file(&tmp_path);

    let cipher = ChaCha20Poly1305::new(key_32.into());
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_ref())
        .map_err(|e| StorageError::Crypto(e.to_string()))?;

    let mut framed = Vec::with_capacity(12 + ciphertext.len());
    framed.extend_from_slice(&nonce_bytes);
    framed.extend_from_slice(&ciphertext);
    fs::write(export_file, framed)?;
    Ok(())
}

pub fn decrypt_backup_to_path(
    encrypted_file: &Path,
    dest_db_path: &Path,
    key_32: &[u8; 32],
) -> Result<(), StorageError> {
    // decrypt_backup_to_path() verifies and decrypts an AEAD-encrypted backup file to dest_db_path
    // Called from: src-tauri/src/commands/backup.rs (restore_backup command)
    // Connects to: ChaCha20Poly1305 AEAD cipher and app.db replacement path
    let framed = fs::read(encrypted_file)?;
    if framed.len() < 13 {
        return Err(StorageError::Crypto("Backup file too short".to_string()));
    }
    let (nonce_bytes, ciphertext) = framed.split_at(12);
    let cipher = ChaCha20Poly1305::new(key_32.into());
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        .map_err(|e| StorageError::Crypto(format!("Decryption failed: {e}")))?;
    fs::write(dest_db_path, plaintext)?;
    Ok(())
}
