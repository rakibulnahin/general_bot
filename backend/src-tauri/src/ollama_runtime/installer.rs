// ============================================================================
// FILE SUMMARY: One-click user-space Ollama installer (`installer.rs`) that
// downloads the official macOS/Windows Ollama archive through `EgressClient`
// (`EgressPurpose::ModelDownload`, streaming real byte-level progress `%`) and
// extracts it into `<app_data_dir>/runtime/ollama/` without needing admin/sudo.
// CONNECTIONS:
//   - Called by: OllamaRuntimeManager::install_one_click() in ollama_runtime/mod.rs.
//   - Calls: EgressClient::download_release_artifact() in crates/egress/src/lib.rs
//     and managed_ollama_binary_path() in ollama_runtime/detector.rs.
// ============================================================================

use crate::error::AppError;
use crate::ollama_runtime::detector::managed_ollama_binary_path;
use crate::ollama_runtime::OllamaSetupProgressEvent;
use egress::EgressClient;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_INSTALLER_ARCHIVE_BYTES: u64 = 450 * 1024 * 1024; // 450 MB safety cap

fn official_ollama_archive_url() -> Result<&'static str, AppError> {
    // official_ollama_archive_url() returns the official HTTPS archive URL for macOS or Windows
    // Called from: install_managed_ollama() in src-tauri/src/ollama_runtime/installer.rs
    // Connects to: EgressClient::download_release_artifact() allow-listed hosts
    if cfg!(target_os = "macos") {
        Ok("https://ollama.com/download/Ollama-darwin.zip")
    } else if cfg!(windows) {
        Ok("https://github.com/ollama/ollama/releases/latest/download/ollama-windows-amd64.zip")
    } else {
        Err(AppError::Validation(
            "One-click Ollama archive setup supports macOS and Windows.".to_string(),
        ))
    }
}

pub async fn install_managed_ollama(
    egress: &EgressClient,
    app_data_dir: &Path,
    cancelled: &AtomicBool,
    mut on_progress: impl FnMut(OllamaSetupProgressEvent) + Send,
) -> Result<PathBuf, AppError> {
    // install_managed_ollama() downloads and extracts Ollama into app_data_dir/runtime/ollama with live progress
    // Called from: OllamaRuntimeManager::install_one_click() in src-tauri/src/ollama_runtime/mod.rs
    // Connects to: EgressClient::download_release_artifact() and extract_archive_cross_platform()
    let url = official_ollama_archive_url()?;
    let cache_dir = app_data_dir.join("runtime").join("cache");
    let dest_dir = app_data_dir.join("runtime").join("ollama");
    let archive_path = cache_dir.join("ollama_runtime_bundle.zip");

    fs::create_dir_all(&cache_dir)
        .map_err(|e| AppError::Internal(format!("Failed to prepare runtime cache dir: {e}")))?;

    on_progress(OllamaSetupProgressEvent {
        stage: "downloading_ollama".to_string(),
        message: "Downloading official Ollama runtime...".to_string(),
        completed_bytes: 0,
        total_bytes: 0,
        percent: 1.0,
    });

    let mut last_reported_pct: f32 = 0.0;
    egress
        .download_release_artifact(
            url,
            &archive_path,
            MAX_INSTALLER_ARCHIVE_BYTES,
            cancelled,
            |done, total| {
                let raw_pct = if total > 0 {
                    ((done as f64 / total as f64) * 86.0).clamp(1.0, 86.0) as f32
                } else {
                    40.0
                };
                if (raw_pct - last_reported_pct).abs() >= 1.0 || done == total {
                    last_reported_pct = raw_pct;
                    let mb_done = (done as f64) / (1024.0 * 1024.0);
                    let msg = if total > 0 {
                        let mb_tot = (total as f64) / (1024.0 * 1024.0);
                        format!("Downloading Ollama runtime ({mb_done:.1} / {mb_tot:.1} MB)...")
                    } else {
                        format!("Downloading Ollama runtime ({mb_done:.1} MB)...")
                    };
                    on_progress(OllamaSetupProgressEvent {
                        stage: "downloading_ollama".to_string(),
                        message: msg,
                        completed_bytes: done,
                        total_bytes: total,
                        percent: raw_pct,
                    });
                }
            },
        )
        .await?;

    if cancelled.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&archive_path);
        return Err(AppError::Blocked("Installation cancelled".to_string()));
    }

    on_progress(OllamaSetupProgressEvent {
        stage: "extracting_ollama".to_string(),
        message: "Extracting Ollama runtime into GeneralBot workspace...".to_string(),
        completed_bytes: 0,
        total_bytes: 0,
        percent: 90.0,
    });

    if dest_dir.exists() {
        let _ = fs::remove_dir_all(&dest_dir);
    }
    fs::create_dir_all(&dest_dir)
        .map_err(|e| AppError::Internal(format!("Failed to create runtime folder: {e}")))?;

    let archive_clone = archive_path.clone();
    let dest_clone = dest_dir.clone();
    tokio::task::spawn_blocking(move || extract_archive_cross_platform(&archive_clone, &dest_clone))
        .await
        .map_err(|e| AppError::Internal(format!("Extraction worker failed: {e}")))??;

    let _ = fs::remove_file(&archive_path);

    let bin_path = managed_ollama_binary_path(app_data_dir);
    if !bin_path.is_file() {
        return Err(AppError::Internal(format!(
            "Extracted archive did not contain expected binary at {}",
            bin_path.display()
        )));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(&bin_path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            let _ = fs::set_permissions(&bin_path, perms);
        }
    }

    Ok(bin_path)
}

fn extract_archive_cross_platform(archive_zip: &Path, dest_dir: &Path) -> Result<(), AppError> {
    // extract_archive_cross_platform() extracts the downloaded .zip preserving Mach-O bundles on macOS and .exe/DLLs on Windows
    // Called from: install_managed_ollama() in src-tauri/src/ollama_runtime/installer.rs
    // Connects to: /usr/bin/ditto on macOS and built-in tar.exe / Expand-Archive on Windows
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("/usr/bin/ditto")
            .arg("-x")
            .arg("-k")
            .arg(archive_zip)
            .arg(dest_dir)
            .status()
            .map_err(|e| AppError::Internal(format!("Failed to invoke /usr/bin/ditto: {e}")))?;
        if !status.success() {
            return Err(AppError::Internal(
                "macOS archive extraction failed via ditto".to_string(),
            ));
        }
        Ok(())
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let status = Command::new("tar.exe")
            .arg("-xf")
            .arg(archive_zip)
            .arg("-C")
            .arg(dest_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        if let Ok(st) = status {
            if st.success() {
                return Ok(());
            }
        }
        let ps_cmd = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            archive_zip.display(),
            dest_dir.display()
        );
        let ps_status = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| AppError::Internal(format!("Windows archive extraction failed: {e}")))?;
        if !ps_status.success() {
            return Err(AppError::Internal(
                "Expand-Archive returned non-zero status".to_string(),
            ));
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let status = Command::new("unzip")
            .arg("-q")
            .arg(archive_zip)
            .arg("-d")
            .arg(dest_dir)
            .status()
            .map_err(|e| AppError::Internal(format!("Failed to invoke unzip: {e}")))?;
        if !status.success() {
            return Err(AppError::Internal("Archive extraction failed".to_string()));
        }
        Ok(())
    }
}
