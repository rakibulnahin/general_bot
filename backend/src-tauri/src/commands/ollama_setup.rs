// ============================================================================
// FILE SUMMARY: Dedicated Tauri IPC command module (`commands/ollama_setup.rs`)
// exposing all 9 modular Ollama Setup, Model Download/Switch/Delete, and Global
// Local & Cloud/API Start/Stop endpoints to the React frontend (Thoughts 1-6).
// CONNECTIONS:
//   - Registered in: backend/src-tauri/src/lib.rs (`tauri::generate_handler!`).
//   - Invoked by: frontend/src/shared/lib/tauriClient.ts -> useRuntimeStore.ts.
//   - Calls: src-tauri/src/ollama_runtime/mod.rs (`OllamaRuntimeManager`) and
//     crates/lane-local/src/indexer.rs (`crawl_all_watched_folders`).
// ============================================================================

use crate::error::AppError;
use crate::ollama_runtime::{OllamaSetupProgressEvent, RuntimeControlSnapshotDto};
use crate::state::AppState;
use lane_local::indexer::crawl_all_watched_folders;
use tauri::ipc::Channel;
use tauri::State;

#[tauri::command]
pub async fn get_runtime_control_snapshot(
    state: State<'_, AppState>,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // get_runtime_control_snapshot() returns live Ollama detection, downloaded models, catalog, and global Start/Stop flags
    // Called from: frontend/src/shared/lib/tauriClient.ts (getRuntimeControlSnapshot)
    // Connects to: OllamaRuntimeManager::snapshot() in src-tauri/src/ollama_runtime/mod.rs
    state.ollama_runtime.snapshot().await
}

#[tauri::command]
pub async fn connect_existing_ollama(
    state: State<'_, AppState>,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // connect_existing_ollama() attaches GeneralBot to an existing Ollama binary or running 127.0.0.1 daemon
    // Called from: frontend/src/shared/lib/tauriClient.ts (connectExistingOllama)
    // Connects to: OllamaRuntimeManager::connect_existing() in src-tauri/src/ollama_runtime/mod.rs
    state.ollama_runtime.connect_existing().await
}

#[tauri::command]
pub async fn install_ollama_one_click(
    state: State<'_, AppState>,
    on_progress: Channel<OllamaSetupProgressEvent>,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // install_ollama_one_click() downloads, extracts, and launches an app-managed Ollama runtime with streaming progress
    // Called from: frontend/src/shared/lib/tauriClient.ts (installOllamaOneClick)
    // Connects to: OllamaRuntimeManager::install_one_click() in src-tauri/src/ollama_runtime/mod.rs
    state
        .ollama_runtime
        .install_one_click(|ev| {
            let _ = on_progress.send(ev);
        })
        .await
}

#[tauri::command]
pub async fn pull_local_model(
    state: State<'_, AppState>,
    model_id: String,
    on_progress: Channel<OllamaSetupProgressEvent>,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // pull_local_model() downloads a local Ollama model with streaming layer/byte progress
    // Called from: frontend/src/shared/lib/tauriClient.ts (pullLocalModel)
    // Connects to: OllamaRuntimeManager::pull_model() in src-tauri/src/ollama_runtime/mod.rs
    state
        .ollama_runtime
        .pull_model(&model_id, |ev| {
            let _ = on_progress.send(ev);
        })
        .await
}

#[tauri::command]
pub fn cancel_ollama_operation(state: State<'_, AppState>) {
    // cancel_ollama_operation() cancels an in-flight Ollama download or model pull cleanly
    // Called from: frontend/src/shared/lib/tauriClient.ts (cancelOllamaOperation)
    // Connects to: OllamaRuntimeManager::cancel_operation() in src-tauri/src/ollama_runtime/mod.rs
    state.ollama_runtime.cancel_operation();
}

#[tauri::command]
pub async fn start_and_activate_local_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // start_and_activate_local_model() warm-loads model_id, completes mandatory local setup, and activates folder watching
    // Called from: frontend/src/shared/lib/tauriClient.ts (startAndActivateLocalModel)
    // Connects to: OllamaRuntimeManager::start_and_activate_model() and AppState::sync_folder_watcher()
    let was_setup_done = state.ollama_runtime.is_local_setup_completed();
    let snap = state
        .ollama_runtime
        .start_and_activate_model(&model_id)
        .await?;

    state.touch_local_llm_clock();
    if !was_setup_done {
        state
            .indexer_state
            .paused
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }
    state.sync_folder_watcher();
    if !was_setup_done {
        let pools = state.pools.clone();
        let rules = state.rules.clone();
        let embedder = state.embedder.clone();
        let idx_state = state.indexer_state.clone();
        let cancel = state.app_cancel.child_token();
        tokio::spawn(async move {
            crawl_all_watched_folders(pools, rules, embedder, idx_state, cancel).await;
        });
    }

    Ok(snap)
}

#[tauri::command]
pub async fn set_global_local_ai_active(
    state: State<'_, AppState>,
    active: bool,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // set_global_local_ai_active() toggles the global persistent Start/Stop switch for Local AI across all chats
    // Called from: frontend/src/shared/lib/tauriClient.ts (setGlobalLocalAiActive)
    // Connects to: OllamaRuntimeManager::set_local_ai_active() in src-tauri/src/ollama_runtime/mod.rs
    let snap = state.ollama_runtime.set_local_ai_active(active).await?;
    if active {
        state.touch_local_llm_clock();
    }
    Ok(snap)
}

#[tauri::command]
pub async fn set_global_cloud_ai_active(
    state: State<'_, AppState>,
    active: bool,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // set_global_cloud_ai_active() toggles the global persistent Start/Stop switch for Cloud/API LLMs across all chats
    // Called from: frontend/src/shared/lib/tauriClient.ts (setGlobalCloudAiActive)
    // Connects to: OllamaRuntimeManager::set_cloud_ai_active() in src-tauri/src/ollama_runtime/mod.rs
    state.ollama_runtime.set_cloud_ai_active(active).await
}

#[tauri::command]
pub async fn delete_installed_local_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<RuntimeControlSnapshotDto, AppError> {
    // delete_installed_local_model() unloads model_id from RAM/VRAM and deletes its weights from disk
    // Called from: frontend/src/shared/lib/tauriClient.ts (deleteInstalledLocalModel)
    // Connects to: OllamaRuntimeManager::delete_model() in src-tauri/src/ollama_runtime/mod.rs
    state.ollama_runtime.delete_model(&model_id).await
}
