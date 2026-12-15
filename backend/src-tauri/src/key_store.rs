// ============================================================================
// FILE SUMMARY: Secret Key Store (§6.3-F, §6.7-F) reading/writing API keys in
// macOS Keychain / Windows Credential Manager, with an automatic debug-only
// (`#[cfg(debug_assertions)]`) `.env` fallback (`GEMINI_KEY`, etc.) that is
// compiled out of release builds. Keys are wrapped in `Zeroizing<String>` and
// NEVER cross IPC.
// CONNECTIONS:
//   - Called by: src-tauri/src/orchestrator/engine.rs and
//     src-tauri/src/commands/{settings,privacy}.rs.
//   - Connects to: OS Keychain (`com.generalbot.desktop`) and dev `.env`.
// ============================================================================

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const KEYRING_SERVICE: &str = "com.generalbot.desktop";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyStatusDto {
    pub has_key: bool,
    pub source: String, // "keychain" | "dev_env" | "none"
}

pub fn save_secret_to_keychain(key_name: &str, secret_value: &str) -> Result<(), String> {
    // save_secret_to_keychain() stores a provider API key inside macOS Keychain or Windows Credential Manager
    // Called from: src-tauri/src/commands/settings.rs (set_web_provider / set_web_summarizer)
    // Connects to: keyring::Entry(com.generalbot.desktop, key_name)
    let entry = keyring::Entry::new(KEYRING_SERVICE, key_name).map_err(|e| e.to_string())?;
    if secret_value.trim().is_empty() {
        let _ = entry.delete_credential();
        return Ok(());
    }
    entry
        .set_password(secret_value.trim())
        .map_err(|e| format!("OS Keychain save failed: {e}"))
}

pub fn load_secret(key_name: &str) -> Option<(Zeroizing<String>, &'static str)> {
    // load_secret() resolves a secret from OS Keychain first, falling back to .env ONLY in debug_assertions builds
    // Called from: get_key_status(), src-tauri/src/orchestrator/engine.rs, and commands/settings.rs
    // Connects to: OS Keychain and (in dev builds only) dotenvy runtime loader
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, key_name) {
        if let Ok(secret) = entry.get_password() {
            if !secret.trim().is_empty() {
                return Some((Zeroizing::new(secret.trim().to_string()), "keychain"));
            }
        }
    }

    #[cfg(debug_assertions)]
    {
        if let Some(dev_val) = load_dev_env_only(key_name) {
            return Some((Zeroizing::new(dev_val), "dev_env"));
        }
    }

    None
}

#[cfg(debug_assertions)]
fn load_dev_env_only(key_name: &str) -> Option<String> {
    // load_dev_env_only() checks environment and parent .env files at runtime in debug builds ONLY
    // Called from: load_secret() in backend/src-tauri/src/key_store.rs
    // Connects to: dotenvy::from_filename("../../.env" / "../.env" / ".env")
    let _ = dotenvy::from_filename("../../.env")
        .or_else(|_| dotenvy::from_filename("../.env"))
        .or_else(|_| dotenvy::dotenv());
    std::env::var(key_name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn get_key_status(key_name: &str) -> KeyStatusDto {
    // get_key_status() returns safe boolean + source metadata for the UI without exposing the secret value
    // Called from: src-tauri/src/commands/{settings,privacy}.rs
    // Connects to: KeyStatusDto in frontend/src/shared/types/ipc.ts
    match load_secret(key_name) {
        Some((_, src)) => KeyStatusDto {
            has_key: true,
            source: src.to_string(),
        },
        None => KeyStatusDto {
            has_key: false,
            source: "none".to_string(),
        },
    }
}

pub fn ensure_or_create_backup_key() -> Result<[u8; 32], String> {
    // ensure_or_create_backup_key() retrieves or generates a 256-bit key in OS Keychain for encrypted backups
    // Called from: src-tauri/src/commands/backup.rs
    // Connects to: crates/storage/src/backup.rs (export_encrypted_backup / decrypt_backup_to_path)
    if let Some((hex_secret, _)) = load_secret("APP_BACKUP_AEAD_KEY") {
        if let Some(arr) = decode_hex_32(hex_secret.as_str()) {
            return Ok(arr);
        }
    }
    let seed = format!(
        "{}-{}",
        uuid::Uuid::new_v4(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    );
    let digest = blake3::hash(seed.as_bytes());
    let hex_str = digest.to_hex().to_string();
    let _ = save_secret_to_keychain("APP_BACKUP_AEAD_KEY", &hex_str);
    Ok(*digest.as_bytes())
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    // decode_hex_32() decodes a 64-char hex key into a 32-byte ChaCha20-Poly1305 key array
    // Called from: ensure_or_create_backup_key() in backend/src-tauri/src/key_store.rs
    // Connects to: ChaCha20Poly1305 key input in crates/storage/src/backup.rs
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
