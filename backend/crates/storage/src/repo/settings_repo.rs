// ============================================================================
// FILE SUMMARY: Key-value settings & Web-lane MCP server configuration
// repository operating on app.db (`app_settings` and `mcp_servers` tables).
// CONNECTIONS:
//   - Called by: src-tauri/src/commands/{settings,privacy,onboarding}.rs and
//     src-tauri/src/orchestrator/{engine,lane_router}.rs.
//   - Connects to: crates/storage/src/migrations/app/001_init.sql (`app_settings`, `mcp_servers`).
// ============================================================================

use crate::{StorageError, StoragePools};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerRow {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub command_or_url: String,
    pub args: Vec<String>,
    pub env_keys: Vec<String>,
    pub trust_ack_at: Option<i64>,
    pub enabled: bool,
    pub created_at: i64,
}

pub fn get_setting_string(pools: &StoragePools, key: &str) -> Result<Option<String>, StorageError> {
    // get_setting_string() reads a JSON-encoded string value from app.db app_settings
    // Called from: src-tauri/src/commands/{settings,privacy,onboarding}.rs and lane_router.rs
    // Connects to: app.db table `app_settings`
    let conn = pools.app.get()?;
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw.and_then(|j| serde_json::from_str::<String>(&j).ok().or(Some(j))))
}

pub fn set_setting_string(pools: &StoragePools, key: &str, value: &str) -> Result<(), StorageError> {
    // set_setting_string() upserts a JSON-serialized string setting in app.db app_settings
    // Called from: src-tauri/src/commands/{settings,privacy,onboarding}.rs
    // Connects to: app.db table `app_settings`
    let conn = pools.app.get()?;
    let json_val = serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\""));
    conn.execute(
        "INSERT INTO app_settings (key, value_json, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        params![key, json_val, Utc::now().timestamp()],
    )?;
    Ok(())
}

pub fn list_mcp_servers(pools: &StoragePools) -> Result<Vec<McpServerRow>, StorageError> {
    // list_mcp_servers() fetches all configured Web-lane MCP servers from app.db
    // Called from: src-tauri/src/commands/settings.rs and src-tauri/src/orchestrator/engine.rs
    // Connects to: app.db table `mcp_servers`
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare(
        "SELECT id, name, transport, command_or_url, args_json, env_keys_json, trust_ack_at, enabled, created_at
         FROM mcp_servers ORDER BY created_at ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let args_str: String = r.get(4)?;
        let env_str: String = r.get(5)?;
        Ok(McpServerRow {
            id: r.get(0)?,
            name: r.get(1)?,
            transport: r.get(2)?,
            command_or_url: r.get(3)?,
            args: serde_json::from_str(&args_str).unwrap_or_default(),
            env_keys: serde_json::from_str(&env_str).unwrap_or_default(),
            trust_ack_at: r.get(6)?,
            enabled: r.get::<_, i64>(7)? != 0,
            created_at: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn upsert_mcp_server(pools: &StoragePools, srv: &McpServerRow) -> Result<(), StorageError> {
    // upsert_mcp_server() persists a Web-lane-only MCP server config into app.db
    // Called from: src-tauri/src/commands/settings.rs (after MCP Trust Modal approval for stdio)
    // Connects to: app.db table `mcp_servers` (CHECK lane = 'web')
    let conn = pools.app.get()?;
    let args_json = serde_json::to_string(&srv.args).unwrap_or_else(|_| "[]".to_string());
    let env_json = serde_json::to_string(&srv.env_keys).unwrap_or_else(|_| "[]".to_string());
    conn.execute(
        "INSERT INTO mcp_servers (id, name, transport, command_or_url, args_json, env_keys_json, lane, trust_ack_at, enabled, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'web', ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            transport = excluded.transport,
            command_or_url = excluded.command_or_url,
            args_json = excluded.args_json,
            env_keys_json = excluded.env_keys_json,
            trust_ack_at = excluded.trust_ack_at,
            enabled = excluded.enabled",
        params![
            srv.id,
            srv.name,
            srv.transport,
            srv.command_or_url,
            args_json,
            env_json,
            srv.trust_ack_at,
            i64::from(srv.enabled),
            srv.created_at
        ],
    )?;
    Ok(())
}

pub fn remove_mcp_server(pools: &StoragePools, id: &str) -> Result<(), StorageError> {
    // remove_mcp_server() deletes a configured MCP server from app.db
    // Called from: src-tauri/src/commands/settings.rs
    // Connects to: app.db table `mcp_servers`
    let conn = pools.app.get()?;
    conn.execute("DELETE FROM mcp_servers WHERE id = ?1", params![id])?;
    Ok(())
}
