// ============================================================================
// FILE SUMMARY: Local & Multi-Provider Cloud AI Model Manager IPC commands:
//   - Local runtime: `get_model_status`, `list_model_catalog`, `select_local_model`
//   - Dynamic Cloud LLMs (Web-lane only): `list_llm_providers`,
//     `save_llm_provider`, `remove_llm_provider`, `set_active_summarizer`,
//     and `test_llm_provider` (live responsiveness & error diagnostics with
//     middle-masked API key display).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/models/{ModelManager,CloudModelsPanel}.tsx
//     and frontend/src/features/window-shell/useAppStore.ts.
//   - Calls: src-tauri/src/{ollama_runtime/catalog,key_store}.rs,
//     crates/lane-local/src/{loopback_llm,embedder}.rs,
//     crates/lane-web/src/cloud_llm.rs, and
//     crates/storage/src/repo/{llm_repo,settings_repo}.rs.
// ============================================================================

use crate::error::AppError;
use crate::key_store::{
    delete_secret_from_keychain, load_secret, mask_secret_middle, save_secret_to_keychain,
};
use crate::ollama_runtime::catalog::{
    default_recommended_model_id, detect_system_ram_gb, list_recommended_catalog, ModelCatalogEntry,
};
use crate::state::AppState;
use chrono::Utc;
use egress::CloudWireKind;
use lane_local::embedder::DEFAULT_EMBEDDER_MODEL_ID;
use lane_local::loopback_llm::LaneLMessage;
use lane_web::cloud_llm::test_cloud_provider_connection;
use serde::{Deserialize, Serialize};
use std::time::Instant;
use storage::repo::llm_repo::{
    delete_llm_provider, get_llm_provider, list_llm_providers as db_list_providers,
    record_llm_test_result, upsert_llm_provider, LlmProviderRow,
};
use storage::repo::settings_repo::{get_setting_string, set_setting_string};
use storage::{LocalText, StoragePools};
use tauri::State;
use uuid::Uuid;

pub const ACTIVE_WEB_LLM_SETTING: &str = "active_web_llm";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatusDto {
    pub active_local_model: String,
    pub runtime_online: bool,
    pub system_ram_gb: u64,
    pub embedder_model: String,
    pub embedder_resident: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub model_id: String,
    pub enabled: bool,
    pub key_masked: Option<String>,
    pub key_source: String, // "keychain" | "dev_env" | "missing"
    pub is_active: bool,
    pub last_test_ok: Option<bool>,
    pub last_test_at: Option<i64>,
    pub last_test_message: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderInput {
    pub id: Option<String>,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub model_id: String,
    pub api_key: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestDto {
    pub ok: bool,
    pub latency_ms: u64,
    pub message: String,
}

pub fn ensure_default_llm_providers_seeded(pools: &StoragePools) {
    // ensure_default_llm_providers_seeded() auto-seeds a Gemini provider row when GEMINI_KEY exists on first run/upgrade
    // Called from: setup_app_state_and_background_tasks() in lib.rs and build_provider_dtos() in commands/models.rs
    // Connects to: storage::repo::llm_repo::{list_llm_providers,upsert_llm_provider} and key_store::load_secret()
    let Ok(existing) = db_list_providers(pools) else {
        return;
    };
    if !existing.is_empty() {
        return;
    }

    if load_secret("GEMINI_KEY").is_some() {
        let legacy_model = get_setting_string(pools, "gemini_model_id")
            .ok()
            .flatten()
            .filter(|m| !m.trim().is_empty() && m != "gemini-2.5-flash")
            .unwrap_or_else(|| "gemini-3.5-flash-lite".to_string());
        let seeded_id = "gemini-default".to_string();
        let row = LlmProviderRow {
            id: seeded_id.clone(),
            name: "Google Gemini".to_string(),
            kind: "gemini".to_string(),
            base_url: String::new(),
            model_id: legacy_model,
            key_ref: "GEMINI_KEY".to_string(),
            enabled: true,
            sort_order: 0,
            last_test_ok: None,
            last_test_at: None,
            last_test_message: String::new(),
            created_at: Utc::now().timestamp(),
        };
        let _ = upsert_llm_provider(pools, &row);

        let cur_active = get_setting_string(pools, ACTIVE_WEB_LLM_SETTING).ok().flatten();
        if cur_active.is_none() {
            let _ = set_setting_string(pools, ACTIVE_WEB_LLM_SETTING, &seeded_id);
        }
    }
}

pub fn active_web_summarizer_label(pools: &StoragePools) -> String {
    // active_web_summarizer_label() formats a concise label for the active Web-lane responder ('Local model' or 'Provider · model')
    // Called from: get_privacy_status() in src-tauri/src/commands/privacy.rs
    // Connects to: app_settings key `active_web_llm` and app.db table `llm_providers`
    ensure_default_llm_providers_seeded(pools);
    let choice = get_setting_string(pools, ACTIVE_WEB_LLM_SETTING)
        .ok()
        .flatten()
        .unwrap_or_else(|| "local".to_string());
    if choice == "local" {
        return "Local model".to_string();
    }
    if let Ok(Some(p)) = get_llm_provider(pools, &choice) {
        if p.enabled {
            return format!("{} · {}", p.name, p.model_id);
        }
    }
    "Local model".to_string()
}

fn build_provider_dtos(pools: &StoragePools) -> Result<Vec<LlmProviderDto>, AppError> {
    // build_provider_dtos() maps stored provider rows to middle-masked UI DTOs (never exposing raw API keys)
    // Called from: list_llm_providers, save_llm_provider, remove_llm_provider, set_active_summarizer
    // Connects to: storage::repo::llm_repo::list_llm_providers() and key_store::load_secret()
    ensure_default_llm_providers_seeded(pools);
    let rows = db_list_providers(pools)?;
    let active_choice = get_setting_string(pools, ACTIVE_WEB_LLM_SETTING)
        .ok()
        .flatten()
        .unwrap_or_else(|| "local".to_string());

    let dtos = rows
        .into_iter()
        .map(|r| {
            let (key_masked, key_source) = match load_secret(&r.key_ref) {
                Some((sec, src)) => (Some(mask_secret_middle(sec.as_str())), src.to_string()),
                None => (None, "missing".to_string()),
            };
            let is_active = r.enabled && r.id == active_choice;
            LlmProviderDto {
                id: r.id,
                name: r.name,
                kind: r.kind,
                base_url: r.base_url,
                model_id: r.model_id,
                enabled: r.enabled,
                key_masked,
                key_source,
                is_active,
                last_test_ok: r.last_test_ok,
                last_test_at: r.last_test_at,
                last_test_message: r.last_test_message,
            }
        })
        .collect();
    Ok(dtos)
}

#[tauri::command]
pub async fn get_model_status(state: State<'_, AppState>) -> Result<ModelStatusDto, AppError> {
    // get_model_status() checks 127.0.0.1 LLM reachability, selected model, RAM, and embedder residency
    // Called from: frontend/src/features/models/ModelManager.tsx and useAppStore.ts
    // Connects to: LoopbackLlmClient::probe_health() and LocalEmbedder::is_resident()
    let active_local_model = get_setting_string(&state.pools, "local_model")
        .ok()
        .flatten()
        .unwrap_or_else(default_recommended_model_id);
    let runtime_online = state.ollama_runtime.is_global_local_ai_active()
        && state.loopback_llm.probe_health().await;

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
    // Connects to: ollama_runtime::catalog::list_recommended_catalog()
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

#[tauri::command]
pub fn list_llm_providers(state: State<'_, AppState>) -> Result<Vec<LlmProviderDto>, AppError> {
    // list_llm_providers() lists all configured Cloud LLM providers with middle-masked API keys and test statuses
    // Called from: frontend/src/features/models/CloudModelsPanel.tsx and useAppStore.ts
    // Connects to: build_provider_dtos() in backend/src-tauri/src/commands/models.rs
    build_provider_dtos(&state.pools)
}

#[tauri::command]
pub fn save_llm_provider(
    state: State<'_, AppState>,
    input: LlmProviderInput,
) -> Result<Vec<LlmProviderDto>, AppError> {
    // save_llm_provider() adds or edits a Cloud LLM provider and stores any provided API key securely in OS Keychain
    // Called from: frontend/src/features/models/CloudModelsPanel.tsx
    // Connects to: storage::repo::llm_repo::upsert_llm_provider() and key_store::save_secret_to_keychain()
    let clean_name = input.name.trim();
    let clean_model = input.model_id.trim();
    let clean_kind = input.kind.trim().to_lowercase();
    if clean_name.is_empty() || clean_model.is_empty() {
        return Err(AppError::Validation(
            "Provider name and model ID are required".to_string(),
        ));
    }
    if !matches!(clean_kind.as_str(), "gemini" | "openai_compatible" | "anthropic") {
        return Err(AppError::Validation(
            "Provider kind must be 'gemini', 'openai_compatible', or 'anthropic'".to_string(),
        ));
    }

    let id = input
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let existing = get_llm_provider(&state.pools, &id)?;
    let default_env_ref = match clean_kind.as_str() {
        "gemini" if load_secret("GEMINI_KEY").is_some() => "GEMINI_KEY".to_string(),
        "openai_compatible" if load_secret("OPENAI_API_KEY").is_some() => {
            "OPENAI_API_KEY".to_string()
        }
        "anthropic" if load_secret("ANTHROPIC_API_KEY").is_some() => {
            "ANTHROPIC_API_KEY".to_string()
        }
        _ => format!("LLM_KEY_{id}"),
    };

    let mut key_ref = existing
        .as_ref()
        .map(|e| e.key_ref.clone())
        .unwrap_or(default_env_ref);

    if let Some(new_secret) = input
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let dedicated_ref = format!("LLM_KEY_{id}");
        save_secret_to_keychain(&dedicated_ref, new_secret).map_err(AppError::Internal)?;
        key_ref = dedicated_ref;
    }

    let row = LlmProviderRow {
        id: id.clone(),
        name: clean_name.to_string(),
        kind: clean_kind,
        base_url: input.base_url.trim().to_string(),
        model_id: clean_model.to_string(),
        key_ref,
        enabled: input.enabled,
        sort_order: existing.as_ref().map(|e| e.sort_order).unwrap_or(0),
        last_test_ok: existing.as_ref().and_then(|e| e.last_test_ok),
        last_test_at: existing.as_ref().and_then(|e| e.last_test_at),
        last_test_message: existing
            .as_ref()
            .map(|e| e.last_test_message.clone())
            .unwrap_or_default(),
        created_at: existing
            .as_ref()
            .map(|e| e.created_at)
            .unwrap_or_else(|| Utc::now().timestamp()),
    };
    upsert_llm_provider(&state.pools, &row)?;

    // Automatically activate if this is the user's first enabled cloud provider and none was active
    let cur_active = get_setting_string(&state.pools, ACTIVE_WEB_LLM_SETTING)
        .ok()
        .flatten();
    if input.enabled && cur_active.is_none() {
        let _ = set_setting_string(&state.pools, ACTIVE_WEB_LLM_SETTING, &id);
    }

    build_provider_dtos(&state.pools)
}

#[tauri::command]
pub fn remove_llm_provider(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<LlmProviderDto>, AppError> {
    // remove_llm_provider() deletes a Cloud LLM provider, wipes its OS Keychain entry, and resets active selection if needed
    // Called from: frontend/src/features/models/CloudModelsPanel.tsx
    // Connects to: storage::repo::llm_repo::delete_llm_provider() and key_store::delete_secret_from_keychain()
    if let Some(removed) = delete_llm_provider(&state.pools, id.trim())? {
        if removed.key_ref.starts_with("LLM_KEY_") {
            delete_secret_from_keychain(&removed.key_ref);
        }
    }
    let cur_active = get_setting_string(&state.pools, ACTIVE_WEB_LLM_SETTING)
        .ok()
        .flatten();
    if cur_active.as_deref() == Some(id.trim()) {
        set_setting_string(&state.pools, ACTIVE_WEB_LLM_SETTING, "local")?;
    }
    build_provider_dtos(&state.pools)
}

#[tauri::command]
pub fn set_active_summarizer(
    state: State<'_, AppState>,
    choice: String,
) -> Result<Vec<LlmProviderDto>, AppError> {
    // set_active_summarizer() selects 'local' or an enabled Cloud LLM provider ID for Web-lane answers
    // Called from: frontend/src/features/models/CloudModelsPanel.tsx
    // Connects to: app_settings key `active_web_llm`
    let clean = choice.trim();
    if clean != "local" {
        let Some(p) = get_llm_provider(&state.pools, clean)? else {
            return Err(AppError::Validation("Unknown LLM provider ID".to_string()));
        };
        if !p.enabled {
            return Err(AppError::Validation(
                "Enable this LLM provider before setting it active".to_string(),
            ));
        }
    }
    set_setting_string(&state.pools, ACTIVE_WEB_LLM_SETTING, clean)?;
    build_provider_dtos(&state.pools)
}

#[tauri::command]
pub async fn test_llm_provider(
    state: State<'_, AppState>,
    id: String,
) -> Result<ConnectionTestDto, AppError> {
    // test_llm_provider() probes either the local 127.0.0.1 runtime ('local') or a Cloud LLM provider and records latency/errors
    // Called from: frontend/src/features/models/CloudModelsPanel.tsx
    // Connects to: LoopbackLlmClient (for 'local') or test_cloud_provider_connection() + record_llm_test_result()
    let t0 = Instant::now();
    let target = id.trim();

    if target == "local" {
        let model = get_setting_string(&state.pools, "local_model")
            .ok()
            .flatten()
            .unwrap_or_else(default_recommended_model_id);
        if !state.loopback_llm.probe_health().await {
            return Ok(ConnectionTestDto {
                ok: false,
                latency_ms: t0.elapsed().as_millis() as u64,
                message: "Local Ollama / llama-server is offline on 127.0.0.1:11434.".to_string(),
            });
        }
        let msgs = vec![LaneLMessage {
            role: "user".to_string(),
            content: LocalText::from_local_source("Reply with OK."),
        }];
        return match state.loopback_llm.chat_completion(&model, &msgs, &[], |_| {}).await {
            Ok(reply) => Ok(ConnectionTestDto {
                ok: true,
                latency_ms: t0.elapsed().as_millis() as u64,
                message: format!(
                    "Local model '{model}' responded: {}",
                    reply.text.trim().chars().take(36).collect::<String>()
                ),
            }),
            Err(err) => Ok(ConnectionTestDto {
                ok: false,
                latency_ms: t0.elapsed().as_millis() as u64,
                message: format!("Local runtime online, but '{model}' failed: {err}"),
            }),
        };
    }

    let Some(provider) = get_llm_provider(&state.pools, target)? else {
        return Err(AppError::Validation("LLM provider not found".to_string()));
    };
    let Some((api_key, src)) = load_secret(&provider.key_ref) else {
        let msg = "No API key found in OS Keychain or .env — click Edit to add an API key.".to_string();
        let _ = record_llm_test_result(&state.pools, &provider.id, false, &msg);
        return Ok(ConnectionTestDto {
            ok: false,
            latency_ms: 0,
            message: msg,
        });
    };

    let wire = CloudWireKind::from_kind_str(&provider.kind);
    match test_cloud_provider_connection(
        &state.egress,
        wire,
        &provider.base_url,
        &provider.model_id,
        api_key,
    )
    .await
    {
        Ok(ok_msg) => {
            let latency_ms = t0.elapsed().as_millis() as u64;
            let full = format!("{ok_msg} (key: {src}, {latency_ms}ms)");
            let _ = record_llm_test_result(&state.pools, &provider.id, true, &full);
            Ok(ConnectionTestDto {
                ok: true,
                latency_ms,
                message: full,
            })
        }
        Err(err) => {
            let latency_ms = t0.elapsed().as_millis() as u64;
            let err_msg = err.to_string();
            let _ = record_llm_test_result(&state.pools, &provider.id, false, &err_msg);
            Ok(ConnectionTestDto {
                ok: false,
                latency_ms,
                message: err_msg,
            })
        }
    }
}
