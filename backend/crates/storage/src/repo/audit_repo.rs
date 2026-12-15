// ============================================================================
// FILE SUMMARY: Repository for per-chat audit_events, egress_log (implementing
// EgressSink), and message_feedback + Bayesian source_scores re-ranking weights.
// CONNECTIONS:
//   - Called by: crates/egress/src/lib.rs (via EgressSink),
//     src-tauri/src/commands/{memory_audit,privacy,feedback}.rs, and
//     crates/lane-local/src/hybrid_ranker.rs.
//   - Connects to: app.db tables `audit_events`, `egress_log`, `message_feedback`,
//     and `source_scores`.
// ============================================================================

use crate::{StorageError, StoragePools};
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEventRow {
    pub id: String,
    pub chat_id: String,
    pub message_id: Option<String>,
    pub event_type: String,
    pub actor: String,
    pub lane: String,
    pub payload_summary: String,
    pub guardrail_verdict: String,
    pub latency_ms: Option<i64>,
    pub created_at: i64,
}

pub fn record_audit_event(
    pools: &StoragePools,
    chat_id: &str,
    message_id: Option<&str>,
    event_type: &str,
    actor: &str,
    lane: &str,
    payload_summary: &str,
    guardrail_verdict: &str,
    latency_ms: Option<i64>,
) -> Result<(), StorageError> {
    // record_audit_event() appends a path-redacted transparency event to app.db for a chat turn
    // Called from: src-tauri/src/orchestrator/{engine,lane_router}.rs and commands/permissions.rs
    // Connects to: app.db table `audit_events`
    let conn = pools.app.get()?;
    conn.execute(
        "INSERT INTO audit_events (id, chat_id, message_id, event_type, actor, lane, payload_summary, guardrail_verdict, latency_ms, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            Uuid::new_v4().to_string(),
            chat_id,
            message_id,
            event_type,
            actor,
            lane,
            payload_summary,
            guardrail_verdict,
            latency_ms,
            Utc::now().timestamp()
        ],
    )?;
    Ok(())
}

pub fn list_chat_audit_events(pools: &StoragePools, chat_id: &str) -> Result<Vec<AuditEventRow>, StorageError> {
    // list_chat_audit_events() retrieves chronological tool, lane, and guardrail events for AuditLogDrawer.tsx
    // Called from: src-tauri/src/commands/memory_audit.rs
    // Connects to: app.db table `audit_events`
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare(
        "SELECT id, chat_id, message_id, event_type, actor, lane, payload_summary, guardrail_verdict, latency_ms, created_at
         FROM audit_events WHERE chat_id = ?1 ORDER BY created_at ASC",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| {
        Ok(AuditEventRow {
            id: r.get(0)?,
            chat_id: r.get(1)?,
            message_id: r.get(2)?,
            event_type: r.get(3)?,
            actor: r.get(4)?,
            lane: r.get(5)?,
            payload_summary: r.get(6)?,
            guardrail_verdict: r.get(7)?,
            latency_ms: r.get(8)?,
            created_at: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn purge_old_audit_events(pools: &StoragePools, retention_days: i64) -> Result<usize, StorageError> {
    // purge_old_audit_events() enforces the configurable 90-day audit retention policy on startup
    // Called from: src-tauri/src/lib.rs during startup maintenance
    // Connects to: app.db table `audit_events`
    let conn = pools.app.get()?;
    let cutoff = Utc::now().timestamp() - (retention_days.max(1) * 86_400);
    let deleted = conn.execute("DELETE FROM audit_events WHERE created_at < ?1", params![cutoff])?;
    Ok(deleted)
}
