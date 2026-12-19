// ============================================================================
// FILE SUMMARY: Background `ollama serve` Process Supervisor (`process.rs`)
// binding Ollama strictly to `127.0.0.1:11434` (zero LAN exposure, zero console
// window on Windows) and cleanly terminating the local model + daemon when the
// user clicks `Stop` (Thought 4) or closes GeneralBot (Thought 7).
// CONNECTIONS:
//   - Called by: OllamaRuntimeManager in src-tauri/src/ollama_runtime/mod.rs.
//   - Connects to: LoopbackLlmClient::probe_health() in crates/lane-local/src/loopback_llm.rs
//     and sysinfo process inspection on clean shutdown.
// ============================================================================

use crate::error::AppError;
use lane_local::loopback_llm::LoopbackLlmClient;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, Signal, System};

pub struct ManagedOllamaProcess {
    child: Mutex<Option<Child>>,
    active_for_session: AtomicBool,
}

impl ManagedOllamaProcess {
    pub fn new() -> Self {
        // ManagedOllamaProcess::new() initializes an empty child-process supervisor
        // Called from: OllamaRuntimeManager::new() in src-tauri/src/ollama_runtime/mod.rs
        // Connects to: start_daemon() and stop_daemon_blocking()
        Self {
            child: Mutex::new(None),
            active_for_session: AtomicBool::new(false),
        }
    }

    pub async fn start_daemon(
        &self,
        bin_path: Option<&Path>,
        port: u16,
        loopback: &LoopbackLlmClient,
    ) -> Result<(), AppError> {
        // start_daemon() connects to an already-running 127.0.0.1 daemon or spawns `ollama serve` silently
        // Called from: OllamaRuntimeManager::{connect_existing,install_one_click,set_local_ai_active,auto_restore_on_boot}
        // Connects to: LoopbackLlmClient::probe_health()
        if loopback.probe_health().await {
            self.active_for_session.store(true, Ordering::SeqCst);
            return Ok(());
        }

        let Some(exe) = bin_path.filter(|p| p.is_file()) else {
            return Err(AppError::Validation(
                "Ollama is not installed yet — use 1-Click Setup to install it.".to_string(),
            ));
        };

        let mut cmd = Command::new(exe);
        cmd.arg("serve")
            .env("OLLAMA_HOST", format!("127.0.0.1:{port}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let spawned = cmd
            .spawn()
            .map_err(|e| AppError::Internal(format!("Failed to launch Ollama daemon: {e}")))?;

        {
            let mut guard = self.child.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(spawned);
        }
        self.active_for_session.store(true, Ordering::SeqCst);

        // Wait up to 9 seconds for 127.0.0.1:<port> to accept loopback connections
        for _ in 0..60 {
            if loopback.probe_health().await {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }

        Err(AppError::Internal(format!(
            "Ollama started from {}, but did not respond on 127.0.0.1:{port} within 9s.",
            exe.display()
        )))
    }

    pub fn stop_daemon_blocking(&self) {
        // stop_daemon_blocking() terminates the local Ollama server process when Stopped (Thought 4) or on App Quit (Thought 7)
        // Called from: OllamaRuntimeManager::{set_local_ai_active(false), shutdown_on_app_exit}
        // Connects to: Child::kill() and sysinfo user-owned ollama process termination
        let was_active = self.active_for_session.swap(false, Ordering::SeqCst);

        let mut killed_child = false;
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
                killed_child = true;
            }
        }

        // If connected to a local Ollama process that wasn't our direct Child handle, stop it when active_for_session was true
        if was_active && !killed_child {
            terminate_user_ollama_processes();
        }
    }
}

fn terminate_user_ollama_processes() {
    // terminate_user_ollama_processes() sends a graceful termination signal to user-owned local `ollama` daemon processes
    // Called from: ManagedOllamaProcess::stop_daemon_blocking() in src-tauri/src/ollama_runtime/process.rs
    // Connects to: sysinfo::System::refresh_processes()
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    for process in sys.processes().values() {
        let pname = process.name().to_string_lossy().to_lowercase();
        if pname == "ollama" || pname == "ollama.exe" || pname == "ollama app" {
            if !process.kill_with(Signal::Term).unwrap_or(false) {
                let _ = process.kill();
            }
        }
    }
}
