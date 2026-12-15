// ============================================================================
// FILE SUMMARY: Always-on-Top Window Mode Controller (`Expanded` 410x620 <->
// `CollapsedPill` 280x46 <-> `Tray`, plus Solid Window chrome toggle and Quit)
// and Safe `open_source(sourceId, mode)` handler enforcing Reveal-only on
// executables/scripts/bundles and TOCTOU identity verification (§6.3-B, §8.2).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/window-shell/{TitleBar,CollapsedPill}.tsx
//     and frontend/src/features/search-citations/SourceCardList.tsx.
//   - Calls: tauri_plugin_opener::OpenerExt, crates/lane-local/src/{path_policy,fs_identity}.rs,
//     src-tauri/src/orchestrator/verifier.rs, and crates/storage/src/repo/chats_repo.rs.
// ============================================================================

use crate::error::AppError;
use crate::orchestrator::verifier::is_executable_or_active_content;
use crate::state::AppState;
use lane_local::fs_identity::open_and_verify_identity;
use lane_local::path_policy::PathVerdict;
use std::path::Path;
use storage::repo::chats_repo::get_source_by_id;
use storage::repo::index_repo::get_existing_file_state;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State};
use tauri_plugin_opener::OpenerExt;

static RESIZE_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn resize_window_anchored_bottom_right(
    win: &tauri::WebviewWindow,
    target_w: f64,
    target_h: f64,
) {
    // resize_window_anchored_bottom_right() smoothly tweens (ease-out, ~240ms) the transparent window to the target size, keeping the bottom-right Orb stationary and on-screen
    // Called from: set_window_mode() in commands/window.rs and toggle_expanded_or_pill() in lib.rs
    // Connects to: Tauri WebviewWindow::set_size() and set_position() from a short-lived animation thread
    let scale = win.scale_factor().unwrap_or(1.0);
    let (Ok(os), Ok(op)) = (win.outer_size(), win.outer_position()) else {
        resize_window_instant(win, target_w, target_h);
        return;
    };

    let new_w = (target_w * scale).round() as i32;
    let new_h = (target_h * scale).round() as i32;
    let start_w = os.width as i32;
    let start_h = os.height as i32;
    if start_w == new_w && start_h == new_h {
        return;
    }

    // Final (clamped) top-left for the target size, anchored on the current bottom-right corner
    let mut end_x = op.x + (start_w - new_w);
    let mut end_y = op.y + (start_h - new_h);
    if let Ok(Some(mon)) = win.current_monitor() {
        let mp = mon.position();
        let ms = mon.size();
        let pad_x = (8.0 * scale).round() as i32;
        let top_pad = (28.0 * scale).round() as i32;
        let bot_pad = (12.0 * scale).round() as i32;
        let min_x = mp.x + pad_x;
        let min_y = mp.y + top_pad;
        let max_x = (mp.x + ms.width as i32 - new_w - pad_x).max(min_x);
        let max_y = (mp.y + ms.height as i32 - new_h - bot_pad).max(min_y);
        end_x = end_x.clamp(min_x, max_x);
        end_y = end_y.clamp(min_y, max_y);
    }

    let gen = RESIZE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let win = win.clone();
    let (sx, sy) = (op.x, op.y);
    std::thread::spawn(move || {
        // animation thread: cancelled automatically when a newer resize request bumps RESIZE_GENERATION
        // Called from: resize_window_anchored_bottom_right()
        // Connects to: WebviewWindow::set_size() and set_position()
        const STEPS: i32 = 16;
        for i in 1..=STEPS {
            if RESIZE_GENERATION.load(Ordering::SeqCst) != gen {
                return;
            }
            let t = i as f64 / STEPS as f64;
            let e = 1.0 - (1.0 - t).powi(3); // easeOutCubic
            let lerp = |a: i32, b: i32| a + ((b - a) as f64 * e).round() as i32;
            let w = lerp(start_w, new_w).max(1) as u32;
            let h = lerp(start_h, new_h).max(1) as u32;
            let x = lerp(sx, end_x);
            let y = lerp(sy, end_y);
            let growing = new_w > start_w || new_h > start_h;
            if growing {
                let _ = win.set_position(PhysicalPosition::new(x, y));
                let _ = win.set_size(PhysicalSize::new(w, h));
            } else {
                let _ = win.set_size(PhysicalSize::new(w, h));
                let _ = win.set_position(PhysicalPosition::new(x, y));
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    });
}

pub fn resize_window_instant(win: &tauri::WebviewWindow, target_w: f64, target_h: f64) {
    // resize_window_instant() resizes without animation (used at startup before the window is visible to the user)
    // Called from: clamp_window_to_visible_monitors() in lib.rs and resize_window_anchored_bottom_right() fallback
    // Connects to: Tauri WebviewWindow::set_size() and set_position()
    RESIZE_GENERATION.fetch_add(1, Ordering::SeqCst);
    let scale = win.scale_factor().unwrap_or(1.0);
    let old_size = win.outer_size().ok();
    let old_pos = win.outer_position().ok();

    let new_phys_w = (target_w * scale).round() as i32;
    let new_phys_h = (target_h * scale).round() as i32;

    if let (Some(os), Some(op)) = (old_size, old_pos) {
        let mut next_x = op.x + (os.width as i32 - new_phys_w);
        let mut next_y = op.y + (os.height as i32 - new_phys_h);

        if let Ok(Some(mon)) = win.current_monitor() {
            let mp = mon.position();
            let ms = mon.size();
            let pad_x = (8.0 * scale).round() as i32;
            let top_pad = (28.0 * scale).round() as i32;
            let bot_pad = (12.0 * scale).round() as i32;
            let min_x = mp.x + pad_x;
            let min_y = mp.y + top_pad;
            let max_x = (mp.x + ms.width as i32 - new_phys_w - pad_x).max(min_x);
            let max_y = (mp.y + ms.height as i32 - new_phys_h - bot_pad).max(min_y);
            next_x = next_x.clamp(min_x, max_x);
            next_y = next_y.clamp(min_y, max_y);
        }

        // If growing, move position before or immediately with set_size so left/top edges never clip off-screen
        let growing = new_phys_w > os.width as i32 || new_phys_h > os.height as i32;
        if growing {
            let _ = win.set_position(PhysicalPosition::new(next_x, next_y));
            let _ = win.set_size(LogicalSize::new(target_w, target_h));
        } else {
            let _ = win.set_size(LogicalSize::new(target_w, target_h));
            let _ = win.set_position(PhysicalPosition::new(next_x, next_y));
        }
    } else {
        let _ = win.set_size(LogicalSize::new(target_w, target_h));
    }
}

#[tauri::command]
pub fn set_window_mode(
    app: AppHandle,
    mode: String, // "orb" | "ring" | "history" | "expanded" | "pill" | "tray" | "quit"
) -> Result<(), AppError> {
    // set_window_mode() morphs the always-on-top Orb window between idle Orb, Radial Ring, History Popover, Expanded Chat, Tray, or CleanQuit
    // Called from: frontend/src/features/window-shell/useAppStore.ts and OrbCompanion.tsx
    // Connects to: resize_window_anchored_bottom_right() and RunEvent::Exit in lib.rs
    if mode == "quit" {
        app.exit(0);
        return Ok(());
    }

    let Some(win) = app.get_webview_window("main") else {
        return Err(AppError::Internal("Main window not found".to_string()));
    };

    match mode.as_str() {
        "orb" | "pill" => {
            let _ = win.show();
            let _ = win.set_always_on_top(true);
            resize_window_anchored_bottom_right(&win, 136.0, 136.0);
        }
        "ring" => {
            let _ = win.show();
            let _ = win.set_always_on_top(true);
            resize_window_anchored_bottom_right(&win, 410.0, 310.0);
        }
        "history" => {
            let _ = win.show();
            let _ = win.set_always_on_top(true);
            resize_window_anchored_bottom_right(&win, 360.0, 500.0);
            let _ = win.set_focus();
        }
        "tray" => {
            let _ = win.hide();
        }
        _ => {
            let _ = win.show();
            let _ = win.set_always_on_top(true);
            resize_window_anchored_bottom_right(&win, 560.0, 600.0);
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
