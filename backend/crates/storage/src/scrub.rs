// ============================================================================
// FILE SUMMARY: Retroactive scrub engine (§6.2.7) purging index.db chunks/vectors
// and scrubbing derived messages, citations, memories, and local summaries in
// app.db whenever a file/folder is denied or forgotten.
// CONNECTIONS:
//   - Called by: src-tauri/src/commands/permissions.rs (when a deny rule is added),
//     src-tauri/src/commands/indexer.rs (when a folder is removed), and
//     src-tauri/src/lib.rs (startup idempotent reconciliation step 6).
//   - Mutates: index.db (`indexed_files` -> cascades to chunks/FTS/vectors) and
//     app.db (`message_sources`, `messages`, `chat_memories`, `chats`, `audit_events`).
// ============================================================================

use crate::{StorageError, StoragePools};
use chrono::Utc;
use rusqlite::params;
use uuid::Uuid;

pub const SCRUBBED_PLACEHOLDER: &str = "[Content removed: its source file was later restricted.]";

pub fn escape_like_pattern(raw_key: &str) -> String {
    // escape_like_pattern() escapes '\', '%', and '_' so SQLite LIKE ESCAPE '\' never over-matches
    // Called from: purge_index_for_path_key and scrub_derived_app_data in crates/storage/src/scrub.rs
    // Connects to: parameterized DELETE/SELECT LIKE queries in index.db and app.db
    let mut out = String::with_capacity(raw_key.len() + 8);
    for ch in raw_key.chars() {
        if ch == '\\' || ch == '%' || ch == '_' {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[derive(Debug, Default, Clone)]
pub struct ScrubReport {
    pub index_files_deleted: usize,
    pub messages_scrubbed: usize,
    pub memories_deleted: usize,
}

pub fn execute_retroactive_scrub(
    pools: &StoragePools,
    path_key: &str,
    denied_fs_identities: &[String],
) -> Result<ScrubReport, StorageError> {
    // execute_retroactive_scrub() atomically purges index.db and scrubs derived artifacts in app.db
    // Called from: src-tauri/src/commands/permissions.rs and startup recovery in src-tauri/src/lib.rs
    // Connects to: purge_index_for_path_key() and scrub_derived_app_data() in this file
    let clean_key = path_key.trim_end_matches('/');
    let prefix_like = format!("{}/%", escape_like_pattern(clean_key));

    let index_files_deleted = purge_index_for_path_key(pools, clean_key, &prefix_like, denied_fs_identities)?;
    let (messages_scrubbed, memories_deleted) = scrub_derived_app_data(pools, clean_key, &prefix_like)?;

    Ok(ScrubReport {
        index_files_deleted,
        messages_scrubbed,
        memories_deleted,
    })
}

fn purge_index_for_path_key(
    pools: &StoragePools,
    exact_key: &str,
    prefix_like: &str,
    denied_identities: &[String],
) -> Result<usize, StorageError> {
    // purge_index_for_path_key() deletes matching indexed_files (cascading to chunks, FTS5, and vectors)
    // Called from: execute_retroactive_scrub() in crates/storage/src/scrub.rs
    // Connects to: index.db table `indexed_files` and WAL checkpoint
    let mut idx_conn = pools.index.get()?;
    let tx = idx_conn.transaction()?;
    let mut deleted = tx.execute(
        "DELETE FROM indexed_files WHERE path_key = ?1 OR path_key LIKE ?2 ESCAPE '\\'",
        params![exact_key, prefix_like],
    )?;

    for ident in denied_identities {
        deleted += tx.execute(
            "DELETE FROM indexed_files WHERE fs_identity = ?1",
            params![ident],
        )?;
    }
    tx.commit()?;
    let _ = idx_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    Ok(deleted)
}

fn scrub_derived_app_data(
    pools: &StoragePools,
    exact_key: &str,
    prefix_like: &str,
) -> Result<(usize, usize), StorageError> {
    // scrub_derived_app_data() scrubs citing messages, deletes local memories, resets summary_local, logs audit
    // Called from: execute_retroactive_scrub() in crates/storage/src/scrub.rs
    // Connects to: app.db tables `message_sources`, `messages`, `chat_memories`, `chats`, `audit_events`
    let mut app_conn = pools.app.get()?;
    let tx = app_conn.transaction()?;

    let affected_messages: Vec<(String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT ms.message_id, m.chat_id
             FROM message_sources ms
             JOIN messages m ON m.id = ms.message_id
             WHERE ms.path_key = ?1 OR ms.path_key LIKE ?2 ESCAPE '\\'",
        )?;
        let rows = stmt.query_map(params![exact_key, prefix_like], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    tx.execute(
        "DELETE FROM message_sources WHERE path_key = ?1 OR path_key LIKE ?2 ESCAPE '\\'",
        params![exact_key, prefix_like],
    )?;

    let mut affected_chats = std::collections::HashSet::new();
    for (msg_id, chat_id) in &affected_messages {
        tx.execute(
            "UPDATE messages SET content = ?1, scrubbed = 1 WHERE id = ?2",
            params![SCRUBBED_PLACEHOLDER, msg_id],
        )?;
        affected_chats.insert(chat_id.clone());
    }

    let chat_ids_from_memories: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT chat_id FROM chat_memories
             WHERE source_path_key = ?1 OR source_path_key LIKE ?2 ESCAPE '\\'",
        )?;
        let rows = stmt.query_map(params![exact_key, prefix_like], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for cid in chat_ids_from_memories {
        affected_chats.insert(cid);
    }

    let memories_deleted = tx.execute(
        "DELETE FROM chat_memories WHERE source_path_key = ?1 OR source_path_key LIKE ?2 ESCAPE '\\'",
        params![exact_key, prefix_like],
    )?;

    let now = Utc::now().timestamp();
    for chat_id in &affected_chats {
        tx.execute(
            "UPDATE chats SET summary_local = '', summary_local_upto = 0, updated_at = ?1 WHERE id = ?2",
            params![now, chat_id],
        )?;
        tx.execute(
            "INSERT INTO audit_events (id, chat_id, message_id, event_type, actor, lane, payload_summary, guardrail_verdict, latency_ms, created_at)
             VALUES (?1, ?2, NULL, 'scrub', 'system:retroactive_scrub', 'system', 'Retroactively scrubbed restricted file references', 'allowed', 0, ?3)",
            params![Uuid::new_v4().to_string(), chat_id, now],
        )?;
    }

    tx.commit()?;
    let _ = app_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    Ok((affected_messages.len(), memories_deleted))
}
