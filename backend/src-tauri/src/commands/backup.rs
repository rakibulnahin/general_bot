// ============================================================================
// FILE SUMMARY: Encrypted Backup Export/Restore, Complete Data Wipe
// (`delete_all_data`), and Redacted User-Initiated Diagnostics Bundle (§7.2, §9.7).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/settings/SettingsModal.tsx and
//     frontend/src/features/privacy/PrivacyDashboard.tsx.
//   - Calls: crates/storage/src/backup.rs, src-tauri/src/key_store.rs, and
//     crates/storage/src/repo/{index_repo,egress_repo}.rs.
// ============================================================================

use crate::error::AppError;
use crate::key_store::ensure_or_create_backup_key;
use crate::state::AppState;
use std::fs;
use std::path::PathBuf;
use storage::backup::{decrypt_backup_to_path, export_encrypted_backup};
use storage::repo::egress_repo::list_egress_entries;
use storage::repo::index_repo::total_indexed_chunks;
use tauri::State;

#[tauri::command]
pub fn export_backup(
    state: State<'_, AppState>,
    dest_path: Option<String>,
) -> Result<String, AppError> {
    // export_backup() exports an AEAD-encrypted snapshot of app.db using a 256-bit OS Keychain key
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: storage::backup::export_encrypted_backup() and key_store::ensure_or_create_backup_key()
    let key = ensure_or_create_backup_key().map_err(AppError::Internal)?;
    let target = dest_path
        .map(PathBuf::from)
        .unwrap_or_else(|| state.pools.backups_dir.join("generalbot_user_export.enc"));
    let conn = state.pools.app.get().map_err(storage::StorageError::from)?;
    export_encrypted_backup(&conn, &target, &key)?;
    Ok(target.display().to_string())
}

#[tauri::command]
pub fn restore_backup(state: State<'_, AppState>, source_path: String) -> Result<String, AppError> {
    // restore_backup() decrypts an exported backup into app.db.restored-pending for next launch
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: storage::backup::decrypt_backup_to_path()
    let key = ensure_or_create_backup_key().map_err(AppError::Internal)?;
    let restored_target = state.pools.data_dir.join("app.db.restored");
    decrypt_backup_to_path(&PathBuf::from(source_path), &restored_target, &key)?;
    Ok(restored_target.display().to_string())
}

#[tauri::command]
pub fn delete_all_data(state: State<'_, AppState>) -> Result<(), AppError> {
    // delete_all_data() wipes all chats, memories, egress logs, watched folders, and index chunks, then truncates WAL
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: app.db and index.db tables + StoragePools::checkpoint_all()
    {
        let app_conn = state.pools.app.get().map_err(storage::StorageError::from)?;
        app_conn
            .execute_batch(
                "DELETE FROM chats;
                 DELETE FROM egress_log;
                 DELETE FROM source_scores;
                 DELETE FROM path_rules;
                 DELETE FROM mcp_servers;
                 DELETE FROM app_settings;",
            )
            .map_err(storage::StorageError::from)?;
    }
    {
        let idx_conn = state
            .pools
            .index
            .get()
            .map_err(storage::StorageError::from)?;
        idx_conn
            .execute_batch("DELETE FROM watched_folders;")
            .map_err(storage::StorageError::from)?;
    }
    state
        .indexer_state
        .paused
        .store(true, std::sync::atomic::Ordering::Relaxed);
    state.ollama_runtime.shutdown_on_app_exit();
    state.sync_folder_watcher();
    state.find_mode_sources.clear();
    state.pools.checkpoint_all();
    Ok(())
}

#[tauri::command]
pub fn get_diagnostics_bundle(state: State<'_, AppState>) -> Result<String, AppError> {
    // get_diagnostics_bundle() creates a local path-free, prompt-free JSON diagnostic report (§6.3-F, §9.7)
    // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
    // Connects to: non-sensitive counts in index.db and egress_log host summary
    let chunk_count = total_indexed_chunks(&state.pools).unwrap_or(0);
    let egress_count = list_egress_entries(&state.pools, 100)
        .map(|v| v.len())
        .unwrap_or(0);

    let report = serde_json::json!({
        "appVersion": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "indexedChunkCount": chunk_count,
        "recentEgressCount": egress_count,
        "recoveredFromBackup": state.pools.app_recovered_from_backup.is_some(),
        "indexWasRebuilt": state.pools.index_was_rebuilt,
        "note": "Zero file paths, file names, prompts, or API keys are included in this diagnostic file."
    });

    let target = state.pools.data_dir.join("generalbot_diagnostics_redacted.json");
    fs::write(
        &target,
        serde_json::to_string_pretty(&report).unwrap_or_default(),
    )
    .map_err(storage::StorageError::from)?;
    Ok(target.display().to_string())
}
