// ============================================================================
// FILE SUMMARY: Advisory PII heads-up detector for user-typed web queries
// (§6.2.4) and path-hashing redactor for diagnostic logs (§6.3-F). Note: this
// module is strictly advisory; lane types are the hard security boundary.
// CONNECTIONS:
//   - Called by: src-tauri/src/orchestrator/lane_router.rs (typed query heads-up)
//     and src-tauri/src/commands/backup.rs (redacted diagnostics bundle).
// ============================================================================

use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

static EMAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b[a-z0-9._%+\-]+@[a-z0-9.\-]+\.[a-z]{2,}\b").unwrap()
});
static KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(AIza[0-9A-Za-z\-_]{35}|sk-[A-Za-z0-9]{20,}|ghp_[A-Za-z0-9]{36})\b").unwrap()
});
static PHONE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\+?[0-9][0-9\-() ]{7,}[0-9]").unwrap()
});

pub fn detect_advisory_pii_in_typed_query(typed_query: &str) -> Vec<&'static str> {
    // detect_advisory_pii_in_typed_query() warns the user when their own typed web query looks like PII/keys
    // Called from: src-tauri/src/orchestrator/lane_router.rs before sending a WebQuery
    // Connects to: QueryPreviewModal advisory banner in frontend/src/features/privacy/QueryPreviewModal.tsx
    let mut warnings = Vec::new();
    if EMAIL_RE.is_match(typed_query) {
        warnings.push("email address");
    }
    if KEY_RE.is_match(typed_query) {
        warnings.push("API key or secret token");
    }
    if PHONE_RE.is_match(typed_query) {
        warnings.push("phone number");
    }
    warnings
}

pub fn redact_path_for_log(raw_path: &str) -> String {
    // redact_path_for_log() hashes filesystem paths into `path#<8-hex>.<ext>` so logs never leak filenames (§6.3-F)
    // Called from: src-tauri/src/orchestrator/engine.rs and commands/backup.rs
    // Connects to: app.db `audit_events.payload_summary` and diagnostic log files
    let p = Path::new(raw_path);
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("dir");
    let short_hash = &blake3::hash(raw_path.as_bytes()).to_hex()[..8];
    format!("path#{short_hash}.{ext}")
}
