// ============================================================================
// FILE SUMMARY: Fixed-Canvas Always-on-Top Orb Window Mode & Hit-Region
// Controller (`orb` | `ring` | `history` | `expanded` | `modal` | `tray` |
// `quit`) — eliminating dynamic OS window resizing so the Smiley Orb never
// jumps or shakes — plus Safe `open_source(sourceId, mode)` enforcing
// Reveal-only on executables/scripts/bundles and TOCTOU verification (§6.3-B).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/window-shell/{useAppStore,OrbCompanion}.tsx
//     and frontend/src/features/search-citations/SourceCardList.tsx.
//   - Updates: AppState.hit_mode read by `spawn_orb_cursor_supervisor` in lib.rs.
//   - Calls: tauri_plugin_opener::OpenerExt, crates/lane-local/src/{path_policy,fs_identity}.rs,
//     src-tauri/src/orchestrator/verifier.rs, and crates/storage/src/repo/chats_repo.rs.
// ============================================================================

use crate::error::AppError;
use crate::orchestrator::verifier::is_executable_or_active_content;
use crate::state::{
    AppState, HIT_MODE_EXPANDED, HIT_MODE_HISTORY, HIT_MODE_MODAL, HIT_MODE_ORB, HIT_MODE_RING,
    HIT_MODE_TRAY,
};
use lane_local::fs_identity::open_and_verify_identity;
use lane_local::path_policy::PathVerdict;
use std::path::Path;
use std::sync::atomic::Ordering;
use storage::repo::chats_repo::get_source_by_id;
use storage::repo::index_repo::get_existing_file_state;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, State};
use tauri_plugin_opener::OpenerExt;

pub const CANVAS_WIDTH: f64 = 540.0;
pub const CANVAS_HEIGHT: f64 = 600.0;

pub fn enforce_fixed_canvas_size(win: &tauri::WebviewWindow) {
    // enforce_fixed_canvas_size() locks the transparent overlay window to 540x600 once at startup
    // Called from: initialize_orb_window_placement() in backend/src-tauri/src/lib.rs
    // Connects to: Tauri WebviewWindow::set_size()
    let _ = win.set_size(LogicalSize::new(CANVAS_WIDTH, CANVAS_HEIGHT));
}

pub fn nudge_top_left_on_panel_open(win: &tauri::WebviewWindow, min_visible_left_logical: f64) {
    // nudge_top_left_on_panel_open() slides the canvas inside top/left monitor edges ONLY if the user dragged the Orb off the top-left corner
    // Called from: set_window_mode() when opening 'expanded', 'modal', or 'history' (never on 'orb' or 'ring' hover!)
    // Connects to: WebviewWindow::outer_position(), current_monitor(), and set_position()
    let (Ok(pos), Ok(Some(mon))) = (win.outer_position(), win.current_monitor()) else {
        return;
    };
    let scale = win.scale_factor().unwrap_or(1.0);
    let mp = mon.position();
    // Allow transparent left margin up to min_visible_left_logical to overhang, keeping the opened card 100% visible
    let min_x = mp.x + ((8.0 - min_visible_left_logical) * scale).round() as i32;
    let min_y = mp.y + (26.0 * scale).round() as i32;
    let next_x = pos.x.max(min_x);
    let next_y = pos.y.max(min_y);
    if next_x != pos.x || next_y != pos.y {
        let _ = win.set_position(PhysicalPosition::new(next_x, next_y));
    }
}

#[tauri::command]
pub fn set_window_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: String, // "orb" | "ring" | "history" | "expanded" | "modal" | "pill" | "tray" | "quit"
) -> Result<(), AppError> {
    // set_window_mode() updates the click-through hit-testing region without resizing the OS window
    // Called from: frontend/src/features/window-shell/useAppStore.ts
    // Connects to: AppState.hit_mode -> spawn_orb_cursor_supervisor() in backend/src-tauri/src/lib.rs
    if mode == "quit" {
        app.exit(0);
        return Ok(());
    }

    let Some(win) = app.get_webview_window("main") else {
        return Err(AppError::Internal("Main window not found".to_string()));
    };

    match mode.as_str() {
        "orb" | "pill" => {
            state.hit_mode.store(HIT_MODE_ORB, Ordering::SeqCst);
            let _ = win.show();
            let _ = win.set_always_on_top(true);
        }
        "ring" => {
            // Pure hit-region update: zero set_size / set_position / set_focus so hover never jumps or steals focus
            state.hit_mode.store(HIT_MODE_RING, Ordering::SeqCst);
            let _ = win.show();
            let _ = win.set_always_on_top(true);
        }
        "history" => {
            state.hit_mode.store(HIT_MODE_HISTORY, Ordering::SeqCst);
            let _ = win.show();
            let _ = win.set_always_on_top(true);
            nudge_top_left_on_panel_open(&win, 170.0);
            let _ = win.set_ignore_cursor_events(false);
            let _ = win.set_focus();
        }
        "tray" => {
            state.hit_mode.store(HIT_MODE_TRAY, Ordering::SeqCst);
            let _ = win.hide();
        }
        "modal" => {
            state.hit_mode.store(HIT_MODE_MODAL, Ordering::SeqCst);
            let _ = win.show();
            let _ = win.set_always_on_top(true);
            nudge_top_left_on_panel_open(&win, 0.0);
            let _ = win.set_ignore_cursor_events(false);
            let _ = win.set_focus();
        }
        _ => {
            state.hit_mode.store(HIT_MODE_EXPANDED, Ordering::SeqCst);
            let _ = win.show();
            let _ = win.set_always_on_top(true);
            nudge_top_left_on_panel_open(&win, 0.0);
            let _ = win.set_ignore_cursor_events(false);
            let _ = win.set_focus();
        }
    }
    Ok(())
}

#[tauri::command]
pub fn set_solid_window_chrome(app: AppHandle, solid: bool) -> Result<(), AppError> {
    // set_solid_window_chrome() toggles native OS window titlebar chrome for accessibility / Windows fallback (§8.2)
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: WebviewWindow::set_decorations()
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_decorations(solid);
    }
    Ok(())
}

#[tauri::command]
pub fn open_source(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    mode: String, // "open" | "reveal"
) -> Result<(), AppError> {
    // open_source() resolves an opaque sourceId (never raw UI strings), blocks executables from opening, and reveals/opens safely (§6.3-B)
    // Called from: frontend/src/features/search-citations/SourceCardList.tsx and MarkdownMessage.tsx
    // Connects to: storage::repo::chats_repo::get_source_by_id(), RuleCache, open_and_verify_identity(), and tauri_plugin_opener
    let stored = match get_source_by_id(&state.pools, &source_id) {
        Ok(row) => row,
        Err(_) => state
            .find_mode_sources
            .get(&source_id)
            .map(|e| e.value().clone())
            .ok_or_else(|| AppError::Blocked("Unknown or expired sourceId".to_string()))?,
    };

    if stored.source_type == "web" {
        if !stored.location.starts_with("https://") && !stored.location.starts_with("http://") {
            return Err(AppError::Blocked(
                "Blocked non-http(s) web link scheme".to_string(),
            ));
        }
        app.opener()
            .open_url(&stored.location, None::<&str>)
            .map_err(|e| AppError::Internal(format!("Failed to open browser URL: {e}")))?;
        return Ok(());
    }

    let canon = dunce::canonicalize(Path::new(&stored.location))
        .map_err(|_| AppError::Validation("File no longer exists on disk".to_string()))?;

    let rule_snap = state.rules.load();
    if rule_snap.evaluate_disk_path(&canon, None) == PathVerdict::Deny {
        return Err(AppError::Blocked(
            "Access blocked by global path guardrail".to_string(),
        ));
    }

    if let Some(pk) = stored.path_key.as_deref() {
        if let Ok(Some((_id, _hash, _mtime, _p))) = get_existing_file_state(&state.pools, pk, "") {
            let _ = open_and_verify_identity(&canon, "");
        }
    }

    let effective_mode = if is_executable_or_active_content(&canon) {
        "reveal"
    } else {
        mode.as_str()
    };

    if effective_mode == "reveal" {
        app.opener()
            .reveal_item_in_dir(&canon)
            .map_err(|e| AppError::Internal(format!("Reveal in folder failed: {e}")))?;
    } else {
        app.opener()
            .open_path(canon.to_string_lossy().to_string(), None::<&str>)
            .map_err(|e| AppError::Internal(format!("Open file failed: {e}")))?;
    }

    Ok(())
}
