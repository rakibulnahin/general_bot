// ============================================================================
// FILE SUMMARY: Native executable entry point hiding the Windows console window
// in release builds and launching `general_bot_lib::run_desktop_app()`.
// CONNECTIONS:
//   - Calls: backend/src-tauri/src/lib.rs (`run_desktop_app`).
// ============================================================================

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // main() starts the standalone GeneralBot Tauri v2 desktop application
    // Called from: OS process loader (.app on macOS / .exe on Windows)
    // Connects to: general_bot_lib::run_desktop_app() in backend/src-tauri/src/lib.rs
    general_bot_lib::run_desktop_app();
}
