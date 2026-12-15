// ============================================================================
// FILE SUMMARY: Tauri v2 build script generating desktop window capability and
// resource bindings at compile time.
// CONNECTIONS:
//   - Reads: backend/src-tauri/tauri.conf.json and capabilities/default.json.
//   - Invoked by: Cargo before compiling backend/src-tauri/src/**.
// ============================================================================

fn main() {
    // main() runs tauri_build::build() to wire Tauri v2 desktop configurations and capabilities
    // Called from: Cargo build pipeline for backend/src-tauri
    // Connects to: backend/src-tauri/tauri.conf.json and backend/src-tauri/capabilities/default.json
    tauri_build::build();
}
