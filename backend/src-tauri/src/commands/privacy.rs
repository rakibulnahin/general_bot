// ============================================================================
// FILE SUMMARY: Privacy Dashboard, Egress Log, OS Disk-Encryption Status
// (FileVault / BitLocker), and Tool Manifest inspection IPC commands (§7.2, §8.3).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/privacy/PrivacyDashboard.tsx.
//   - Calls: crates/storage/src/repo/{egress_repo,llm_repo,settings_repo}.rs,
//     crates/lane-local/src/tools.rs, src-tauri/src/commands/models.rs, and
//     src-tauri/src/key_store.rs.
// ============================================================================

use crate::commands::models::active_web_summarizer_label;
use crate::error::AppError;
use crate::key_store::{get_key_status, KeyStatusDto};
use crate::state::AppState;
use lane_local::tools::local_tool_manifests;
use privacy_types::manifest::ToolManifest;
use privacy_types::Lane;
use semver::Version;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use storage::repo::egress_repo::{clear_egress_entries, list_egress_entries, EgressEntryDto};
use storage::repo::llm_repo::list_llm_providers;
use storage::repo::settings_repo::{get_setting_string, set_setting_string};
use tauri::State;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyStatusDto {
    pub privacy_mode: String, // "standard" | "strict"
    pub local_model: String,
    pub local_llm_online: bool,
    pub web_provider: String,
    pub web_summarizer_label: String,
    pub configured_cloud_providers: usize,
    pub brave_key: KeyStatusDto,
    pub tavily_key: KeyStatusDto,
    pub os_disk_encryption: String,
    pub egress_count: usize,
    pub tool_manifests: Vec<ToolManifest>,
}

#[tauri::command]
pub async fn get_privacy_status(state: State<'_, AppState>) -> Result<PrivacyStatusDto, AppError> {
    // get_privacy_status() aggregates lane status, masked Keychain status, FileVault/BitLocker check, and tool manifests
    // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
    // Connects to: app.db settings/egress_log/llm_providers, key_store::get_key_status(), and detect_os_disk_encryption()
    let privacy_mode = get_setting_string(&state.pools, "privacy_mode")
        .ok()
        .flatten()
        .unwrap_or_else(|| "standard".to_string());
    let local_model = get_setting_string(&state.pools, "local_model")
        .ok()
        .flatten()
        .unwrap_or_else(|| "qwen2.5:7b".to_string());
    let web_provider = get_setting_string(&state.pools, "web_provider")
        .ok()
        .flatten()
        .unwrap_or_else(|| "auto".to_string());

    let web_summarizer_label = if state.ollama_runtime.is_global_cloud_ai_active() {
        active_web_summarizer_label(&state.pools)
    } else {
        "Cloud API Stopped (Local / Direct only)".to_string()
    };
    let configured_cloud_providers = list_llm_providers(&state.pools)
        .map(|v| v.len())
        .unwrap_or(0);

    let local_llm_online = state.ollama_runtime.is_global_local_ai_active()
        && state.loopback_llm.probe_health().await;
    let egress_entries = list_egress_entries(&state.pools, 200)?;

    let mut manifests = local_tool_manifests();
    manifests.push(ToolManifest {
        id: "search_web".to_string(),
        description: "Search public web providers using validated <=400-char WebQuery".to_string(),
        version: Version::new(1, 0, 0),
        lane: Lane::Web,
        reads_local: false,
        network: true,
        writes_local: false,
        requires_user_confirm: false,
        input_schema: serde_json::json!({ "type": "object", "properties": { "query": { "type": "string" } } }),
    });
    manifests.push(ToolManifest {
        id: "fetch_page".to_string(),
        description: "SSRF-safe, cookie-less public HTML page text reader".to_string(),
        version: Version::new(1, 0, 0),
        lane: Lane::Web,
        reads_local: false,
        network: true,
        writes_local: false,
        requires_user_confirm: false,
        input_schema: serde_json::json!({ "type": "object", "properties": { "url": { "type": "string" } } }),
    });

    Ok(PrivacyStatusDto {
        privacy_mode,
        local_model,
        local_llm_online,
        web_provider,
        web_summarizer_label,
        configured_cloud_providers,
        brave_key: get_key_status("BRAVE_SEARCH_KEY"),
        tavily_key: get_key_status("TAVILY_API_KEY"),
        os_disk_encryption: detect_os_disk_encryption(),
        egress_count: egress_entries.len(),
        tool_manifests: manifests,
    })
}

fn detect_os_disk_encryption() -> String {
    // detect_os_disk_encryption() checks FileVault on macOS or BitLocker status on Windows (§5.1 Tier C)
    // Called from: get_privacy_status() in backend/src-tauri/src/commands/privacy.rs
    // Connects to: macOS `fdesetup status` or Windows status label
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("/usr/bin/fdesetup").arg("status").output() {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("FileVault is On") {
                return "FileVault: On".to_string();
            } else if text.contains("FileVault is Off") {
                return "FileVault: Off (enable in macOS Settings)".to_string();
            }
        }
        "FileVault: Unknown".to_string()
    }
    #[cfg(windows)]
    {
        "Windows Per-User AppData (check BitLocker in Windows Security)".to_string()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        "OS Disk Encryption: Unknown".to_string()
    }
}

#[tauri::command]
pub fn set_privacy_mode(state: State<'_, AppState>, mode: String) -> Result<(), AppError> {
    // set_privacy_mode() switches between 'standard' and 'strict' (preview every web query)
    // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
    // Connects to: storage::repo::settings_repo::set_setting_string("privacy_mode")
    if mode != "standard" && mode != "strict" {
        return Err(AppError::Validation(
            "mode must be 'standard' or 'strict'".to_string(),
        ));
    }
    set_setting_string(&state.pools, "privacy_mode", &mode)?;
    Ok(())
}

#[tauri::command]
pub fn get_egress_log(state: State<'_, AppState>) -> Result<Vec<EgressEntryDto>, AppError> {
    // get_egress_log() returns the user-visible network egress audit table
    // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
    // Connects to: storage::repo::egress_repo::list_egress_entries()
    Ok(list_egress_entries(&state.pools, 250)?)
}

#[tauri::command]
pub fn clear_egress_log(state: State<'_, AppState>) -> Result<(), AppError> {
    // clear_egress_log() clears recorded egress entries at the user's request
    // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
    // Connects to: storage::repo::egress_repo::clear_egress_entries()
    Ok(clear_egress_entries(&state.pools)?)
}

#[tauri::command]
pub fn export_egress_log(
    state: State<'_, AppState>,
    dest_path: Option<String>,
) -> Result<String, AppError> {
    // export_egress_log() writes the full egress_log JSON to disk so users can independently audit outbound calls
    // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
    // Connects to: storage::repo::egress_repo::list_egress_entries()
    let entries = list_egress_entries(&state.pools, 5_000)?;
    let target = dest_path
        .map(PathBuf::from)
        .unwrap_or_else(|| state.pools.data_dir.join("egress_log_export.json"));
    let json = serde_json::to_string_pretty(&entries).unwrap_or_else(|_| "[]".to_string());
    fs::write(&target, json).map_err(storage::StorageError::from)?;
    Ok(target.display().to_string())
}
