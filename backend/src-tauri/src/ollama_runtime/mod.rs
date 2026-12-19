// ============================================================================
// FILE SUMMARY: Modular Ollama & Local Model Runtime Facade (`ollama_runtime`)
// encapsulating detection, 1-click user-space installation, model pull/switch/
// delete, global persistent Start/Stop switches for both Local & Cloud/API
// models, and clean shutdown when GeneralBot closes (Thoughts 1-7).
// CONNECTIONS:
//   - Owned by: AppState (`pub ollama_runtime: Arc<OllamaRuntimeManager>`) in state.rs.
//   - Called by: src-tauri/src/commands/{ollama_setup,indexer,privacy}.rs,
//     src-tauri/src/orchestrator/{engine,lane_router}.rs, and src-tauri/src/lib.rs.
//   - Submodules: catalog, detector, installer, process.
// ============================================================================

pub mod catalog;
pub mod detector;
pub mod installer;
pub mod process;

use crate::commands::models::{
    active_web_summarizer_label, ensure_default_llm_providers_seeded, ACTIVE_WEB_LLM_SETTING,
};
use crate::error::AppError;
use catalog::{
    default_recommended_model_id, detect_system_ram_gb, list_recommended_catalog, ModelCatalogEntry,
};
use detector::detect_ollama_binary;
use egress::EgressClient;
use installer::install_managed_ollama;
use lane_local::loopback_llm::{
    unload_model_blocking, InstalledLocalModel, LoopbackError, LoopbackLlmClient,
};
use process::ManagedOllamaProcess;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use storage::repo::llm_repo::get_llm_provider;
use storage::repo::settings_repo::{get_setting_string, set_setting_string};
use storage::StoragePools;

pub const SETTING_LOCAL_SETUP_COMPLETED: &str = "local_ollama_setup_completed";
pub const SETTING_INSTALL_SOURCE: &str = "local_ollama_install_source";
pub const SETTING_OLLAMA_BIN_PATH: &str = "local_ollama_bin_path";
pub const SETTING_GLOBAL_LOCAL_AI_ACTIVE: &str = "global_local_ai_active";
pub const SETTING_GLOBAL_CLOUD_AI_ACTIVE: &str = "global_cloud_ai_active";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaSetupProgressEvent {
    pub stage: String, // "downloading_ollama" | "extracting_ollama" | "starting_daemon" | "pulling_model" | "ready" | "error"
    pub message: String,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub percent: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeControlSnapshotDto {
    pub setup_completed: bool,
    pub detection_state: String, // "not_installed" | "installed_stopped" | "running"
    pub install_source: String,  // "none" | "app_managed" | "system_existing"
    pub binary_path: Option<String>,
    pub global_local_ai_active: bool,
    pub global_cloud_ai_active: bool,
    pub active_local_model: String,
    pub active_model_loaded: bool,
    pub active_cloud_provider_id: Option<String>,
    pub active_cloud_label: String,
    pub installed_models: Vec<InstalledLocalModel>,
    pub catalog: Vec<ModelCatalogEntry>,
    pub system_ram_gb: u64,
}

pub struct OllamaRuntimeManager {
    app_data_dir: PathBuf,
    pools: StoragePools,
    egress: Arc<EgressClient>,
    loopback: Arc<LoopbackLlmClient>,
    process: ManagedOllamaProcess,
    op_cancelled: Arc<AtomicBool>,
}

impl OllamaRuntimeManager {
    pub fn new(
        app_data_dir: &Path,
        pools: StoragePools,
        egress: Arc<EgressClient>,
        loopback: Arc<LoopbackLlmClient>,
    ) -> Self {
        // OllamaRuntimeManager::new() constructs the isolated local runtime manager bound to app.db and 127.0.0.1
        // Called from: AppState::initialize() in backend/src-tauri/src/state.rs
        // Connects to: ManagedOllamaProcess::new() and StoragePools/EgressClient/LoopbackLlmClient
        Self {
            app_data_dir: app_data_dir.to_path_buf(),
            pools,
            egress,
            loopback,
            process: ManagedOllamaProcess::new(),
            op_cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_local_setup_completed(&self) -> bool {
        // is_local_setup_completed() checks if the user has connected or set up Ollama (Thought 2 mandatory gate)
        // Called from: commands/indexer.rs, orchestrator/engine.rs, lib.rs, and snapshot()
        // Connects to: app_settings key `local_ollama_setup_completed`
        get_setting_string(&self.pools, SETTING_LOCAL_SETUP_COMPLETED)
            .ok()
            .flatten()
            .map(|v| v == "true")
            .unwrap_or(false)
    }

    pub fn is_global_local_ai_active(&self) -> bool {
        // is_global_local_ai_active() reads the persistent global Start/Stop switch for Local AI (Thought 4)
        // Called from: orchestrator/{engine,lane_router}.rs, lib.rs, and snapshot()
        // Connects to: app_settings key `global_local_ai_active` (defaults to false until started)
        get_setting_string(&self.pools, SETTING_GLOBAL_LOCAL_AI_ACTIVE)
            .ok()
            .flatten()
            .map(|v| v == "true")
            .unwrap_or(false)
    }

    pub fn is_global_cloud_ai_active(&self) -> bool {
        // is_global_cloud_ai_active() reads the persistent global Start/Stop switch for Cloud/API models (Thought 4)
        // Called from: orchestrator/engine.rs, commands/privacy.rs, and snapshot()
        // Connects to: app_settings key `global_cloud_ai_active` (defaults to true)
        get_setting_string(&self.pools, SETTING_GLOBAL_CLOUD_AI_ACTIVE)
            .ok()
            .flatten()
            .map(|v| v != "false")
            .unwrap_or(true)
    }

    fn resolve_detected_binary(&self) -> Option<(PathBuf, detector::InstallOrigin)> {
        // resolve_detected_binary() looks up any saved binary path and probes app-managed + OS paths
        // Called from: snapshot(), connect_existing(), pull_model(), start_and_activate_model(), set_local_ai_active()
        // Connects to: detector::detect_ollama_binary()
        let saved_bin = get_setting_string(&self.pools, SETTING_OLLAMA_BIN_PATH)
            .ok()
            .flatten();
        detect_ollama_binary(&self.app_data_dir, saved_bin.as_deref())
    }

    pub async fn snapshot(&self) -> Result<RuntimeControlSnapshotDto, AppError> {
        // snapshot() builds the live RuntimeControlSnapshotDto for OllamaSetupGate and LocalRuntimeControlCard
        // Called from: all #[tauri::command] handlers in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: detector::detect_ollama_binary(), LoopbackLlmClient, and app_settings/llm_providers
        ensure_default_llm_providers_seeded(&self.pools);

        let detected = self.resolve_detected_binary();
        let daemon_running = self.loopback.probe_health().await;

        let detection_state = if daemon_running {
            "running".to_string()
        } else if detected.is_some() {
            "installed_stopped".to_string()
        } else {
            "not_installed".to_string()
        };

        let saved_source = get_setting_string(&self.pools, SETTING_INSTALL_SOURCE)
            .ok()
            .flatten()
            .unwrap_or_else(|| "none".to_string());

        let install_source = if let Some((_, origin)) = &detected {
            origin.as_str().to_string()
        } else if daemon_running {
            if saved_source != "none" {
                saved_source
            } else {
                "system_existing".to_string()
            }
        } else {
            "none".to_string()
        };

        let binary_path = detected.map(|(p, _)| p.display().to_string());

        let installed_models = if daemon_running {
            self.loopback
                .list_installed_models()
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut active_local_model = get_setting_string(&self.pools, "local_model")
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(default_recommended_model_id);

        if !installed_models.is_empty()
            && !installed_models
                .iter()
                .any(|m| models_match(&m.model_id, &active_local_model))
        {
            active_local_model = installed_models[0].model_id.clone();
        }

        let active_model_loaded = installed_models
            .iter()
            .any(|m| models_match(&m.model_id, &active_local_model) && m.is_loaded);

        let cloud_choice = get_setting_string(&self.pools, ACTIVE_WEB_LLM_SETTING)
            .ok()
            .flatten()
            .unwrap_or_else(|| "local".to_string());

        let active_cloud_provider_id = if cloud_choice == "local" {
            None
        } else {
            get_llm_provider(&self.pools, &cloud_choice)
                .ok()
                .flatten()
                .filter(|p| p.enabled)
                .map(|p| p.id)
        };

        let active_cloud_label = active_web_summarizer_label(&self.pools);

        Ok(RuntimeControlSnapshotDto {
            setup_completed: self.is_local_setup_completed(),
            detection_state,
            install_source,
            binary_path,
            global_local_ai_active: self.is_global_local_ai_active(),
            global_cloud_ai_active: self.is_global_cloud_ai_active(),
            active_local_model,
            active_model_loaded,
            active_cloud_provider_id,
            active_cloud_label,
            installed_models,
            catalog: list_recommended_catalog(),
            system_ram_gb: detect_system_ram_gb(),
        })
    }

    pub async fn connect_existing(&self) -> Result<RuntimeControlSnapshotDto, AppError> {
        // connect_existing() connects GeneralBot to an existing Ollama binary or running 127.0.0.1 daemon (Thought 3)
        // Called from: connect_existing_ollama() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: ManagedOllamaProcess::start_daemon() and app_settings
        let detected = self.resolve_detected_binary();
        let already_running = self.loopback.probe_health().await;

        if let Some((bin_path, origin)) = detected {
            self.process
                .start_daemon(Some(&bin_path), self.loopback.port(), &self.loopback)
                .await?;
            set_setting_string(
                &self.pools,
                SETTING_OLLAMA_BIN_PATH,
                &bin_path.display().to_string(),
            )?;
            set_setting_string(&self.pools, SETTING_INSTALL_SOURCE, origin.as_str())?;
        } else if already_running {
            self.process
                .start_daemon(None, self.loopback.port(), &self.loopback)
                .await?;
            set_setting_string(&self.pools, SETTING_INSTALL_SOURCE, "system_existing")?;
        } else {
            return Err(AppError::Validation(
                "No existing Ollama installation was found on this device. Click 1-Click Setup Ollama to install it automatically."
                    .to_string(),
            ));
        }

        self.snapshot().await
    }

    pub async fn install_one_click(
        &self,
        mut on_progress: impl FnMut(OllamaSetupProgressEvent) + Send,
    ) -> Result<RuntimeControlSnapshotDto, AppError> {
        // install_one_click() downloads, extracts, and launches an app-managed Ollama runtime with live progress (Thought 3)
        // Called from: install_ollama_one_click() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: installer::install_managed_ollama() and ManagedOllamaProcess::start_daemon()
        self.op_cancelled.store(false, Ordering::SeqCst);

        let bin_path = install_managed_ollama(
            &self.egress,
            &self.app_data_dir,
            &self.op_cancelled,
            &mut on_progress,
        )
        .await?;

        on_progress(OllamaSetupProgressEvent {
            stage: "starting_daemon".to_string(),
            message: "Starting local Ollama runtime on 127.0.0.1...".to_string(),
            completed_bytes: 0,
            total_bytes: 0,
            percent: 96.0,
        });

        self.process
            .start_daemon(Some(&bin_path), self.loopback.port(), &self.loopback)
            .await?;

        set_setting_string(
            &self.pools,
            SETTING_OLLAMA_BIN_PATH,
            &bin_path.display().to_string(),
        )?;
        set_setting_string(&self.pools, SETTING_INSTALL_SOURCE, "app_managed")?;

        on_progress(OllamaSetupProgressEvent {
            stage: "ready".to_string(),
            message: "Ollama runtime is ready — choose a local model to download.".to_string(),
            completed_bytes: 0,
            total_bytes: 0,
            percent: 100.0,
        });

        self.snapshot().await
    }

    pub async fn pull_model(
        &self,
        model_id: &str,
        mut on_progress: impl FnMut(OllamaSetupProgressEvent) + Send,
    ) -> Result<RuntimeControlSnapshotDto, AppError> {
        // pull_model() ensures the 127.0.0.1 daemon is running and streams model download progress (Thoughts 3 & 5)
        // Called from: pull_local_model() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: ManagedOllamaProcess::start_daemon() and LoopbackLlmClient::pull_model_streaming()
        let clean = model_id.trim();
        if clean.is_empty() {
            return Err(AppError::Validation("Model ID cannot be empty.".to_string()));
        }
        self.op_cancelled.store(false, Ordering::SeqCst);

        let bin = self.resolve_detected_binary().map(|(p, _)| p);
        self.process
            .start_daemon(bin.as_deref(), self.loopback.port(), &self.loopback)
            .await?;

        on_progress(OllamaSetupProgressEvent {
            stage: "pulling_model".to_string(),
            message: format!("Preparing download for {clean}..."),
            completed_bytes: 0,
            total_bytes: 0,
            percent: 0.5,
        });

        match self
            .loopback
            .pull_model_streaming(clean, &self.op_cancelled, |tick| {
                let msg = if tick.total_bytes > 0 {
                    let mb_done = (tick.completed_bytes as f64) / (1024.0 * 1024.0);
                    let mb_tot = (tick.total_bytes as f64) / (1024.0 * 1024.0);
                    format!("{} ({mb_done:.0} / {mb_tot:.0} MB)", tick.status)
                } else {
                    tick.status
                };
                on_progress(OllamaSetupProgressEvent {
                    stage: "pulling_model".to_string(),
                    message: msg,
                    completed_bytes: tick.completed_bytes,
                    total_bytes: tick.total_bytes,
                    percent: tick.percent,
                });
            })
            .await
        {
            Ok(()) => {
                on_progress(OllamaSetupProgressEvent {
                    stage: "ready".to_string(),
                    message: format!("Model {clean} downloaded and verified."),
                    completed_bytes: 0,
                    total_bytes: 0,
                    percent: 100.0,
                });
                self.snapshot().await
            }
            Err(LoopbackError::Cancelled) => {
                Err(AppError::Blocked("Model download cancelled".to_string()))
            }
            Err(err) => Err(AppError::from(err)),
        }
    }

    pub fn cancel_operation(&self) {
        // cancel_operation() flags any active Ollama archive download or model pull to abort immediately
        // Called from: cancel_ollama_operation() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: AtomicBool `op_cancelled` observed by EgressClient and LoopbackLlmClient
        self.op_cancelled.store(true, Ordering::SeqCst);
    }

    pub async fn start_and_activate_model(
        &self,
        model_id: &str,
    ) -> Result<RuntimeControlSnapshotDto, AppError> {
        // start_and_activate_model() unloads any prior model, warm-loads model_id, and unlocks Local features (Thoughts 2-5)
        // Called from: start_and_activate_local_model() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: ManagedOllamaProcess::start_daemon(), LoopbackLlmClient::warm_load_model(), and app_settings
        let clean = model_id.trim();
        if clean.is_empty() {
            return Err(AppError::Validation("Model ID cannot be empty.".to_string()));
        }

        let bin = self.resolve_detected_binary().map(|(p, _)| p);
        self.process
            .start_daemon(bin.as_deref(), self.loopback.port(), &self.loopback)
            .await?;

        let installed = self.loopback.list_installed_models().await?;
        let canonical_id = installed
            .iter()
            .find(|m| models_match(&m.model_id, clean))
            .map(|m| m.model_id.clone())
            .ok_or_else(|| {
                AppError::Validation(format!(
                    "Model '{clean}' is not downloaded yet — download it first before starting."
                ))
            })?;

        let prev_model = get_setting_string(&self.pools, "local_model")
            .ok()
            .flatten()
            .unwrap_or_default();
        if !prev_model.is_empty() && !models_match(&prev_model, &canonical_id) {
            let _ = self.loopback.unload_idle_model(&prev_model).await;
        }

        self.loopback.warm_load_model(&canonical_id).await?;

        set_setting_string(&self.pools, "local_model", &canonical_id)?;
        set_setting_string(&self.pools, SETTING_GLOBAL_LOCAL_AI_ACTIVE, "true")?;
        set_setting_string(&self.pools, SETTING_LOCAL_SETUP_COMPLETED, "true")?;
        if let Some((bin_path, origin)) = self.resolve_detected_binary() {
            let _ = set_setting_string(
                &self.pools,
                SETTING_OLLAMA_BIN_PATH,
                &bin_path.display().to_string(),
            );
            let _ = set_setting_string(&self.pools, SETTING_INSTALL_SOURCE, origin.as_str());
        } else {
            let _ = set_setting_string(&self.pools, SETTING_INSTALL_SOURCE, "system_existing");
        }

        self.snapshot().await
    }

    pub async fn set_local_ai_active(
        &self,
        active: bool,
    ) -> Result<RuntimeControlSnapshotDto, AppError> {
        // set_local_ai_active() persists the global Local Start/Stop decision and starts or stops Ollama (Thought 4)
        // Called from: set_global_local_ai_active() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: LoopbackLlmClient::{warm_load_model,unload_all_loaded_models} and ManagedOllamaProcess
        if active {
            let bin = self.resolve_detected_binary().map(|(p, _)| p);
            self.process
                .start_daemon(bin.as_deref(), self.loopback.port(), &self.loopback)
                .await?;

            let installed = self
                .loopback
                .list_installed_models()
                .await
                .unwrap_or_default();
            if installed.is_empty() {
                return Err(AppError::Validation(
                    "Download at least one local model before starting Local AI.".to_string(),
                ));
            }

            let saved = get_setting_string(&self.pools, "local_model")
                .ok()
                .flatten()
                .unwrap_or_else(default_recommended_model_id);
            let target = installed
                .iter()
                .find(|m| models_match(&m.model_id, &saved))
                .map(|m| m.model_id.clone())
                .unwrap_or_else(|| installed[0].model_id.clone());

            self.loopback.warm_load_model(&target).await?;
            set_setting_string(&self.pools, "local_model", &target)?;
            set_setting_string(&self.pools, SETTING_GLOBAL_LOCAL_AI_ACTIVE, "true")?;
            set_setting_string(&self.pools, SETTING_LOCAL_SETUP_COMPLETED, "true")?;
        } else {
            let saved = get_setting_string(&self.pools, "local_model")
                .ok()
                .flatten();
            set_setting_string(&self.pools, SETTING_GLOBAL_LOCAL_AI_ACTIVE, "false")?;
            if self.loopback.probe_health().await {
                self.loopback
                    .unload_all_loaded_models(saved.as_deref())
                    .await;
            }
            self.process.stop_daemon_blocking();
        }

        self.snapshot().await
    }

    pub async fn set_cloud_ai_active(
        &self,
        active: bool,
    ) -> Result<RuntimeControlSnapshotDto, AppError> {
        // set_cloud_ai_active() persists the global Cloud/API Start/Stop decision across all chats (Thought 4)
        // Called from: set_global_cloud_ai_active() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: app_settings key `global_cloud_ai_active` enforced in orchestrator/engine.rs
        set_setting_string(
            &self.pools,
            SETTING_GLOBAL_CLOUD_AI_ACTIVE,
            if active { "true" } else { "false" },
        )?;
        self.snapshot().await
    }

    pub async fn delete_model(
        &self,
        model_id: &str,
    ) -> Result<RuntimeControlSnapshotDto, AppError> {
        // delete_model() unloads and deletes a downloaded local model from disk and updates active selection (Thought 6)
        // Called from: delete_installed_local_model() in backend/src-tauri/src/commands/ollama_setup.rs
        // Connects to: LoopbackLlmClient::delete_model() and app_settings
        let clean = model_id.trim();
        if clean.is_empty() {
            return Err(AppError::Validation("Model ID cannot be empty.".to_string()));
        }

        let bin = self.resolve_detected_binary().map(|(p, _)| p);
        self.process
            .start_daemon(bin.as_deref(), self.loopback.port(), &self.loopback)
            .await?;

        self.loopback.delete_model(clean).await?;

        let remaining = self
            .loopback
            .list_installed_models()
            .await
            .unwrap_or_default();
        let cur_active = get_setting_string(&self.pools, "local_model")
            .ok()
            .flatten()
            .unwrap_or_default();

        if remaining.is_empty() {
            set_setting_string(&self.pools, SETTING_GLOBAL_LOCAL_AI_ACTIVE, "false")?;
        } else if models_match(&cur_active, clean) {
            let next_model = &remaining[0].model_id;
            set_setting_string(&self.pools, "local_model", next_model)?;
            if self.is_global_local_ai_active() {
                let _ = self.loopback.warm_load_model(next_model).await;
            }
        }

        self.snapshot().await
    }

    pub async fn auto_restore_on_boot(&self) {
        // auto_restore_on_boot() honors the persisted global Local Start/Stop state when GeneralBot starts next (Thought 4)
        // Called from: setup_app_state_and_background_tasks() in backend/src-tauri/src/lib.rs
        // Connects to: ManagedOllamaProcess::start_daemon() and LoopbackLlmClient::warm_load_model()
        if !self.is_local_setup_completed() || !self.is_global_local_ai_active() {
            return;
        }
        let bin = self.resolve_detected_binary().map(|(p, _)| p);
        if self
            .process
            .start_daemon(bin.as_deref(), self.loopback.port(), &self.loopback)
            .await
            .is_ok()
        {
            if let Ok(Some(model)) = get_setting_string(&self.pools, "local_model") {
                if !model.trim().is_empty() {
                    let _ = self.loopback.warm_load_model(model.trim()).await;
                }
            }
        }
    }

    pub fn shutdown_on_app_exit(&self) {
        // shutdown_on_app_exit() unloads the active local model and stops Ollama on app close without altering saved prefs (Thought 7)
        // Called from: execute_clean_quit() in backend/src-tauri/src/lib.rs
        // Connects to: unload_model_blocking() and ManagedOllamaProcess::stop_daemon_blocking()
        if let Ok(Some(active_model)) = get_setting_string(&self.pools, "local_model") {
            if !active_model.trim().is_empty() {
                unload_model_blocking(self.loopback.port(), active_model.trim());
            }
        }
        self.process.stop_daemon_blocking();
    }
}

fn models_match(a: &str, b: &str) -> bool {
    // models_match() compares Ollama model tags treating implicit ':latest' equivalently
    // Called from: snapshot(), start_and_activate_model(), set_local_ai_active(), and delete_model()
    // Connects to: Ollama /api/tags canonical tag comparisons
    let na = a.trim().trim_end_matches(":latest");
    let nb = b.trim().trim_end_matches(":latest");
    na.eq_ignore_ascii_case(nb)
}
