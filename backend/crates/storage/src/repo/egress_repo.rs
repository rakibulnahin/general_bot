// ============================================================================
// FILE SUMMARY: Outbound network transparency repository implementing
// `privacy_types::egress_sink::EgressSink` against app.db `egress_log`.
// CONNECTIONS:
//   - Implements: crates/privacy-types/src/egress_sink.rs (`EgressSink`).
//   - Called by: crates/egress/src/lib.rs on every network call and
//     src-tauri/src/commands/privacy.rs (Privacy Dashboard egress log viewer).
// ============================================================================

use crate::{StorageError, StoragePools};
use async_trait::async_trait;
use privacy_types::egress_sink::{EgressRecord, EgressSink};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EgressEntryDto {
    pub id: String,
    pub chat_id: Option<String>,
    pub purpose: String,
    pub host: String,
    pub method: String,
    pub bytes_out: i64,
    pub bytes_in: i64,
    pub query_text: Option<String>,
    pub status_code: Option<i64>,
    pub created_at: i64,
}

pub struct SqliteEgressSink {
    pools: StoragePools,
}

impl SqliteEgressSink {
    pub fn new(pools: StoragePools) -> Self {
        // SqliteEgressSink::new() binds EgressClient logging to app.db
        // Called from: src-tauri/src/state.rs when constructing EgressClient
        // Connects to: app.db table `egress_log`
        Self { pools }
    }
}

#[async_trait]
impl EgressSink for SqliteEgressSink {
    async fn record_egress(&self, entry: EgressRecord) {
        // SqliteEgressSink::record_egress() persists host, bytes, purpose, and literal query_text to app.db
        // Called from: EgressClient::log_call() in crates/egress/src/lib.rs
        // Connects to: app.db table `egress_log`
        if let Ok(conn) = self.pools.app.get() {
            let _ = conn.execute(
                "INSERT INTO egress_log (id, chat_id, purpose, host, method, bytes_out, bytes_in, query_text, status_code, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    entry.id,
                    entry.chat_id,
                    entry.purpose.as_db_str(),
                    entry.host,
                    entry.method,
                    entry.bytes_out as i64,
                    entry.bytes_in as i64,
                    entry.query_text,
                    entry.status_code.map(i64::from),
                    entry.created_at
                ],
            );
        }
    }
}

pub fn list_egress_entries(pools: &StoragePools, limit: usize) -> Result<Vec<EgressEntryDto>, StorageError> {
    // list_egress_entries() fetches recent outbound network entries for EgressLog.tsx in Privacy Dashboard
    // Called from: src-tauri/src/commands/privacy.rs
    // Connects to: app.db table `egress_log`
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare(
        "SELECT id, chat_id, purpose, host, method, bytes_out, bytes_in, query_text, status_code, created_at
         FROM egress_log ORDER BY created_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |r| {
        Ok(EgressEntryDto {
            id: r.get(0)?,
            chat_id: r.get(1)?,
            purpose: r.get(2)?,
            host: r.get(3)?,
            method: r.get(4)?,
            bytes_out: r.get(5)?,
            bytes_in: r.get(6)?,
            query_text: r.get(7)?,
            status_code: r.get(8)?,
            created_at: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn clear_egress_entries(pools: &StoragePools) -> Result<(), StorageError> {
    // clear_egress_entries() clears user-visible egress history and truncates WAL
    // Called from: src-tauri/src/commands/privacy.rs (clear_egress_log command)
    // Connects to: app.db table `egress_log`
    let conn = pools.app.get()?;
    conn.execute("DELETE FROM egress_log", [])?;
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    Ok(())
}
