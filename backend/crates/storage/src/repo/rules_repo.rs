// ============================================================================
// FILE SUMMARY: Repository for Global and Per-Chat path guardrail rules and
// hardlink `denied_identities` stored in app.db.
// CONNECTIONS:
//   - Called by: crates/lane-local/src/path_policy.rs (RuleCache refresh),
//     crates/lane-local/src/tools.rs (`set_path_guardrail`), and
//     src-tauri/src/commands/permissions.rs.
//   - Connects to: app.db tables `path_rules` and `denied_identities`.
// ============================================================================

use crate::{StorageError, StoragePools};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathRuleRow {
    pub id: String,
    pub scope: String,
    pub chat_id: Option<String>,
    pub target_path: String,
    pub path_key: String,
    pub target_kind: String,
    pub policy: String,
    pub fs_identity: Option<String>,
    pub pending_path: bool,
    pub source: String,
    pub created_at: i64,
}

pub fn list_all_rules_and_identities(
    pools: &StoragePools,
) -> Result<(Vec<PathRuleRow>, Vec<String>), StorageError> {
    // list_all_rules_and_identities() loads all path_rules and denied_identities into memory for RuleCache
    // Called from: crates/lane-local/src/path_policy.rs and src-tauri/src/lib.rs
    // Connects to: app.db tables `path_rules` and `denied_identities`
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare(
        "SELECT id, scope, chat_id, target_path, path_key, target_kind, policy, fs_identity, pending_path, source, created_at
         FROM path_rules ORDER BY created_at DESC",
    )?;
    let rules = stmt
        .query_map([], map_rule_row)?
        .collect::<Result<Vec<_>, _>>()?;

    let mut id_stmt = conn.prepare("SELECT DISTINCT fs_identity FROM denied_identities")?;
    let idents = id_stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;

    Ok((rules, idents))
}

pub fn list_rules_for_ui(
    pools: &StoragePools,
    chat_id: Option<&str>,
) -> Result<Vec<PathRuleRow>, StorageError> {
    // list_rules_for_ui() returns all Global rules plus optional Per-Chat rules for GuardrailsManager.tsx
    // Called from: src-tauri/src/commands/permissions.rs (list_path_rules command)
    // Connects to: app.db table `path_rules`
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare(
        "SELECT id, scope, chat_id, target_path, path_key, target_kind, policy, fs_identity, pending_path, source, created_at
         FROM path_rules
         WHERE scope = 'global' OR (?1 IS NOT NULL AND chat_id = ?1)
         ORDER BY scope ASC, created_at DESC",
    )?;
    let rows = stmt.query_map(params![chat_id], map_rule_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn map_rule_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PathRuleRow> {
    // map_rule_row() converts a `path_rules` SQLite row into PathRuleRow
    // Called from: list_all_rules_and_identities, list_rules_for_ui, and get_rule_by_id in rules_repo.rs
    // Connects to: PathRuleRow IPC DTO and RuleCache
    Ok(PathRuleRow {
        id: r.get(0)?,
        scope: r.get(1)?,
        chat_id: r.get(2)?,
        target_path: r.get(3)?,
        path_key: r.get(4)?,
        target_kind: r.get(5)?,
        policy: r.get(6)?,
        fs_identity: r.get(7)?,
        pending_path: r.get::<_, i64>(8)? != 0,
        source: r.get(9)?,
        created_at: r.get(10)?,
    })
}

pub fn upsert_path_rule(
    pools: &StoragePools,
    scope: &str,
    chat_id: Option<&str>,
    target_path: &str,
    path_key: &str,
    target_kind: &str,
    policy: &str,
    fs_identity: Option<&str>,
    pending_path: bool,
    source: &str,
    child_identities: &[String],
) -> Result<PathRuleRow, StorageError> {
    // upsert_path_rule() commits a Global or Per-Chat rule and its denied hardlink identities to app.db first (§6.4-E)
    // Called from: src-tauri/src/commands/permissions.rs and crates/lane-local/src/tools.rs
    // Connects to: app.db tables `path_rules` and `denied_identities`
    let mut conn = pools.app.get()?;
    let tx = conn.transaction()?;
    let effective_chat = if scope == "global" { None } else { chat_id };

    let existing_id: Option<String> = tx
        .query_row(
            "SELECT id FROM path_rules WHERE scope = ?1 AND IFNULL(chat_id, '') = IFNULL(?2, '') AND path_key = ?3",
            params![scope, effective_chat, path_key],
            |r| r.get(0),
        )
        .optional()?;

    let id = existing_id.unwrap_or_else(|| Uuid::new_v4().to_string());
    let now = Utc::now().timestamp();

    tx.execute(
        "INSERT INTO path_rules (id, scope, chat_id, target_path, path_key, target_kind, policy, fs_identity, pending_path, source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
            target_path = excluded.target_path,
            target_kind = excluded.target_kind,
            policy = excluded.policy,
            fs_identity = excluded.fs_identity,
            pending_path = excluded.pending_path",
        params![
            id,
            scope,
            effective_chat,
            target_path,
            path_key,
            target_kind,
            policy,
            fs_identity,
            i64::from(pending_path),
            source,
            now
        ],
    )?;

    tx.execute("DELETE FROM denied_identities WHERE rule_id = ?1", params![id])?;
    if scope == "global" && policy == "deny" {
        if let Some(fid) = fs_identity {
            tx.execute(
                "INSERT OR IGNORE INTO denied_identities (fs_identity, rule_id) VALUES (?1, ?2)",
                params![fid, id],
            )?;
        }
        for cid in child_identities {
            tx.execute(
                "INSERT OR IGNORE INTO denied_identities (fs_identity, rule_id) VALUES (?1, ?2)",
                params![cid, id],
            )?;
        }
    }

    tx.commit()?;
    Ok(PathRuleRow {
        id,
        scope: scope.to_string(),
        chat_id: effective_chat.map(str::to_string),
        target_path: target_path.to_string(),
        path_key: path_key.to_string(),
        target_kind: target_kind.to_string(),
        policy: policy.to_string(),
        fs_identity: fs_identity.map(str::to_string),
        pending_path,
        source: source.to_string(),
        created_at: now,
    })
}

pub fn promote_rule_to_global(pools: &StoragePools, rule_id: &str) -> Result<PathRuleRow, StorageError> {
    // promote_rule_to_global() upgrades a Per-Chat path rule into a persistent Global rule
    // Called from: src-tauri/src/commands/permissions.rs (promote_path_rule command)
    // Connects to: app.db table `path_rules`
    let conn = pools.app.get()?;
    conn.execute(
        "UPDATE path_rules SET scope = 'global', chat_id = NULL WHERE id = ?1",
        params![rule_id],
    )?;
    conn.query_row(
        "SELECT id, scope, chat_id, target_path, path_key, target_kind, policy, fs_identity, pending_path, source, created_at
         FROM path_rules WHERE id = ?1",
        params![rule_id],
        map_rule_row,
    )
    .optional()?
    .ok_or_else(|| StorageError::NotFound(format!("Rule {rule_id}")))
}

pub fn remove_path_rule(pools: &StoragePools, rule_id: &str) -> Result<Option<PathRuleRow>, StorageError> {
    // remove_path_rule() deletes a rule by ID (cascading denied_identities) and returns the removed row
    // Called from: src-tauri/src/commands/permissions.rs (remove_path_rule command)
    // Connects to: app.db tables `path_rules` and `denied_identities`
    let conn = pools.app.get()?;
    let existing = conn
        .query_row(
            "SELECT id, scope, chat_id, target_path, path_key, target_kind, policy, fs_identity, pending_path, source, created_at
             FROM path_rules WHERE id = ?1",
            params![rule_id],
            map_rule_row,
        )
        .optional()?;
    conn.execute("DELETE FROM path_rules WHERE id = ?1", params![rule_id])?;
    Ok(existing)
}
