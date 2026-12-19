// ============================================================================
// FILE SUMMARY: Cross-platform (macOS & Windows) Ollama installation detector
// discovering either GeneralBot's private app-managed runtime or an existing
// system-wide Ollama binary without relying on terminal shell `$PATH`.
// CONNECTIONS:
//   - Called by: src-tauri/src/ollama_runtime/{mod,installer}.rs.
//   - Connects to: app_data_dir/runtime/ollama/ and standard OS application paths.
// ============================================================================

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOrigin {
    AppManaged,
    SystemExisting,
}

impl InstallOrigin {
    pub fn as_str(&self) -> &'static str {
        // InstallOrigin::as_str() serializes the installation origin for RuntimeControlSnapshotDto
        // Called from: OllamaRuntimeManager::snapshot() in src-tauri/src/ollama_runtime/mod.rs
        // Connects to: RuntimeControlSnapshotDto.install_source in frontend/src/shared/types/ipc.ts
        match self {
            Self::AppManaged => "app_managed",
            Self::SystemExisting => "system_existing",
        }
    }
}

pub fn managed_ollama_binary_path(app_data_dir: &Path) -> PathBuf {
    // managed_ollama_binary_path() returns the canonical path inside app_data_dir where 1-click setup installs Ollama
    // Called from: detect_ollama_binary() in detector.rs and install_managed_ollama() in installer.rs
    // Connects to: <app_data_dir>/runtime/ollama/...
    let root = app_data_dir.join("runtime").join("ollama");
    if cfg!(target_os = "macos") {
        root.join("Ollama.app")
            .join("Contents")
            .join("Resources")
            .join("ollama")
    } else if cfg!(windows) {
        root.join("ollama.exe")
    } else {
        root.join("bin").join("ollama")
    }
}

pub fn detect_ollama_binary(
    app_data_dir: &Path,
    saved_bin: Option<&str>,
) -> Option<(PathBuf, InstallOrigin)> {
    // detect_ollama_binary() locates a working `ollama` executable across app-managed and standard macOS/Windows paths
    // Called from: OllamaRuntimeManager in src-tauri/src/ollama_runtime/mod.rs
    // Connects to: managed_ollama_binary_path() and OS standard install locations
    let managed = managed_ollama_binary_path(app_data_dir);
    if managed.is_file() {
        return Some((managed, InstallOrigin::AppManaged));
    }

    if let Some(saved) = saved_bin.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(saved);
        if p.is_file() {
            let origin = if p.starts_with(app_data_dir) {
                InstallOrigin::AppManaged
            } else {
                InstallOrigin::SystemExisting
            };
            return Some((p, origin));
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from(
            "/Applications/Ollama.app/Contents/Resources/ollama",
        ));
        candidates.push(PathBuf::from("/opt/homebrew/bin/ollama"));
        candidates.push(PathBuf::from("/usr/local/bin/ollama"));
        if let Ok(home) = std::env::var("HOME") {
            candidates.push(
                PathBuf::from(&home)
                    .join("Applications/Ollama.app/Contents/Resources/ollama"),
            );
            candidates.push(PathBuf::from(&home).join(".ollama/bin/ollama"));
        }
    } else if cfg!(windows) {
        if let Ok(local_appdata) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(local_appdata)
                    .join("Programs")
                    .join("Ollama")
                    .join("ollama.exe"),
            );
        }
        candidates.push(PathBuf::from(r"C:\Program Files\Ollama\ollama.exe"));
    } else {
        candidates.push(PathBuf::from("/usr/local/bin/ollama"));
        candidates.push(PathBuf::from("/usr/bin/ollama"));
    }

    if let Ok(path_env) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        let bin_name = if cfg!(windows) { "ollama.exe" } else { "ollama" };
        for dir in path_env.split(sep).filter(|s| !s.trim().is_empty()) {
            candidates.push(PathBuf::from(dir).join(bin_name));
        }
    }

    for cand in candidates {
        if cand.is_file() {
            return Some((cand, InstallOrigin::SystemExisting));
        }
    }

    None
}
