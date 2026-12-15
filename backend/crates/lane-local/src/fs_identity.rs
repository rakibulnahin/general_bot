// ============================================================================
// FILE SUMMARY: Cross-platform filesystem identity `(volume, inode/file-index)`
// and volume ID discovery for hardlink-proof deny rules, rename detection, and
// open-then-verify TOCTOU protection (§6.4-B, §6.4-D).
// CONNECTIONS:
//   - Called by: crates/lane-local/src/{path_policy,indexer,tools}.rs and
//     src-tauri/src/commands/{permissions,window,indexer}.rs.
//   - Connects to: OS file metadata APIs (Unix st_dev/st_ino, Windows file index).
// ============================================================================

use std::fs::{self, File};
use std::path::Path;

pub fn file_identity_for_path(path: &Path) -> Option<String> {
    // file_identity_for_path() opens or stats a path to compute its stable (volume, inode/index) key
    // Called from: crates/lane-local/src/{path_policy,indexer}.rs and src-tauri/src/commands/permissions.rs
    // Connects to: file_identity_from_open_file() in this file
    let file = File::open(path).ok()?;
    file_identity_from_open_file(&file).ok()
}

pub fn file_identity_from_open_file(file: &File) -> Result<String, String> {
    // file_identity_from_open_file() reads (st_dev, st_ino) on Unix or (volume_serial, file_index) on Windows
    // Called from: file_identity_for_path() and open_and_verify_identity() in fs_identity.rs
    // Connects to: app.db `denied_identities` and index.db `indexed_files.fs_identity`
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        Ok(format!("unix:{}:{}", meta.dev(), meta.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        unsafe {
            let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            let ok = GetFileInformationByHandle(file.as_raw_handle() as _, &mut info);
            if ok == 0 {
                return Err("GetFileInformationByHandle failed".to_string());
            }
            let idx = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
            Ok(format!("win:{}:{}", info.dwVolumeSerialNumber, idx))
        }
    }
}

pub fn open_and_verify_identity(path: &Path, expected_identity: &str) -> Result<File, String> {
    // open_and_verify_identity() opens a file handle FIRST, then verifies its fs_identity matches (§6.4-D TOCTOU defense)
    // Called from: src-tauri/src/commands/window.rs (open_source) and crates/lane-local/src/tools.rs
    // Connects to: file_identity_from_open_file() in this file
    let file = File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
    let actual = file_identity_from_open_file(&file)?;
    if !expected_identity.is_empty() && actual != expected_identity {
        return Err(format!(
            "Symlink/hardlink TOCTOU blocked: expected identity {expected_identity}, got {actual}"
        ));
    }
    Ok(file)
}

pub fn volume_id_for_path(path: &Path) -> String {
    // volume_id_for_path() derives a stable volume identifier so unplugged drives mark availability='offline' (§6.5-F)
    // Called from: src-tauri/src/commands/indexer.rs when adding a watched folder
    // Connects to: index.db table `watched_folders.volume_id`
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(meta) = fs::metadata(path) {
            return format!("vol:{}", meta.dev());
        }
        "vol:default".to_string()
    }
    #[cfg(windows)]
    {
        if let Some(ident) = file_identity_for_path(path) {
            let mut parts = ident.split(':');
            let _ = parts.next();
            if let Some(serial) = parts.next() {
                return format!("vol:{serial}");
            }
        }
        "vol:default".to_string()
    }
}

pub fn collect_child_file_identities(folder: &Path, max_files: usize) -> Vec<String> {
    // collect_child_file_identities() collects fs_identity of files inside a globally denied folder (§6.4-B)
    // Called from: src-tauri/src/commands/permissions.rs and crates/lane-local/src/tools.rs
    // Connects to: app.db table `denied_identities` via storage::repo::rules_repo::upsert_path_rule
    let mut out = Vec::new();
    if !folder.is_dir() {
        return out;
    }
    for entry in ignore::WalkBuilder::new(folder)
        .hidden(false)
        .git_ignore(false)
        .build()
        .flatten()
    {
        if out.len() >= max_files {
            break;
        }
        let p = entry.path();
        if p.is_file() {
            if let Some(id) = file_identity_for_path(p) {
                out.push(id);
            }
        }
    }
    out
}
