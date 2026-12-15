// ============================================================================
// FILE SUMMARY: Local Model Manager IPC commands (`get_model_status`,
// `list_model_catalog`, `select_local_model`) inspecting hardware RAM, active
// 127.0.0.1 Ollama / `llama-server` health, and embedder residency.
// CONNECTIONS:
//   - Invoked by: frontend/src/features/models/ModelManager.tsx and
//     frontend/src/features/onboarding/OnboardingWizard.tsx.
//   - Calls: src-tauri/src/sidecar.rs, crates/lane-local/src/{loopback_llm,embedder}.rs,
//     and crates/storage/src/repo/settings_repo.rs.
// ============================================================================

use crate::error::AppError;
use crate::sidecar::{
    default_recommended_model_id, detect_system_ram_gb, list_recommended_catalog, ModelCatalogEntry,
};
use crate::state::AppState;
use lane_local::embedder::DEFAULT_EMBEDDER_MODEL_ID;
use serde::Serialize;
use storage::repo::settings_repo::{get_setting_string, set_setting_string};
use tauri::State;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatusDto {
    pub active_local_model: String,
    pub runtime_online: bool,
    pub system_ram_gb: u64,
    pub embedder_model: String,
    pub embedder_resident: bool,
}

#[tauri::command]
pub async fn get_model_status(state: State<'_, AppState>) -> Result<ModelStatusDto, AppError> {
    // get_model_status() checks 127.0.0.1 LLM reachability, selected model, RAM, and embedder residency
    // Called from: frontend/src/features/models/ModelManager.tsx and TitleBar.tsx
    // Connects to: LoopbackLlmClient::probe_health() and LocalEmbedder::is_resident()
    let active_local_model = get_setting_string(&state.pools, "local_model")
        .ok()
        .flatten()
        .unwrap_or_else(default_recommended_model_id);
    let runtime_online = state.loopback_llm.probe_health().await;

    Ok(ModelStatusDto {
        active_local_model,
        runtime_online,
        system_ram_gb: detect_system_ram_gb(),
        embedder_model: DEFAULT_EMBEDDER_MODEL_ID.to_string(),
        embedder_resident: state.embedder.is_resident(),
    })
}

#[tauri::command]
pub fn list_model_catalog() -> Vec<ModelCatalogEntry> {
    // list_model_catalog() returns hardware-scored local models and license disclosures
    // Called from: frontend/src/features/models/ModelManager.tsx
    // Connects to: sidecar::list_recommended_catalog()
    list_recommended_catalog()
}

#[tauri::command]
pub async fn select_local_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<ModelStatusDto, AppError> {
    // select_local_model() verifies model_id is not remote-routed and persists it in app_settings
    // Called from: frontend/src/features/models/ModelManager.tsx
    // Connects to: LoopbackLlmClient::verify_model_is_strictly_local() and set_setting_string()
    if model_id.trim().is_empty() {
        return Err(AppError::Validation("Model ID cannot be empty".to_string()));
    }
    state
        .loopback_llm
        .verify_model_is_strictly_local(model_id.trim())
        .await?;
    set_setting_string(&state.pools, "local_model", model_id.trim())?;
    get_model_status(state).await
}
