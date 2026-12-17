// ============================================================================
// FILE SUMMARY: SQLite repository (`llm_repo.rs`) managing user-configured
// Cloud LLM providers (`llm_providers` table in app.db) — storing only OS
// Keychain / `.env` reference names (`key_ref`), never raw API keys, plus last
// connectivity test results.
// CONNECTIONS:
//   - Re-exported by: crates/storage/src/repo/mod.rs.
//   - Called by: src-tauri/src/commands/{models,settings,privacy}.rs and
//     src-tauri/src/orchestrator/engine.rs.
//   - Connects to: crates/storage/src/migrations/app/002_llm_providers.sql.
// ============================================================================

use crate::{StorageError, StoragePools};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderRow {
    pub id: String,
    pub name: String,
    pub kind: String, // "gemini" | "openai_compatible" | "anthropic"
    pub base_url: String,
    pub model_id: String,
    pub key_ref: String,
    pub enabled: bool,
    pub sort_order: i64,
    pub last_test_ok: Option<bool>,
    pub last_test_at: Option<i64>,
    pub last_test_message: String,
    pub created_at: i64,
}

fn map_provider_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<LlmProviderRow> {
    // map_provider_row() converts a SQLite `llm_providers` row into LlmProviderRow
    // Called from: list_llm_providers() and get_llm_provider() in this file
    // Connects to: LlmProviderRow consumed by commands/models.rs and orchestrator/engine.rs
    let test_ok_int: Option<i64> = r.get(8)?;
    Ok(LlmProviderRow {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: r.get(2)?,
        base_url: r.get(3)?,
        model_id: r.get(4)?,
        key_ref: r.get(5)?,
        enabled: r.get::<_, i64>(6)? != 0,
        sort_order: r.get(7)?,
        last_test_ok: test_ok_int.map(|v| v != 0),
        last_test_at: r.get(9)?,
        last_test_message: r.get(10)?,
        created_at: r.get(11)?,
    })
}

pub fn list_llm_providers(pools: &StoragePools) -> Result<Vec<LlmProviderRow>, StorageError> {
    // list_llm_providers() returns all configured Cloud LLM providers ordered by sort_order and creation time
    // Called from: src-tauri/src/commands/{models,privacy}.rs and src-tauri/src/orchestrator/engine.rs
    // Connects to: app.db table `llm_providers`
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, base_url, model_id, key_ref, enabled, sort_order,
                last_test_ok, last_test_at, last_test_message, created_at
         FROM llm_providers
         ORDER BY sort_order ASC, created_at ASC",
    )?;
    let rows = stmt.query_map([], map_provider_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_llm_provider(
    pools: &StoragePools,
    id: &str,
) -> Result<Option<LlmProviderRow>, StorageError> {
    // get_llm_provider() looks up a single Cloud LLM provider by primary key
    // Called from: src-tauri/src/commands/models.rs and src-tauri/src/orchestrator/engine.rs
    // Connects to: app.db table `llm_providers`
    let conn = pools.app.get()?;
    conn.query_row(
        "SELECT id, name, kind, base_url, model_id, key_ref, enabled, sort_order,
                last_test_ok, last_test_at, last_test_message, created_at
         FROM llm_providers WHERE id = ?1",
        params![id],
        map_provider_row,
    )
    .optional()
    .map_err(StorageError::from)
}

pub fn upsert_llm_provider(pools: &StoragePools, row: &LlmProviderRow) -> Result<(), StorageError> {
    // upsert_llm_provider() inserts or updates a Cloud LLM provider entry while preserving test diagnostics unless overwritten
    // Called from: src-tauri/src/commands/models.rs and default Gemini seeder
    // Connects to: app.db table `llm_providers`
    let conn = pools.app.get()?;
    conn.execute(
        "INSERT INTO llm_providers (
            id, name, kind, base_url, model_id, key_ref, enabled, sort_order,
            last_test_ok, last_test_at, last_test_message, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            kind = excluded.kind,
            base_url = excluded.base_url,
            model_id = excluded.model_id,
            key_ref = excluded.key_ref,
            enabled = excluded.enabled,
            sort_order = excluded.sort_order",
        params![
            row.id,
            row.name,
            row.kind,
            row.base_url,
            row.model_id,
            row.key_ref,
            i64::from(row.enabled),
            row.sort_order,
            row.last_test_ok.map(i64::from),
            row.last_test_at,
            row.last_test_message,
            row.created_at,
        ],
    )?;
    Ok(())
}

pub fn record_llm_test_result(
    pools: &StoragePools,
    id: &str,
    ok: bool,
    message: &str,
) -> Result<(), StorageError> {
    // record_llm_test_result() stores the latest health-check status, timestamp, and message for a Cloud LLM provider
    // Called from: test_llm_provider() in src-tauri/src/commands/models.rs
    // Connects to: app.db table `llm_providers`
    let conn = pools.app.get()?;
    conn.execute(
        "UPDATE llm_providers
         SET last_test_ok = ?1, last_test_at = ?2, last_test_message = ?3
         WHERE id = ?4",
        params![i64::from(ok), Utc::now().timestamp(), message, id],
    )?;
    Ok(())
}

pub fn delete_llm_provider(
    pools: &StoragePools,
    id: &str,
) -> Result<Option<LlmProviderRow>, StorageError> {
    // delete_llm_provider() removes a Cloud LLM provider and returns its former row so custom OS Keychain entries can be cleaned up
    // Called from: remove_llm_provider() in src-tauri/src/commands/models.rs
    // Connects to: app.db table `llm_providers`
    let existing = get_llm_provider(pools, id)?;
    if existing.is_some() {
        let conn = pools.app.get()?;
        conn.execute("DELETE FROM llm_providers WHERE id = ?1", params![id])?;
    }
    Ok(existing)
}
