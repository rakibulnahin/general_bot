// ============================================================================
// FILE SUMMARY: Resource caps, zip-bomb guards, and opened-handle filesystem
// identity verification closing symlink-swap TOCTOU inside extractor-worker.
// CONNECTIONS:
//   - Called by: crates/extractor-worker/src/{main,extractors}.rs.
//   - Enforces: §6.4-D (open-then-verify) and §6.5-C (5MB output, 2000 pages,
//     10k zip entries, 200MB uncompressed, 100:1 compression ratio).
// ============================================================================

use std::fs::File;

pub const MAX_OUTPUT_TEXT_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_PDF_PAGES: usize = 2_000;
pub const MAX_ZIP_ENTRIES: usize = 10_000;
pub const MAX_ZIP_UNCOMPRESSED_BYTES: u64 = 200 * 1024 * 1024;
pub const MAX_ZIP_COMPRESSION_RATIO: u64 = 100;

pub fn compute_handle_identity(file: &File) -> Result<String, String> {
    // compute_handle_identity(file) derives (volume, inode/file-index) from an ALREADY OPENED File handle
    // Called from: verify_handle_identity() in crates/extractor-worker/src/limits.rs
    // Connects to: Unix fstat st_dev:st_ino or Windows GetFileInformationByHandle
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

pub fn verify_handle_identity(file: &File, expected: Option<&str>) -> Result<(), String> {
    // verify_handle_identity() aborts extraction if the opened file handle differs from the indexed fs_identity
    // Called from: extract_file() in crates/extractor-worker/src/extractors.rs
    // Connects to: compute_handle_identity() in this file (defeats symlink-swap TOCTOU)
    if let Some(exp) = expected {
        let actual = compute_handle_identity(file)?;
        if actual != exp {
            return Err(format!(
                "TOCTOU filesystem identity mismatch: expected {exp}, got {actual}"
            ));
        }
    }
    Ok(())
}

pub fn check_zip_bomb_limits(
    entry_count: usize,
    compressed_size: u64,
    uncompressed_size: u64,
    cumulative_uncompressed: u64,
) -> Result<(), String> {
    // check_zip_bomb_limits() rejects archives exceeding entry count, total size, or 100:1 compression ratio
    // Called from: extract_docx and extract_pptx in crates/extractor-worker/src/extractors.rs
    // Connects to: §6.5-C sandboxed extraction limits
    if entry_count > MAX_ZIP_ENTRIES {
        return Err(format!("Archive exceeds {MAX_ZIP_ENTRIES} entries"));
    }
    if cumulative_uncompressed + uncompressed_size > MAX_ZIP_UNCOMPRESSED_BYTES {
        return Err("Archive exceeds 200 MB uncompressed limit".to_string());
    }
    if compressed_size > 0 && (uncompressed_size / compressed_size) > MAX_ZIP_COMPRESSION_RATIO {
        return Err("Archive entry exceeds 100:1 compression ratio (potential zip bomb)".to_string());
    }
    Ok(())
}
