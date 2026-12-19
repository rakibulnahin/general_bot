// ============================================================================
// FILE SUMMARY: Tauri v2 Desktop Application Builder, Single-Instance Lock,
// System Tray / Menu Bar, Global Hotkey (`Cmd/Ctrl+Shift+Space`), Fixed-Canvas
// Placement, Native Hit-Region Click-Through & Unfocused Hover Supervisor,
// Live `FolderWatcher` Lifecycle, Startup Crash Recovery (§6.1), Idle LLM /
// Embedder Watchdog, and CleanQuit WAL Truncation Hook.
// CONNECTIONS:
//   - Entry point called by: backend/src-tauri/src/main.rs.
//   - Wires together: src-tauri/src/{state,approval_gate,error,key_store,
//     pii_advisory,ollama_runtime/**,orchestrator/**,commands/**}.rs.
// ============================================================================

pub mod approval_gate;
pub mod commands;
pub mod error;
pub mod key_store;
pub mod ollama_runtime;
pub mod orchestrator;
pub mod pii_advisory;
pub mod state;

use chrono::Utc;
use commands::window::{enforce_fixed_canvas_size, CANVAS_HEIGHT, CANVAS_WIDTH};
use lane_local::indexer::{crawl_all_watched_folders, FolderWatcher};
use state::{
    AppState, HIT_MODE_EXPANDED, HIT_MODE_HISTORY, HIT_MODE_MODAL, HIT_MODE_ORB, HIT_MODE_RING,
    HIT_MODE_TRAY,
};
use std::sync::atomic::Ordering;
use std::time::Duration;
use storage::backup::create_online_backup;
use storage::repo::audit_repo::purge_old_audit_events;
use storage::repo::chats_repo::heal_interrupted_messages;
use storage::repo::rules_repo::list_all_rules_and_identities;
use storage::repo::settings_repo::get_setting_string;
use storage::scrub::execute_retroactive_scrub;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, RunEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

pub fn run_desktop_app() {
    // run_desktop_app() configures all Tauri v2 plugins, startup recovery, tray, hotkey, IPC handlers, and CleanQuit
    // Called from: main() in backend/src-tauri/src/main.rs
    // Connects to: AppState::initialize(), all #[tauri::command] handlers, and RunEvent::Exit
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app);
        }))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_window_state::StateFlags::POSITION)
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle_orb_panel_from_shortcut(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            setup_app_state_and_background_tasks(app.handle())?;
            setup_system_tray(app.handle())?;
            register_default_hotkey(app.handle());
            initialize_orb_window_placement(app.handle());
            spawn_orb_cursor_supervisor(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::chat::get_app_info,
            commands::chat::send_message,
            commands::chat::cancel_turn,
            commands::chat::list_chats,
            commands::chat::create_chat,
            commands::chat::get_chat,
            commands::chat::toggle_pin_chat,
            commands::chat::delete_chat,
            commands::permissions::resolve_permission,
            commands::permissions::list_path_rules,
            commands::permissions::upsert_path_rule,
            commands::permissions::promote_path_rule,
            commands::permissions::remove_path_rule,
            commands::indexer::search_files,
            commands::indexer::manage_watched_folders,
            commands::indexer::set_indexing_state,
            commands::indexer::get_index_stats,
            commands::memory_audit::get_chat_memories,
            commands::memory_audit::delete_chat_memory,
            commands::memory_audit::get_chat_audit_log,
            commands::feedback::submit_feedback,
            commands::window::set_window_mode,
            commands::window::set_solid_window_chrome,
            commands::window::open_source,
            commands::privacy::get_privacy_status,
            commands::privacy::set_privacy_mode,
            commands::privacy::get_egress_log,
            commands::privacy::clear_egress_log,
            commands::privacy::export_egress_log,
            commands::models::get_model_status,
            commands::models::list_model_catalog,
            commands::models::select_local_model,
            commands::models::list_llm_providers,
            commands::models::save_llm_provider,
            commands::models::remove_llm_provider,
            commands::models::set_active_summarizer,
            commands::models::test_llm_provider,
            commands::ollama_setup::get_runtime_control_snapshot,
            commands::ollama_setup::connect_existing_ollama,
            commands::ollama_setup::install_ollama_one_click,
            commands::ollama_setup::pull_local_model,
            commands::ollama_setup::cancel_ollama_operation,
            commands::ollama_setup::start_and_activate_local_model,
            commands::ollama_setup::set_global_local_ai_active,
            commands::ollama_setup::set_global_cloud_ai_active,
            commands::ollama_setup::delete_installed_local_model,
            commands::settings::get_web_provider_status,
            commands::settings::set_web_provider,
            commands::settings::remove_web_key,
            commands::settings::test_web_search,
            commands::settings::manage_mcp_servers,
            commands::settings::get_onboarding_state,
            commands::settings::complete_onboarding,
            commands::backup::export_backup,
            commands::backup::restore_backup,
            commands::backup::delete_all_data,
            commands::backup::get_diagnostics_bundle,
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("Failed to build GeneralBot Tauri v2 application");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            execute_clean_quit(app_handle);
        }
    });
}

fn setup_app_state_and_background_tasks(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    // setup_app_state_and_background_tasks() runs §6.1 Steps 2-9 startup recovery, rule reconciliation, live FolderWatcher, and idle watchdog
    // Called from: Tauri Builder .setup() closure in backend/src-tauri/src/lib.rs
    // Connects to: AppState::initialize(), heal_interrupted_messages(), execute_retroactive_scrub(), and FolderWatcher::start()
    let data_dir = app.path().app_data_dir()?;
    let resource_dir = app.path().resource_dir().ok();
    let extractor_bin = resource_dir
        .as_ref()
        .map(|r| {
            if cfg!(windows) {
                r.join("extractor-worker.exe")
            } else {
                r.join("extractor-worker")
            }
        })
        .filter(|p| p.exists());

    let state = AppState::initialize(&data_dir, resource_dir.as_deref(), extractor_bin)?;
    state
        .embedder
        .verify_bundled_checksum()
        .map_err(std::io::Error::other)?;

    let _ = heal_interrupted_messages(&state.pools);
    let _ = purge_old_audit_events(&state.pools, 90);
    commands::models::ensure_default_llm_providers_seeded(&state.pools);
    reconcile_global_denies_on_boot(&state);
    create_daily_snapshot_if_due(&state);

    let local_setup_done = state.ollama_runtime.is_local_setup_completed();
    if !local_setup_done {
        state.indexer_state.paused.store(true, Ordering::Relaxed);
    }

    // Auto-restore Local Ollama daemon & warm active model only if setup is complete and global Local AI was left Started (Thought 4)
    {
        let runtime_mgr = state.ollama_runtime.clone();
        tauri::async_runtime::spawn(async move {
            runtime_mgr.auto_restore_on_boot().await;
        });
    }

    // Start the persistent OS filesystem watcher and store its handle on AppState so folder additions sync immediately
    {
        let pools = state.pools.clone();
        let rules = state.rules.clone();
        let embedder = state.embedder.clone();
        let idx_state = state.indexer_state.clone();
        let cancel = state.app_cancel.child_token();
        let watcher_slot_app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(watcher) = FolderWatcher::start(pools, rules, embedder, idx_state, cancel) {
                if let Some(st) = watcher_slot_app.try_state::<AppState>() {
                    let _ = st.folder_watcher.set(watcher);
                }
            }
        });
    }

    if local_setup_done {
        let pools = state.pools.clone();
        let rules = state.rules.clone();
        let embedder = state.embedder.clone();
        let idx_state = state.indexer_state.clone();
        let cancel = state.app_cancel.child_token();
        tauri::async_runtime::spawn(async move {
            crawl_all_watched_folders(pools, rules, embedder, idx_state, cancel).await;
        });
    }

    app.manage(state);
    spawn_idle_resource_watchdog(app.clone());
    Ok(())
}

fn reconcile_global_denies_on_boot(state: &AppState) {
    // reconcile_global_denies_on_boot() re-runs idempotent purges for every global deny rule (§6.1 Step 6)
    // Called from: setup_app_state_and_background_tasks() in backend/src-tauri/src/lib.rs
    // Connects to: storage::scrub::execute_retroactive_scrub()
    if let Ok((rules, idents)) = list_all_rules_and_identities(&state.pools) {
        for r in rules
            .into_iter()
            .filter(|r| r.scope == "global" && r.policy == "deny")
        {
            let _ = execute_retroactive_scrub(&state.pools, &r.path_key, &idents);
        }
    }
}

fn create_daily_snapshot_if_due(state: &AppState) {
    // create_daily_snapshot_if_due() maintains a rolling daily online backup of precious app.db (§6.1 Step 9)
    // Called from: setup_app_state_and_background_tasks() in backend/src-tauri/src/lib.rs
    // Connects to: storage::backup::create_online_backup()
    let day_stamp = Utc::now().format("%Y-%m-%d").to_string();
    let target = state
        .pools
        .backups_dir
        .join(format!("app-daily-{day_stamp}.db"));
    if !target.exists() {
        if let Ok(conn) = state.pools.app.get() {
            let _ = create_online_backup(&conn, &target);
        }
    }
}

fn spawn_idle_resource_watchdog(app: AppHandle) {
    // spawn_idle_resource_watchdog() unloads local LLM after 5m idle and embedder after 10m idle (§6.5-E)
    // Called from: setup_app_state_and_background_tasks() in backend/src-tauri/src/lib.rs
    // Connects to: LoopbackLlmClient::unload_idle_model() and LocalEmbedder::maybe_unload_if_idle()
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let Some(state) = app.try_state::<AppState>() else {
                break;
            };
            if state.app_cancel.is_cancelled() {
                break;
            }
            state.embedder.maybe_unload_if_idle(600);

            let last_llm = state.last_local_llm_use.load(Ordering::Relaxed);
            if state.ollama_runtime.is_global_local_ai_active()
                && last_llm > 0
                && (Utc::now().timestamp() - last_llm) >= 300
            {
                state.last_local_llm_use.store(0, Ordering::Relaxed);
                let model = get_setting_string(&state.pools, "local_model")
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let _ = state.loopback_llm.unload_idle_model(&model).await;
            }
        }
    });
}

fn setup_system_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    // setup_system_tray() registers the macOS Menu Bar / Windows System Tray icon and lifecycle actions
    // Called from: Tauri Builder .setup() closure in backend/src-tauri/src/lib.rs
    // Connects to: focus_main_window(), collapse_to_orb_from_tray(), and app.exit(0)
    let open_item = MenuItem::with_id(app, "open", "Open GeneralBot", true, None::<&str>)?;
    let pill_item =
        MenuItem::with_id(app, "pill", "Minimize to Smiley Orb", true, None::<&str>)?;
    let pause_item = MenuItem::with_id(
        app,
        "toggle_idx",
        "Pause / Resume Indexing",
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit GeneralBot", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&open_item, &pill_item, &pause_item, &quit_item])?;

    let mut tray_builder = TrayIconBuilder::new()
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => focus_main_window(app),
            "pill" => collapse_to_orb_from_tray(app),
            "toggle_idx" => {
                if let Some(st) = app.try_state::<AppState>() {
                    let cur = st.indexer_state.paused.load(Ordering::Relaxed);
                    st.indexer_state.paused.store(!cur, Ordering::Relaxed);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        tray_builder = tray_builder.icon(icon);
    }
    let _tray = tray_builder.build(app)?;
    Ok(())
}

fn register_default_hotkey(app: &AppHandle) {
    // register_default_hotkey() registers Cmd/Ctrl+Shift+Space without crashing if another app owns it (§8.2)
    // Called from: Tauri Builder .setup() closure in backend/src-tauri/src/lib.rs
    // Connects to: tauri_plugin_global_shortcut handler -> toggle_orb_panel_from_shortcut()
    let mods = if cfg!(target_os = "macos") {
        Modifiers::SUPER | Modifiers::SHIFT
    } else {
        Modifiers::CONTROL | Modifiers::SHIFT
    };
    let shortcut = Shortcut::new(Some(mods), Code::Space);
    let _ = app.global_shortcut().register(shortcut);
}

fn focus_main_window(app: &AppHandle) {
    // focus_main_window() reveals and focuses the Chat panel inside the fixed Orb overlay window
    // Called from: single-instance callback and Tray menu "open" in backend/src-tauri/src/lib.rs
    // Connects to: WebviewWindow("main") and 'orb-shell-command' frontend event
    if let Some(st) = app.try_state::<AppState>() {
        st.hit_mode.store(HIT_MODE_EXPANDED, Ordering::SeqCst);
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.set_always_on_top(true);
        let _ = win.set_ignore_cursor_events(false);
        let _ = win.set_focus();
    }
    let _ = app.emit("orb-shell-command", "open");
}

fn collapse_to_orb_from_tray(app: &AppHandle) {
    // collapse_to_orb_from_tray() folds panels down to just the floating Smiley Orb
    // Called from: Tray menu "pill" in backend/src-tauri/src/lib.rs
    // Connects to: AppState.hit_mode and 'orb-shell-command' frontend event
    if let Some(st) = app.try_state::<AppState>() {
        st.hit_mode.store(HIT_MODE_ORB, Ordering::SeqCst);
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.set_always_on_top(true);
    }
    let _ = app.emit("orb-shell-command", "collapse");
}

fn toggle_orb_panel_from_shortcut(app: &AppHandle) {
    // toggle_orb_panel_from_shortcut() toggles between idle Smiley Orb and Expanded Chat on Cmd/Ctrl+Shift+Space
    // Called from: global hotkey handler in backend/src-tauri/src/lib.rs
    // Connects to: focus_main_window() and collapse_to_orb_from_tray()
    let cur_mode = app
        .try_state::<AppState>()
        .map(|st| st.hit_mode.load(Ordering::SeqCst))
        .unwrap_or(HIT_MODE_EXPANDED);
    if cur_mode == HIT_MODE_EXPANDED {
        collapse_to_orb_from_tray(app);
    } else {
        focus_main_window(app);
    }
}

fn initialize_orb_window_placement(app: &AppHandle) {
    // initialize_orb_window_placement() sets the fixed 540x600 canvas once at boot and ensures the Smiley Orb is on a visible monitor
    // Called from: Tauri Builder .setup() closure in backend/src-tauri/src/lib.rs
    // Connects to: enforce_fixed_canvas_size() and WebviewWindow::available_monitors()
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    enforce_fixed_canvas_size(&win);
    let Ok(pos) = win.outer_position() else {
        return;
    };
    let Ok(monitors) = win.available_monitors() else {
        return;
    };
    if monitors.is_empty() {
        return;
    }

    let scale = win.scale_factor().unwrap_or(1.0);
    let pw = (CANVAS_WIDTH * scale).round() as i32;
    let ph = (CANVAS_HEIGHT * scale).round() as i32;
    let orb_cx = pos.x + pw - (58.0 * scale).round() as i32;
    let orb_cy = pos.y + ph - (58.0 * scale).round() as i32;

    let orb_on_any_screen = monitors.iter().any(|m| {
        let mp = m.position();
        let ms = m.size();
        orb_cx >= mp.x + 20
            && orb_cy >= mp.y + 40
            && orb_cx <= mp.x + ms.width as i32 - 20
            && orb_cy <= mp.y + ms.height as i32 - 20
    });

    if !orb_on_any_screen {
        if let Ok(Some(primary)) = win.primary_monitor() {
            let mp = primary.position();
            let ms = primary.size();
            let safe_x = (mp.x + ms.width as i32 - pw - (24.0 * scale).round() as i32).max(mp.x + 12);
            let safe_y =
                (mp.y + ms.height as i32 - ph - (88.0 * scale).round() as i32).max(mp.y + 32);
            let _ = win.set_position(PhysicalPosition::new(safe_x, safe_y));
        }
    }
}

fn is_cursor_inside_active_region(mode: u8, lx: f64, ly: f64, win_w: f64, win_h: f64) -> bool {
    // is_cursor_inside_active_region() computes exact logical hit-testing for click-through vs interactive UI surfaces
    // Called from: spawn_orb_cursor_supervisor() in backend/src-tauri/src/lib.rs
    // Connects to: WebviewWindow::set_ignore_cursor_events()
    let ocx = win_w - 58.0;
    let ocy = win_h - 58.0;
    let dist_orb = ((lx - ocx).powi(2) + (ly - ocy).powi(2)).sqrt();
    let in_orb = dist_orb <= 56.0;

    match mode {
        HIT_MODE_TRAY => false,
        HIT_MODE_MODAL => lx >= 0.0 && lx <= win_w && ly >= 0.0 && ly <= win_h,
        HIT_MODE_ORB => in_orb,
        HIT_MODE_RING => {
            in_orb
                || (lx >= ocx - 335.0
                    && lx <= ocx + 56.0
                    && ly >= ocy - 245.0
                    && ly <= ocy + 56.0)
        }
        HIT_MODE_HISTORY => {
            in_orb
                || (lx >= 165.0
                    && lx <= win_w - 80.0
                    && ly >= 105.0
                    && ly <= win_h - 74.0)
        }
        _ => {
            // HIT_MODE_EXPANDED: Main Card [10..win_w-86, 10..win_h-74] union Orb circle
            in_orb
                || (lx >= 10.0
                    && lx <= win_w - 86.0
                    && ly >= 10.0
                    && ly <= win_h - 74.0)
        }
    }
}

fn spawn_orb_cursor_supervisor(app: AppHandle) {
    // spawn_orb_cursor_supervisor() drives 30Hz native click-through hit-testing, unfocused hover, and cursor eye-tracking
    // Called from: Tauri Builder .setup() closure in backend/src-tauri/src/lib.rs
    // Connects to: WebviewWindow::set_ignore_cursor_events() and OrbCompanion.tsx ('orb-hover' & 'orb-look')
    tauri::async_runtime::spawn(async move {
        let mut ignoring_cursor: Option<bool> = None;
        let mut hover_active = false;
        let mut last_look: (f64, f64) = (0.0, 0.0);

        loop {
            tokio::time::sleep(Duration::from_millis(34)).await;
            let Some(state) = app.try_state::<AppState>() else {
                break;
            };
            if state.app_cancel.is_cancelled() {
                break;
            }
            let mode = state.hit_mode.load(Ordering::SeqCst);
            if mode == HIT_MODE_TRAY {
                continue;
            }

            let Some(win) = app.get_webview_window("main") else {
                continue;
            };
            if !win.is_visible().unwrap_or(false) {
                continue;
            }

            let (Ok(cursor), Ok(pos), Ok(size)) = (
                win.cursor_position(),
                win.outer_position(),
                win.outer_size(),
            ) else {
                continue;
            };

            let scale = win.scale_factor().unwrap_or(1.0);
            let win_w = size.width as f64 / scale;
            let win_h = size.height as f64 / scale;
            let lx = (cursor.x - pos.x as f64) / scale;
            let ly = (cursor.y - pos.y as f64) / scale;

            let ocx = win_w - 58.0;
            let ocy = win_h - 58.0;
            let dx = lx - ocx;
            let dy = ly - ocy;
            let dist = (dx * dx + dy * dy).sqrt();

            // 1. Toggle native OS click-through so empty transparent areas pass clicks directly to underlying apps
            let inside_active = is_cursor_inside_active_region(mode, lx, ly, win_w, win_h);
            let should_ignore = !inside_active;
            if ignoring_cursor != Some(should_ignore) {
                if win.set_ignore_cursor_events(should_ignore).is_ok() {
                    ignoring_cursor = Some(should_ignore);
                }
            }

            // 2. Smooth eye-tracking toward cursor (focused or unfocused)
            if dist <= 340.0 {
                let d_norm = dist.max(1.0);
                let mag = (dist / 28.0).min(6.5);
                let fx = (dx / d_norm) * mag;
                let fy = (dy / d_norm) * mag;
                if (fx - last_look.0).abs() > 0.3 || (fy - last_look.1).abs() > 0.3 {
                    last_look = (fx, fy);
                    let _ = app.emit("orb-look", serde_json::json!({ "x": fx, "y": fy }));
                }
            }

            // 3. Reliable hover enter/leave detection (works seamlessly even when another macOS app is focused)
            let in_orb_trigger = dist <= 52.0;
            let in_ring_keepalive = lx >= ocx - 335.0
                && lx <= ocx + 56.0
                && ly >= ocy - 245.0
                && ly <= ocy + 56.0;
            let next_hover = if hover_active {
                if mode == HIT_MODE_RING {
                    in_ring_keepalive
                } else {
                    in_orb_trigger
                }
            } else {
                in_orb_trigger
            };

            if next_hover != hover_active {
                hover_active = next_hover;
                let _ = app.emit("orb-hover", next_hover);
            }
        }
    });
}

fn execute_clean_quit(app: &AppHandle) {
    // execute_clean_quit() cancels active tasks, unloads & stops local Ollama (Thought 7), and checkpoints WAL on both DBs (§6.1)
    // Called from: RunEvent::Exit handler in backend/src-tauri/src/lib.rs
    // Connects to: AppState.app_cancel, OllamaRuntimeManager::shutdown_on_app_exit(), and StoragePools::checkpoint_all()
    if let Some(state) = app.try_state::<AppState>() {
        state.app_cancel.cancel();
        for entry in state.active_turns.iter() {
            entry.value().cancel();
        }
        state.ollama_runtime.shutdown_on_app_exit();
        state.pools.checkpoint_all();
    }
}
