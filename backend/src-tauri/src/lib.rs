// ============================================================================
// FILE SUMMARY: Tauri v2 Desktop Application Builder, Single-Instance Lock,
// System Tray / Menu Bar, Global Hotkey (`Cmd/Ctrl+Shift+Space`), Monitor-Bounds
// Clamping, Startup Crash Recovery (§6.1), Idle LLM/Embedder Watchdog, and
// CleanQuit WAL Truncation Hook.
// CONNECTIONS:
//   - Entry point called by: backend/src-tauri/src/main.rs.
//   - Wires together: src-tauri/src/{state,approval_gate,error,key_store,
//     pii_advisory,sidecar,orchestrator/**,commands/**}.rs.
// ============================================================================

pub mod approval_gate;
pub mod commands;
pub mod error;
pub mod key_store;
pub mod orchestrator;
pub mod pii_advisory;
pub mod sidecar;
pub mod state;

use chrono::Utc;
use lane_local::indexer::{crawl_all_watched_folders, spawn_debounced_watcher};
use state::AppState;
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
use tauri::{AppHandle, Manager, PhysicalPosition, RunEvent};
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
                        toggle_expanded_or_pill(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            setup_app_state_and_background_tasks(app.handle())?;
            setup_system_tray(app.handle())?;
            register_default_hotkey(app.handle());
            clamp_window_to_visible_monitors(app.handle());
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
            commands::settings::set_web_provider,
            commands::settings::set_web_summarizer,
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
    // setup_app_state_and_background_tasks() runs §6.1 Steps 2-9 startup recovery, rule reconciliation, watcher, and idle watchdog
    // Called from: Tauri Builder .setup() closure in backend/src-tauri/src/lib.rs
    // Connects to: AppState::initialize(), heal_interrupted_messages(), execute_retroactive_scrub(), and spawn_debounced_watcher()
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
    reconcile_global_denies_on_boot(&state);
    create_daily_snapshot_if_due(&state);

    {
        let pools = state.pools.clone();
        let rules = state.rules.clone();
        let embedder = state.embedder.clone();
        let idx_state = state.indexer_state.clone();
        let cancel = state.app_cancel.child_token();
        tauri::async_runtime::spawn(async move {
            spawn_debounced_watcher(pools, rules, embedder, idx_state, cancel);
        });
    }

    {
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
            if last_llm > 0 && (Utc::now().timestamp() - last_llm) >= 300 {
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
    // Connects to: focus_main_window(), toggle_expanded_or_pill(), and app.exit(0)
    let open_item = MenuItem::with_id(app, "open", "Open GeneralBot", true, None::<&str>)?;
    let pill_item = MenuItem::with_id(app, "pill", "Collapse to Floating Pill", true, None::<&str>)?;
    let pause_item = MenuItem::with_id(app, "toggle_idx", "Pause / Resume Indexing", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit GeneralBot", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&open_item, &pill_item, &pause_item, &quit_item])?;

    let mut tray_builder = TrayIconBuilder::new()
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => focus_main_window(app),
            "pill" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    commands::window::resize_window_anchored_bottom_right(&win, 136.0, 136.0);
                }
            }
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
    // Connects to: tauri_plugin_global_shortcut handler -> toggle_expanded_or_pill()
    let mods = if cfg!(target_os = "macos") {
        Modifiers::SUPER | Modifiers::SHIFT
    } else {
        Modifiers::CONTROL | Modifiers::SHIFT
    };
    let shortcut = Shortcut::new(Some(mods), Code::Space);
    let _ = app.global_shortcut().register(shortcut);
}

fn focus_main_window(app: &AppHandle) {
    // focus_main_window() shows, pins always-on-top, and focuses the main floating Orb window
    // Called from: single-instance callback and Tray menu "open" in backend/src-tauri/src/lib.rs
    // Connects to: WebviewWindow("main")
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.set_always_on_top(true);
        commands::window::resize_window_anchored_bottom_right(&win, 560.0, 600.0);
        let _ = win.set_focus();
    }
}

fn toggle_expanded_or_pill(app: &AppHandle) {
    // toggle_expanded_or_pill() toggles between compact floating Orb (136x136) and Expanded (560x600)
    // Called from: global hotkey handler in backend/src-tauri/src/lib.rs
    // Connects to: commands::window::resize_window_anchored_bottom_right()
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let scale = win.scale_factor().unwrap_or(1.0);
        let logical_h = win
            .inner_size()
            .map(|s| s.height as f64 / scale)
            .unwrap_or(600.0);
        if logical_h < 220.0 {
            commands::window::resize_window_anchored_bottom_right(&win, 560.0, 600.0);
            let _ = win.set_focus();
        } else {
            commands::window::resize_window_anchored_bottom_right(&win, 136.0, 136.0);
        }
    }
}

fn clamp_window_to_visible_monitors(app: &AppHandle) {
    // clamp_window_to_visible_monitors() enforces initial 560x600 expanded size and clamps inside visible screen bounds (§8.2)
    // Called from: Tauri Builder .setup() closure in backend/src-tauri/src/lib.rs
    // Connects to: commands::window::resize_window_anchored_bottom_right(), available_monitors(), and set_position()
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    commands::window::resize_window_instant(&win, 560.0, 600.0);
    let Ok(pos) = win.outer_position() else {
        return;
    };
    let Ok(monitors) = win.available_monitors() else {
        return;
    };
    if monitors.is_empty() {
        return;
    }

    let on_any_screen = monitors.iter().any(|m| {
        let mp = m.position();
        let ms = m.size();
        pos.x >= mp.x
            && pos.y >= mp.y
            && pos.x < (mp.x + ms.width as i32 - 120)
            && pos.y < (mp.y + ms.height as i32 - 80)
    });

    if !on_any_screen {
        if let Ok(Some(primary)) = win.primary_monitor() {
            let scale = win.scale_factor().unwrap_or(1.0);
            let pw = (560.0 * scale).round() as i32;
            let ph = (600.0 * scale).round() as i32;
            let mp = primary.position();
            let ms = primary.size();
            let safe_x = (mp.x + ms.width as i32 - pw - 28).max(mp.x + 16);
            let safe_y = (mp.y + ms.height as i32 - ph - 96).max(mp.y + 36);
            let _ = win.set_position(PhysicalPosition::new(safe_x, safe_y));
        }
    }
}

fn execute_clean_quit(app: &AppHandle) {
    // execute_clean_quit() cancels active tasks, unloads local LLM, and checkpoints WAL on both DBs (§6.1)
    // Called from: RunEvent::Exit handler in backend/src-tauri/src/lib.rs
    // Connects to: AppState.app_cancel and StoragePools::checkpoint_all()
    if let Some(state) = app.try_state::<AppState>() {
        state.app_cancel.cancel();
        for entry in state.active_turns.iter() {
            entry.value().cancel();
        }
        state.pools.checkpoint_all();
    }
}
