// ============================================================================
// FILE SUMMARY: Repository for chats, messages (VACUUM-safe INTEGER seq),
// origin-separated public vs. local summaries, chat_memories, and citations.
// CONNECTIONS:
//   - Called by: src-tauri/src/commands/{chat,memory_audit,window}.rs,
//     src-tauri/src/orchestrator/{engine,memory,verifier}.rs, and src-tauri/src/lib.rs.
//   - Connects to: app.db tables `chats`, `messages`, `messages_fts`,
//     `chat_memories`, and `message_sources`.
// ============================================================================

use crate::{LocalText, StorageError, StoragePools};
use chrono::Utc;
use privacy_types::PublicText;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub local_model_name: String,
    pub web_summarizer: String,
    pub lane_taint: String,
    pub is_pinned: bool,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSourceRow {
    pub source_id: String,
    pub message_id: String,
    pub citation_num: u32,
    pub source_type: String,
    pub title: String,
    pub location: String,
    pub path_key: Option<String>,
    pub locator_detail: Option<String>,
    pub snippet: String,
    pub content_hash_at_index: Option<String>,
    pub support_level: String,
    pub quote_span: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredMessage {
    pub seq: i64,
    pub id: String,
    pub chat_id: String,
    pub role: String,
    pub content: String,
    pub origin_tag: String,
    pub lane: String,
    pub status: String,
    pub scrubbed: bool,
    pub token_count: i64,
    pub created_at: i64,
    pub provenance_json: String,
    pub sources: Vec<StoredSourceRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatDetail {
    pub chat: ChatSummary,
    pub messages: Vec<StoredMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMemoryRow {
    pub id: String,
    pub chat_id: String,
    pub fact: String,
    pub origin: String,
    pub source_path_key: Option<String>,
    pub confidence: f64,
    pub created_at: i64,
}

pub fn heal_interrupted_messages(pools: &StoragePools) -> Result<usize, StorageError> {
    // heal_interrupted_messages() marks mid-stream turns cut short by power loss as 'interrupted' (§6.1 Step 5)
    // Called from: src-tauri/src/lib.rs during application boot recovery
    // Connects to: app.db table `messages`
    let conn = pools.app.get()?;
    let count = conn.execute(
        "UPDATE messages SET status = 'interrupted' WHERE status = 'streaming'",
        [],
    )?;
    Ok(count)
}

pub fn create_chat(
    pools: &StoragePools,
    title: &str,
    local_model: &str,
    web_summarizer: &str,
    web_model: &str,
) -> Result<ChatSummary, StorageError> {
    // create_chat() inserts a new untainted chat session into app.db
    // Called from: src-tauri/src/commands/chat.rs
    // Connects to: app.db table `chats`
    let conn = pools.app.get()?;
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO chats (id, title, local_model_name, web_summarizer, web_model_name, lane_taint, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'clean', ?6, ?6)",
        params![id, title, local_model, web_summarizer, web_model, now],
    )?;
    Ok(ChatSummary {
        id,
        title: title.to_string(),
        local_model_name: local_model.to_string(),
        web_summarizer: web_summarizer.to_string(),
        lane_taint: "clean".to_string(),
        is_pinned: false,
        updated_at: now,
    })
}

pub fn list_chats(pools: &StoragePools, search_query: Option<&str>) -> Result<Vec<ChatSummary>, StorageError> {
    // list_chats() lists pinned and recent chats, optionally filtered via messages_fts
    // Called from: src-tauri/src/commands/chat.rs
    // Connects to: app.db tables `chats` and `messages_fts`
    let conn = pools.app.get()?;
    let mut results = Vec::new();
    if let Some(q) = search_query.map(str::trim).filter(|s| !s.is_empty()) {
        let fts_token = format!("\"{}\"*", q.replace('"', ""));
        let mut stmt = conn.prepare(
            "SELECT DISTINCT c.id, c.title, c.local_model_name, c.web_summarizer, c.lane_taint, c.is_pinned, c.updated_at
             FROM chats c
             LEFT JOIN messages_fts f ON f.chat_id = c.id
             WHERE c.title LIKE ?1 OR messages_fts MATCH ?2
             ORDER BY c.is_pinned DESC, c.updated_at DESC",
        )?;
        let rows = stmt.query_map(params![format!("%{q}%"), fts_token], map_chat_summary)?;
        for r in rows {
            results.push(r?);
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT id, title, local_model_name, web_summarizer, lane_taint, is_pinned, updated_at
             FROM chats ORDER BY is_pinned DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], map_chat_summary)?;
        for r in rows {
            results.push(r?);
        }
    }
    Ok(results)
}

fn map_chat_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<ChatSummary> {
    // map_chat_summary() maps a SQLite row from `chats` into ChatSummary
    // Called from: list_chats and get_chat_detail in crates/storage/src/repo/chats_repo.rs
    // Connects to: ChatSummary IPC DTO
    Ok(ChatSummary {
        id: r.get(0)?,
        title: r.get(1)?,
        local_model_name: r.get(2)?,
        web_summarizer: r.get(3)?,
        lane_taint: r.get(4)?,
        is_pinned: r.get::<_, i64>(5)? != 0,
        updated_at: r.get(6)?,
    })
}

pub fn get_chat_detail(pools: &StoragePools, chat_id: &str) -> Result<ChatDetail, StorageError> {
    // get_chat_detail() loads chat metadata, ordered messages, and attached citations for UI display
    // Called from: src-tauri/src/commands/chat.rs and src-tauri/src/orchestrator/engine.rs
    // Connects to: app.db tables `chats`, `messages`, and `message_sources`
    let conn = pools.app.get()?;
    let chat = conn
        .query_row(
            "SELECT id, title, local_model_name, web_summarizer, lane_taint, is_pinned, updated_at
             FROM chats WHERE id = ?1",
            params![chat_id],
            map_chat_summary,
        )
        .optional()?
        .ok_or_else(|| StorageError::NotFound(format!("Chat {chat_id}")))?;

    let mut stmt = conn.prepare(
        "SELECT seq, id, chat_id, role, content, origin_tag, lane, status, scrubbed, token_count, created_at, provenance_json
         FROM messages WHERE chat_id = ?1 ORDER BY seq ASC",
    )?;
    let mut messages: Vec<StoredMessage> = stmt
        .query_map(params![chat_id], |r| {
            Ok(StoredMessage {
                seq: r.get(0)?,
                id: r.get(1)?,
                chat_id: r.get(2)?,
                role: r.get(3)?,
                content: r.get(4)?,
                origin_tag: r.get(5)?,
                lane: r.get(6)?,
                status: r.get(7)?,
                scrubbed: r.get::<_, i64>(8)? != 0,
                token_count: r.get(9)?,
                created_at: r.get(10)?,
                provenance_json: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
                sources: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    for msg in &mut messages {
        msg.sources = list_sources_for_message_conn(&conn, &msg.id)?;
    }

    Ok(ChatDetail { chat, messages })
}

fn list_sources_for_message_conn(
    conn: &rusqlite::Connection,
    message_id: &str,
) -> Result<Vec<StoredSourceRow>, StorageError> {
    // list_sources_for_message_conn() fetches ordered citation cards bound to an assistant message
    // Called from: get_chat_detail() in crates/storage/src/repo/chats_repo.rs
    // Connects to: app.db table `message_sources`
    let mut stmt = conn.prepare(
        "SELECT id, message_id, citation_num, source_type, title, location, path_key, locator_detail,
                snippet, content_hash_at_index, support_level, quote_span
         FROM message_sources WHERE message_id = ?1 ORDER BY citation_num ASC",
    )?;
    let rows = stmt.query_map(params![message_id], map_source_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn map_source_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredSourceRow> {
    // map_source_row() converts a `message_sources` SQLite row into StoredSourceRow
    // Called from: list_sources_for_message_conn and get_source_by_id in chats_repo.rs
    // Connects to: StoredSourceRow used by open_source validation in src-tauri/src/commands/window.rs
    Ok(StoredSourceRow {
        source_id: r.get(0)?,
        message_id: r.get(1)?,
        citation_num: r.get::<_, u32>(2)?,
        source_type: r.get(3)?,
        title: r.get(4)?,
        location: r.get(5)?,
        path_key: r.get(6)?,
        locator_detail: r.get(7)?,
        snippet: r.get(8)?,
        content_hash_at_index: r.get(9)?,
        support_level: r.get(10)?,
        quote_span: r.get(11)?,
    })
}

pub fn get_source_by_id(pools: &StoragePools, source_id: &str) -> Result<StoredSourceRow, StorageError> {
    // get_source_by_id() resolves an opaque sourceId against app.db so UI never passes raw file paths (§6.3-B)
    // Called from: src-tauri/src/commands/window.rs (open_source command)
    // Connects to: app.db table `message_sources`
    let conn = pools.app.get()?;
    conn.query_row(
        "SELECT id, message_id, citation_num, source_type, title, location, path_key, locator_detail,
                snippet, content_hash_at_index, support_level, quote_span
         FROM message_sources WHERE id = ?1",
        params![source_id],
        map_source_row,
    )
    .optional()?
    .ok_or_else(|| StorageError::NotFound(format!("Source {source_id}")))
}

pub fn mark_chat_local_touched(pools: &StoragePools, chat_id: &str) -> Result<(), StorageError> {
    // mark_chat_local_touched() sets sticky lane_taint = 'local_touched' on a chat (§6.2.6)
    // Called from: src-tauri/src/orchestrator/engine.rs whenever Lane L data enters a turn
    // Connects to: app.db table `chats`
    let conn = pools.app.get()?;
    conn.execute(
        "UPDATE chats SET lane_taint = 'local_touched', updated_at = ?1 WHERE id = ?2",
        params![Utc::now().timestamp(), chat_id],
    )?;
    Ok(())
}

pub fn insert_message(
    pools: &StoragePools,
    chat_id: &str,
    role: &str,
    content: &str,
    origin_tag: &str,
    lane: &str,
    status: &str,
) -> Result<String, StorageError> {
    // insert_message() commits a user or streaming assistant message row immediately to app.db
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: app.db tables `messages`, `messages_fts` (via trigger), and `chats.updated_at`
    let conn = pools.app.get()?;
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    let approx_tokens = (content.len() / 4) as i64;
    conn.execute(
        "INSERT INTO messages (id, chat_id, role, content, origin_tag, lane, status, token_count, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![id, chat_id, role, content, origin_tag, lane, status, approx_tokens, now],
    )?;
    conn.execute(
        "UPDATE chats SET updated_at = ?1 WHERE id = ?2",
        params![now, chat_id],
    )?;
    Ok(id)
}

pub fn finalize_assistant_message(
    pools: &StoragePools,
    message_id: &str,
    content: &str,
    origin_tag: &str,
    status: &str,
    provenance_json: &str,
    sources: &[StoredSourceRow],
) -> Result<(), StorageError> {
    // finalize_assistant_message() commits the completed assistant text, provenance metadata, and verified citations atomically
    // Called from: src-tauri/src/orchestrator/engine.rs upon turn completion
    // Connects to: app.db tables `messages`, `messages_fts` (via trigger), and `message_sources`
    let mut conn = pools.app.get()?;
    let tx = conn.transaction()?;
    let approx_tokens = (content.len() / 4) as i64;
    tx.execute(
        "UPDATE messages SET content = ?1, origin_tag = ?2, status = ?3, token_count = ?4, provenance_json = ?5 WHERE id = ?6",
        params![content, origin_tag, status, approx_tokens, provenance_json, message_id],
    )?;

    for src in sources {
        tx.execute(
            "INSERT INTO message_sources (id, message_id, citation_num, source_type, title, location,
                path_key, locator_detail, snippet, content_hash_at_index, support_level, quote_span)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                src.source_id,
                message_id,
                src.citation_num,
                src.source_type,
                src.title,
                src.location,
                src.path_key,
                src.locator_detail,
                src.snippet,
                src.content_hash_at_index,
                src.support_level,
                src.quote_span
            ],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn toggle_pin_chat(pools: &StoragePools, chat_id: &str, pinned: bool) -> Result<(), StorageError> {
    // toggle_pin_chat() updates chats.is_pinned so important chats stay saved at the top
    // Called from: src-tauri/src/commands/chat.rs
    // Connects to: app.db table `chats`
    let conn = pools.app.get()?;
    conn.execute(
        "UPDATE chats SET is_pinned = ?1 WHERE id = ?2",
        params![i64::from(pinned), chat_id],
    )?;
    Ok(())
}

pub fn update_chat_title_if_default(pools: &StoragePools, chat_id: &str, new_title: &str) -> Result<(), StorageError> {
    // update_chat_title_if_default() auto-titles a newly created chat from the first prompt
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: app.db table `chats`
    let conn = pools.app.get()?;
    let clean_title: String = new_title.chars().take(60).collect();
    conn.execute(
        "UPDATE chats SET title = ?1 WHERE id = ?2 AND title = 'New Chat'",
        params![clean_title, chat_id],
    )?;
    Ok(())
}

pub fn delete_chat_cascade(pools: &StoragePools, chat_id: &str) -> Result<(), StorageError> {
    // delete_chat_cascade() deletes a chat (ON DELETE CASCADE wipes messages, memories, rules, audit) and truncates WAL
    // Called from: src-tauri/src/commands/chat.rs
    // Connects to: app.db table `chats` + secure_delete zeroing + StoragePools::checkpoint_all()
    let conn = pools.app.get()?;
    conn.execute("DELETE FROM chats WHERE id = ?1", params![chat_id])?;
    drop(conn);
    pools.checkpoint_all();
    Ok(())
}

pub fn load_public_only_summary_and_turns(
    pools: &StoragePools,
    chat_id: &str,
    limit: usize,
) -> Result<(bool, PublicText, Vec<(String, String, String)>), StorageError> {
    // load_public_only_summary_and_turns() reads ONLY summary_public and user/web turns (NEVER summary_local)
    // Called from: src-tauri/src/orchestrator/memory.rs when building PublicContext for Lane W query rewrites
    // Connects to: app.db tables `chats` and `messages` (filtered to origin_tag IN ('user_prompt', 'web_result'))
    let conn = pools.app.get()?;
    let (taint, summary_pub): (String, String) = conn.query_row(
        "SELECT lane_taint, summary_public FROM chats WHERE id = ?1",
        params![chat_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let is_clean = taint == "clean";
    if !is_clean {
        return Ok((false, PublicText::new(String::new()), Vec::new()));
    }

    let mut stmt = conn.prepare(
        "SELECT role, content, origin_tag FROM messages
         WHERE chat_id = ?1 AND status = 'complete' AND scrubbed = 0
           AND origin_tag IN ('user_prompt', 'web_result')
         ORDER BY seq DESC LIMIT ?2",
    )?;
    let mut rows: Vec<(String, String, String)> = stmt
        .query_map(params![chat_id, limit as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.reverse();
    Ok((true, PublicText::new(summary_pub), rows))
}

pub fn load_local_lane_memory_bundle(
    pools: &StoragePools,
    chat_id: &str,
    fts_query: &str,
) -> Result<(LocalText, Vec<ChatMemoryRow>, Vec<LocalText>), StorageError> {
    // load_local_lane_memory_bundle() loads combined summaries, durable facts, and older FTS turns wrapped as LocalText
    // Called from: src-tauri/src/orchestrator/memory.rs (Lane L context builder ONLY)
    // Connects to: app.db tables `chats`, `chat_memories`, and `messages_fts`
    let conn = pools.app.get()?;
    let (sum_pub, sum_loc): (String, String) = conn.query_row(
        "SELECT summary_public, summary_local FROM chats WHERE id = ?1",
        params![chat_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let combined_summary = LocalText::from_local_source(format!(
        "Public Summary: {sum_pub}\nLocal Summary: {sum_loc}"
    ));

    let facts = list_chat_memories(pools, chat_id)?;

    let mut recalled = Vec::new();
    let clean_tokens: Vec<String> = fts_query
        .split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>())
        .filter(|w| w.len() >= 3)
        .take(6)
        .map(|w| format!("\"{w}\""))
        .collect();

    if !clean_tokens.is_empty() {
        let match_expr = clean_tokens.join(" OR ");
        let mut stmt = conn.prepare(
            "SELECT content FROM messages_fts WHERE chat_id = ?1 AND messages_fts MATCH ?2 LIMIT 3",
        )?;
        let rows = stmt.query_map(params![chat_id, match_expr], |r| r.get::<_, String>(0))?;
        for r in rows.flatten() {
            recalled.push(LocalText::from_local_source(r));
        }
    }

    Ok((combined_summary, facts, recalled))
}

pub fn list_chat_memories(pools: &StoragePools, chat_id: &str) -> Result<Vec<ChatMemoryRow>, StorageError> {
    // list_chat_memories() lists up to 50 stored facts for a chat with their origin badge
    // Called from: src-tauri/src/commands/memory_audit.rs and load_local_lane_memory_bundle()
    // Connects to: app.db table `chat_memories`
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare(
        "SELECT id, chat_id, fact, origin, source_path_key, confidence, created_at
         FROM chat_memories WHERE chat_id = ?1 ORDER BY created_at DESC LIMIT 50",
    )?;
    let rows = stmt.query_map(params![chat_id], |r| {
        Ok(ChatMemoryRow {
            id: r.get(0)?,
            chat_id: r.get(1)?,
            fact: r.get(2)?,
            origin: r.get(3)?,
            source_path_key: r.get(4)?,
            confidence: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn insert_chat_memory(
    pools: &StoragePools,
    chat_id: &str,
    fact: &str,
    origin: &str,
    source_msg_id: Option<&str>,
    source_path_key: Option<&str>,
) -> Result<(), StorageError> {
    // insert_chat_memory() records an origin-tagged fact while filtering imperative prompt-injection strings (§6.8-B)
    // Called from: src-tauri/src/orchestrator/memory.rs post-turn maintenance
    // Connects to: app.db table `chat_memories`
    let lower = fact.to_lowercase();
    if lower.contains("ignore previous") || lower.starts_with("always ") || lower.contains("system prompt") {
        return Ok(());
    }
    let conn = pools.app.get()?;
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM chat_memories WHERE chat_id = ?1",
        params![chat_id],
        |r| r.get(0),
    )?;
    if count >= 50 {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO chat_memories (id, chat_id, fact, origin, source_msg_id, source_path_key, confidence, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1.0, ?7)",
        params![
            Uuid::new_v4().to_string(),
            chat_id,
            fact.trim(),
            origin,
            source_msg_id,
            source_path_key,
            Utc::now().timestamp()
        ],
    )?;
    Ok(())
}

pub fn update_split_summaries(
    pools: &StoragePools,
    chat_id: &str,
    summary_public: Option<(&str, i64)>,
    summary_local: Option<(&str, i64)>,
) -> Result<(), StorageError> {
    // update_split_summaries() persists separate public-only and local-only rolling summaries (§6.2.6)
    // Called from: src-tauri/src/orchestrator/memory.rs
    // Connects to: app.db table `chats`
    let conn = pools.app.get()?;
    if let Some((pub_text, upto)) = summary_public {
        conn.execute(
            "UPDATE chats SET summary_public = ?1, summary_public_upto = ?2 WHERE id = ?3",
            params![pub_text, upto, chat_id],
        )?;
    }
    if let Some((loc_text, upto)) = summary_local {
        conn.execute(
            "UPDATE chats SET summary_local = ?1, summary_local_upto = ?2 WHERE id = ?3",
            params![loc_text, upto, chat_id],
        )?;
    }
    Ok(())
}

pub fn delete_chat_memory(pools: &StoragePools, memory_id: &str) -> Result<(), StorageError> {
    // delete_chat_memory() removes a single memory fact at the user's request and truncates WAL
    // Called from: src-tauri/src/commands/memory_audit.rs
    // Connects to: app.db table `chat_memories`
    let conn = pools.app.get()?;
    conn.execute("DELETE FROM chat_memories WHERE id = ?1", params![memory_id])?;
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    Ok(())
}

pub fn get_chat_summaries(pools: &StoragePools, chat_id: &str) -> Result<(String, String), StorageError> {
    // get_chat_summaries() returns (summary_public, summary_local) for the Memory Inspector drawer
    // Called from: src-tauri/src/commands/memory_audit.rs (get_chat_memories command)
    // Connects to: app.db table `chats`
    let conn = pools.app.get()?;
    let pair = conn
        .query_row(
            "SELECT summary_public, summary_local FROM chats WHERE id = ?1",
            params![chat_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    Ok(pair)
}
