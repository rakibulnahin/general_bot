// ============================================================================
// FILE SUMMARY: Shared thread-safe `AppState` (§6.1) holding `StoragePools`,
// `SharedRuleCache`, `LocalEmbedder`, `IndexerState`, live `FolderWatcher`,
// `EgressClient`, `LoopbackLlmClient`, `ApprovalGate`, turn `CancellationToken`s,
// active Orb hit-region mode, and idle resource clocks.
// CONNECTIONS:
//   - Constructed in: backend/src-tauri/src/lib.rs during startup.
//   - Injected via `tauri::State<AppState>` into all commands in `src/commands/**`.
// ============================================================================

use crate::approval_gate::ApprovalGate;
use crate::error::AppError;
use crate::ollama_runtime::OllamaRuntimeManager;
use arc_swap::ArcSwap;
use dashmap::DashMap;
use egress::EgressClient;
use lane_local::embedder::{default_embedder_resource_dir, LocalEmbedder};
use lane_local::indexer::{FolderWatcher, IndexerState};
use lane_local::loopback_llm::LoopbackLlmClient;
use lane_local::path_policy::{RuleCache, SharedRuleCache};
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use storage::repo::egress_repo::SqliteEgressSink;
use storage::repo::settings_repo::get_setting_string;
use storage::StoragePools;
use tokio_util::sync::CancellationToken;

pub const HIT_MODE_ORB: u8 = 0;
pub const HIT_MODE_RING: u8 = 1;
pub const HIT_MODE_HISTORY: u8 = 2;
pub const HIT_MODE_EXPANDED: u8 = 3;
pub const HIT_MODE_TRAY: u8 = 4;
pub const HIT_MODE_MODAL: u8 = 5;

pub struct AppState {
    pub pools: StoragePools,
    pub rules: SharedRuleCache,
    pub embedder: Arc<LocalEmbedder>,
    pub indexer_state: Arc<IndexerState>,
    pub folder_watcher: OnceLock<Arc<FolderWatcher>>,
    pub egress: Arc<EgressClient>,
    pub loopback_llm: Arc<LoopbackLlmClient>,
    pub ollama_runtime: Arc<OllamaRuntimeManager>,
    pub approvals: Arc<ApprovalGate>,
    pub active_turns: DashMap<String, CancellationToken>,
    pub find_mode_sources: DashMap<String, storage::repo::chats_repo::StoredSourceRow>,
    pub app_cancel: CancellationToken,
    pub last_local_llm_use: AtomicI64,
    pub hit_mode: AtomicU8,
}

impl AppState {
    pub fn initialize(
        data_dir: &Path,
        resource_dir: Option<&Path>,
        extractor_bin: Option<std::path::PathBuf>,
    ) -> Result<Self, AppError> {
        // AppState::initialize() opens databases, caches path_rules, binds EgressSink, and wires Lane L / Lane W clients
        // Called from: setup hook in backend/src-tauri/src/lib.rs
        // Connects to: StoragePools::open_and_init(), RuleCache::load_from_db(), EgressClient::new(), LoopbackLlmClient::new()
        let pools = StoragePools::open_and_init(data_dir, None)?;
        let initial_rules = RuleCache::load_from_db(&pools)?;
        let rules = Arc::new(ArcSwap::from_pointee(initial_rules));

        let embedder_dir = resource_dir.map(default_embedder_resource_dir);
        let embedder = Arc::new(LocalEmbedder::new(embedder_dir));

        let sink = Arc::new(SqliteEgressSink::new(pools.clone()));
        let egress = Arc::new(EgressClient::new(sink));

        if let Ok(Some(searx_url)) = get_setting_string(&pools, "searxng_base_url") {
            if !searx_url.trim().is_empty() {
                egress.set_searxng_origin(Some(searx_url));
            }
        }

        let ollama_port = get_setting_string(&pools, "local_llm_port")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(11434);
        let loopback_llm = Arc::new(LoopbackLlmClient::new(ollama_port, None));
        let ollama_runtime = Arc::new(OllamaRuntimeManager::new(
            data_dir,
            pools.clone(),
            egress.clone(),
            loopback_llm.clone(),
        ));

        Ok(Self {
            pools,
            rules,
            embedder,
            indexer_state: Arc::new(IndexerState::new(extractor_bin)),
            folder_watcher: OnceLock::new(),
            egress,
            loopback_llm,
            ollama_runtime,
            approvals: Arc::new(ApprovalGate::new()),
            active_turns: DashMap::new(),
            find_mode_sources: DashMap::new(),
            app_cancel: CancellationToken::new(),
            last_local_llm_use: AtomicI64::new(0),
            hit_mode: AtomicU8::new(HIT_MODE_EXPANDED),
        })
    }

    pub fn sync_folder_watcher(&self) {
        // AppState::sync_folder_watcher() reconciles live OS FSEvents/ReadDirectoryChangesW watches whenever watched_folders change
        // Called from: manage_watched_folders() in src/commands/indexer.rs and delete_all_data() in src/commands/backup.rs
        // Connects to: FolderWatcher::sync() in crates/lane-local/src/indexer.rs
        if let Some(w) = self.folder_watcher.get() {
            w.sync(&self.pools);
        }
    }

    pub fn touch_local_llm_clock(&self) {
        // AppState::touch_local_llm_clock() records current timestamp so 5m idle watchdog knows local LLM is active
        // Called from: src-tauri/src/orchestrator/{engine,lane_router,memory}.rs
        // Connects to: idle unload loop in backend/src-tauri/src/lib.rs
        self.last_local_llm_use
            .store(chrono::Utc::now().timestamp(), Ordering::Relaxed);
    }
}
