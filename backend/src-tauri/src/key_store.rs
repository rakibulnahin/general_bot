// ============================================================================
// FILE SUMMARY: Secret Key Store (§6.3-F, §6.7-F) reading, writing, deleting,
// and middle-masking API keys in macOS Keychain / Windows Credential Manager,
// with a debug-only (`#[cfg(debug_assertions)]`) `.env` fallback that is
// compiled out of release builds. Raw keys are wrapped in `Zeroizing<String>`
// and NEVER cross IPC — only middle-masked previews (`AIza••••••••x9Qa`) do.
// CONNECTIONS:
//   - Called by: src-tauri/src/orchestrator/engine.rs and
//     src-tauri/src/commands/{models,settings,privacy,backup}.rs.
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
    pub masked: Option<String>,
}

pub fn mask_secret_middle(raw: &str) -> String {
    // mask_secret_middle() hides the middle portion of an API key so users can identify keys safely in the UI
    // Called from: get_key_status() in key_store.rs and build_provider_dtos() in commands/models.rs
    // Connects to: KeyStatusDto.masked and LlmProviderDto.key_masked
    let trimmed = raw.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    let n = chars.len();
    if n == 0 {
        return String::new();
    }
    if n <= 4 {
        return "••••".to_string();
    }
    if n <= 9 {
        let head: String = chars[..2].iter().collect();
        let tail: String = chars[n - 2..].iter().collect();
        return format!("{head}••••••{tail}");
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[n - 4..].iter().collect();
    format!("{head}••••••••{tail}")
}

pub fn save_secret_to_keychain(key_name: &str, secret_value: &str) -> Result<(), String> {
    // save_secret_to_keychain() stores a provider API key inside macOS Keychain or Windows Credential Manager
    // Called from: src-tauri/src/commands/{models,settings,backup}.rs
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

pub fn delete_secret_from_keychain(key_name: &str) {
    // delete_secret_from_keychain() deletes a stored credential from OS Keychain when a user removes an API key
    // Called from: src-tauri/src/commands/{models,settings}.rs
    // Connects to: keyring::Entry::delete_credential()
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, key_name) {
        let _ = entry.delete_credential();
    }
}

pub fn load_secret(key_name: &str) -> Option<(Zeroizing<String>, &'static str)> {
    // load_secret() resolves a secret from OS Keychain first, falling back to .env ONLY in debug_assertions builds
    // Called from: get_key_status(), commands/{models,settings,backup}.rs, and orchestrator/engine.rs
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
    // get_key_status() returns safe boolean, source, and middle-masked preview metadata without exposing full secrets
    // Called from: src-tauri/src/commands/{models,settings,privacy}.rs
    // Connects to: KeyStatusDto in frontend/src/shared/types/ipc.ts
    match load_secret(key_name) {
        Some((val, src)) => KeyStatusDto {
            has_key: true,
            source: src.to_string(),
            masked: Some(mask_secret_middle(val.as_str())),
        },
        None => KeyStatusDto {
            has_key: false,
            source: "none".to_string(),
            masked: None,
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
