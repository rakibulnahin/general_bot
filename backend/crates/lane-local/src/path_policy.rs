// ============================================================================
// FILE SUMMARY: Cross-platform Path Policy Engine (§6.4) implementing `dunce`
// canonicalization, Unicode NFC + `caseless` default case folding, hardlink
// identity checks, and Global-floor + Longest-Key Stricter-Wins precedence.
// CONNECTIONS:
//   - Uses: crates/lane-local/src/fs_identity.rs and crates/storage/src/repo/rules_repo.rs.
//   - Called by: crates/lane-local/src/{indexer,hybrid_ranker,tools}.rs and
//     src-tauri/src/commands/{permissions,window,onboarding}.rs.
// ============================================================================

use crate::fs_identity::file_identity_for_path;
use arc_swap::ArcSwap;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use storage::repo::rules_repo::{list_all_rules_and_identities, PathRuleRow};
use storage::{StorageError, StoragePools};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathVerdict {
    Allow,
    Ask { rule_id: String, target_path: String },
    Deny,
}

#[derive(Debug, Clone)]
pub struct NormalizedPathInfo {
    pub display_path: String,
    pub path_key: String,
    pub target_kind: String,
    pub fs_identity: Option<String>,
    pub pending_path: bool,
}

#[derive(Debug, Default, Clone)]
pub struct RuleCache {
    rules: Vec<PathRuleRow>,
    denied_identities: HashSet<String>,
}

pub type SharedRuleCache = Arc<ArcSwap<RuleCache>>;

pub fn expand_and_normalize_path(raw_input: &str) -> NormalizedPathInfo {
    // expand_and_normalize_path() expands '~', canonicalizes symlinks/junctions via dunce, and builds NFC+caseless path_key
    // Called from: RuleCache::evaluate_path, crates/lane-local/src/{indexer,tools}.rs, src-tauri/src/commands/permissions.rs
    // Connects to: dunce::canonicalize, unicode_normalization::UnicodeNormalization, and caseless::default_case_fold_str
    let trimmed = raw_input.trim();
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));

    let expanded = if let Some(stripped) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        home.join(stripped)
    } else if trimmed == "~" {
        home
    } else {
        let candidate = PathBuf::from(trimmed);
        if candidate.is_absolute() {
            candidate
        } else {
            home.join(candidate)
        }
    };

    let (resolved, pending_path) = match dunce::canonicalize(&expanded) {
        Ok(canon) => (canon, false),
        Err(_) => (lexical_clean(&expanded), true),
    };

    let target_kind = if resolved.is_dir()
        || trimmed.ends_with('/')
        || trimmed.ends_with('\\')
        || resolved.extension().is_none()
    {
        "folder".to_string()
    } else {
        "file".to_string()
    };

    let display_path = resolved.to_string_lossy().to_string();
    let path_key = to_canonical_path_key(&display_path);
    let fs_identity = if !pending_path && target_kind == "file" {
        file_identity_for_path(&resolved)
    } else {
        None
    };

    NormalizedPathInfo {
        display_path,
        path_key,
        target_kind,
        fs_identity,
        pending_path,
    }
}

pub fn to_canonical_path_key(path_str: &str) -> String {
    // to_canonical_path_key() applies slash normalization, NFC normalization, and Unicode default case folding (§6.4-A)
    // Called from: expand_and_normalize_path() and crates/lane-local/src/indexer.rs
    // Connects to: app.db `path_rules.path_key` and index.db `indexed_files.path_key`
    let unified_slashes = path_str.replace('\\', "/");
    let trimmed = unified_slashes.trim_end_matches('/');
    let nfc: String = trimmed.nfc().collect();
    caseless::default_case_fold_str(&nfc)
}

fn lexical_clean(path: &Path) -> PathBuf {
    // lexical_clean() resolves '.' and '..' lexically when a guarded target path does not yet exist on disk
    // Called from: expand_and_normalize_path() in crates/lane-local/src/path_policy.rs
    // Connects to: path_rules.pending_path = 1 handling
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

impl RuleCache {
    pub fn load_from_db(pools: &StoragePools) -> Result<Self, StorageError> {
        // RuleCache::load_from_db() fetches all rules and denied hardlink identities from app.db
        // Called from: refresh_rule_cache() in crates/lane-local/src/path_policy.rs
        // Connects to: storage::repo::rules_repo::list_all_rules_and_identities()
        let (rules, idents) = list_all_rules_and_identities(pools)?;
        Ok(Self {
            rules,
            denied_identities: idents.into_iter().collect(),
        })
    }

    pub fn evaluate_key_and_identity(
        &self,
        candidate_key: &str,
        candidate_identity: Option<&str>,
        active_chat_id: Option<&str>,
    ) -> PathVerdict {
        // RuleCache::evaluate_key_and_identity() enforces Global Hard Floor + Longest-Key Stricter-Wins (§6.4-C)
        // Called from: evaluate_disk_path(), crates/lane-local/src/{indexer,hybrid_ranker,tools}.rs
        // Connects to: PathVerdict returned to indexer, hybrid ranker, and open_source
        if let Some(ident) = candidate_identity {
            if self.denied_identities.contains(ident) {
                return PathVerdict::Deny;
            }
        }

        let mut matches: Vec<&PathRuleRow> = Vec::new();
        for rule in &self.rules {
            let in_scope = rule.scope == "global"
                || (rule.scope == "chat"
                    && active_chat_id.is_some()
                    && rule.chat_id.as_deref() == active_chat_id);
            if !in_scope {
                continue;
            }

            let ident_match = match (candidate_identity, rule.fs_identity.as_deref()) {
                (Some(a), Some(b)) if !a.is_empty() => a == b,
                _ => false,
            };

            let key_match = if rule.target_kind == "file" {
                candidate_key == rule.path_key
                    || rule.path_key.starts_with(&format!("{candidate_key}/"))
            } else {
                candidate_key == rule.path_key
                    || candidate_key.starts_with(&format!("{}/", rule.path_key))
            };

            if ident_match || key_match {
                if rule.scope == "global" && rule.policy == "deny" {
                    return PathVerdict::Deny;
                }
                matches.push(rule);
            }
        }

        if matches.is_empty() {
            return PathVerdict::Allow;
        }

        matches.sort_by(|a, b| {
            b.path_key
                .len()
                .cmp(&a.path_key.len())
                .then_with(|| policy_rank(&b.policy).cmp(&policy_rank(&a.policy)))
        });

        let winner = matches[0];
        if winner.policy == "deny" {
            PathVerdict::Deny
        } else {
            PathVerdict::Ask {
                rule_id: winner.id.clone(),
                target_path: winner.target_path.clone(),
            }
        }
    }

    pub fn evaluate_disk_path(&self, path: &Path, active_chat_id: Option<&str>) -> PathVerdict {
        // RuleCache::evaluate_disk_path() canonicalizes a live disk path and checks both path_key and fs_identity
        // Called from: crates/lane-local/src/indexer.rs and src-tauri/src/commands/window.rs
        // Connects to: expand_and_normalize_path() and evaluate_key_and_identity() in this file
        let norm = expand_and_normalize_path(&path.to_string_lossy());
        self.evaluate_key_and_identity(&norm.path_key, norm.fs_identity.as_deref(), active_chat_id)
    }
}

fn policy_rank(policy: &str) -> u8 {
    // policy_rank() orders stricter policies higher (deny = 2 > ask = 1 > allow = 0)
    // Called from: RuleCache::evaluate_key_and_identity() in path_policy.rs
    // Connects to: tie-breaking rule in §6.4-C
    match policy {
        "deny" => 2,
        "ask" => 1,
        _ => 0,
    }
}

pub fn refresh_rule_cache(cache: &SharedRuleCache, pools: &StoragePools) -> Result<(), StorageError> {
    // refresh_rule_cache() atomically hot-swaps the in-memory RuleCache after any rule mutation
    // Called from: src-tauri/src/commands/permissions.rs, crates/lane-local/src/tools.rs, src-tauri/src/lib.rs
    // Connects to: RuleCache::load_from_db() and ArcSwap::store()
    let fresh = RuleCache::load_from_db(pools)?;
    cache.store(Arc::new(fresh));
    Ok(())
}

pub fn suggested_sensitive_default_denies() -> Vec<String> {
    // suggested_sensitive_default_denies() returns pre-filled sensitive credential paths for Onboarding (§6.5-A)
    // Called from: src-tauri/src/commands/onboarding.rs
    // Connects to: OnboardingWizard.tsx default deny checklist
    vec![
        "~/.ssh".to_string(),
        "~/.aws".to_string(),
        "~/.gnupg".to_string(),
        "~/.kube".to_string(),
    ]
}
