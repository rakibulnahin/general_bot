-- ============================================================================
-- FILE SUMMARY: Initial schema migration (user_version = 1) for app.db storing
-- precious user state: settings, chats, messages + FTS5, memories, citations,
-- path_rules, denied_identities, audit_events, egress_log, feedback, MCP config.
-- CONNECTIONS:
--   - Executed by: crates/storage/src/migrate.rs on app.db startup.
--   - Queried/Mutated by: crates/storage/src/repo/{chats,rules,audit,feedback,egress}_repo.rs
--     and crates/storage/src/scrub.rs.
-- ============================================================================

-- 1. SETTINGS
CREATE TABLE IF NOT EXISTS app_settings (
    key         TEXT PRIMARY KEY,
    value_json  TEXT NOT NULL,
    updated_at  INTEGER NOT NULL
);

-- 2. CHATS, MESSAGES (INTEGER PK seq for VACUUM-safe FTS5 rowid), & MEMORIES
CREATE TABLE IF NOT EXISTS chats (
    id                    TEXT PRIMARY KEY,
    title                 TEXT NOT NULL,
    local_model_name      TEXT NOT NULL DEFAULT '',
    web_summarizer        TEXT NOT NULL DEFAULT 'local' CHECK (web_summarizer IN ('local', 'gemini')),
    web_model_name        TEXT NOT NULL DEFAULT '',
    lane_taint            TEXT NOT NULL DEFAULT 'clean' CHECK (lane_taint IN ('clean', 'local_touched')),
    summary_public        TEXT NOT NULL DEFAULT '',
    summary_public_upto   INTEGER NOT NULL DEFAULT 0,
    summary_local         TEXT NOT NULL DEFAULT '',
    summary_local_upto    INTEGER NOT NULL DEFAULT 0,
    is_pinned             INTEGER NOT NULL DEFAULT 0,
    created_at            INTEGER NOT NULL,
    updated_at            INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chats_pinned_updated ON chats(is_pinned DESC, updated_at DESC);

CREATE TABLE IF NOT EXISTS messages (
    seq         INTEGER PRIMARY KEY AUTOINCREMENT,
    id          TEXT NOT NULL UNIQUE,
    chat_id     TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    role        TEXT NOT NULL CHECK (role IN ('user', 'assistant', 'system')),
    content     TEXT NOT NULL,
    origin_tag  TEXT NOT NULL DEFAULT 'user_prompt'
                CHECK (origin_tag IN ('user_prompt', 'web_result', 'local_file', 'mixed')),
    lane        TEXT NOT NULL DEFAULT 'none' CHECK (lane IN ('none', 'local', 'web', 'hybrid')),
    status      TEXT NOT NULL DEFAULT 'complete' CHECK (status IN ('streaming', 'complete', 'interrupted', 'error')),
    scrubbed    INTEGER NOT NULL DEFAULT 0,
    token_count INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_messages_chat_seq ON messages(chat_id, seq ASC);

CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    content,
    chat_id UNINDEXED,
    message_id UNINDEXED,
    origin_tag UNINDEXED,
    tokenize = 'porter unicode61'
);

CREATE TRIGGER IF NOT EXISTS trg_messages_ai AFTER INSERT ON messages
WHEN NEW.status = 'complete' AND length(NEW.content) > 0
BEGIN
    INSERT INTO messages_fts(rowid, content, chat_id, message_id, origin_tag)
    VALUES (NEW.seq, NEW.content, NEW.chat_id, NEW.id, NEW.origin_tag);
END;

CREATE TRIGGER IF NOT EXISTS trg_messages_au AFTER UPDATE OF content, status, origin_tag ON messages
BEGIN
    DELETE FROM messages_fts WHERE rowid = OLD.seq;
    INSERT INTO messages_fts(rowid, content, chat_id, message_id, origin_tag)
    SELECT NEW.seq, NEW.content, NEW.chat_id, NEW.id, NEW.origin_tag
    WHERE NEW.status = 'complete' AND length(NEW.content) > 0;
END;

CREATE TRIGGER IF NOT EXISTS trg_messages_ad AFTER DELETE ON messages
BEGIN
    DELETE FROM messages_fts WHERE rowid = OLD.seq;
END;

CREATE TABLE IF NOT EXISTS chat_memories (
    id               TEXT PRIMARY KEY,
    chat_id          TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    fact             TEXT NOT NULL,
    origin           TEXT NOT NULL CHECK (origin IN ('user', 'web', 'local')),
    source_msg_id    TEXT REFERENCES messages(id) ON DELETE SET NULL,
    source_path_key  TEXT,
    confidence       REAL NOT NULL DEFAULT 1.0,
    created_at       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chat_memories_chat ON chat_memories(chat_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_chat_memories_src  ON chat_memories(source_path_key);

-- 3. CITATIONS & CLAIM SUPPORT LEVELS
CREATE TABLE IF NOT EXISTS message_sources (
    id                    TEXT PRIMARY KEY,
    message_id            TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    citation_num          INTEGER NOT NULL,
    source_type           TEXT NOT NULL CHECK (source_type IN ('local_file', 'web')),
    title                 TEXT NOT NULL,
    location              TEXT NOT NULL,
    path_key              TEXT,
    locator_detail        TEXT,
    snippet               TEXT NOT NULL,
    content_hash_at_index TEXT,
    support_level         TEXT NOT NULL DEFAULT 'unchecked'
                          CHECK (support_level IN ('supported', 'weak', 'unchecked')),
    quote_span            TEXT
);
CREATE INDEX IF NOT EXISTS idx_message_sources_msg  ON message_sources(message_id, citation_num);
CREATE INDEX IF NOT EXISTS idx_message_sources_path ON message_sources(path_key);

-- 4. GLOBAL & PER-CHAT PATH GUARDRAILS + HARDLINK IDENTITIES
CREATE TABLE IF NOT EXISTS path_rules (
    id             TEXT PRIMARY KEY,
    scope          TEXT NOT NULL CHECK (scope IN ('global', 'chat')),
    chat_id        TEXT REFERENCES chats(id) ON DELETE CASCADE,
    target_path    TEXT NOT NULL,
    path_key       TEXT NOT NULL,
    target_kind    TEXT NOT NULL CHECK (target_kind IN ('file', 'folder')),
    policy         TEXT NOT NULL DEFAULT 'ask' CHECK (policy IN ('deny', 'ask')),
    fs_identity    TEXT,
    pending_path   INTEGER NOT NULL DEFAULT 0,
    source         TEXT NOT NULL DEFAULT 'chat_command' CHECK (source IN ('chat_command', 'settings_ui')),
    created_at     INTEGER NOT NULL,
    CHECK ((scope = 'global' AND chat_id IS NULL) OR (scope = 'chat' AND chat_id IS NOT NULL))
);
CREATE INDEX IF NOT EXISTS idx_path_rules_lookup ON path_rules(scope, chat_id, path_key);

CREATE TABLE IF NOT EXISTS denied_identities (
    fs_identity TEXT NOT NULL,
    rule_id     TEXT NOT NULL REFERENCES path_rules(id) ON DELETE CASCADE,
    PRIMARY KEY (fs_identity, rule_id)
);

-- 5. PER-CHAT AUDIT TRAIL & OUTBOUND EGRESS LOG
CREATE TABLE IF NOT EXISTS audit_events (
    id                TEXT PRIMARY KEY,
    chat_id           TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    message_id        TEXT REFERENCES messages(id) ON DELETE CASCADE,
    event_type        TEXT NOT NULL CHECK (event_type IN
                      ('tool_call','guardrail_check','permission_prompt','llm_call','rule_change','lane_route','scrub','egress')),
    actor             TEXT NOT NULL,
    lane              TEXT NOT NULL CHECK (lane IN ('local', 'web', 'system')),
    payload_summary   TEXT NOT NULL,
    guardrail_verdict TEXT NOT NULL CHECK (guardrail_verdict IN ('allowed','blocked','user_approved','user_denied')),
    latency_ms        INTEGER,
    created_at        INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_audit_chat_time ON audit_events(chat_id, created_at ASC);

CREATE TABLE IF NOT EXISTS egress_log (
    id             TEXT PRIMARY KEY,
    chat_id        TEXT REFERENCES chats(id) ON DELETE SET NULL,
    purpose        TEXT NOT NULL CHECK (purpose IN
                   ('web_search','page_fetch','gemini_summarize','gemini_grounding','mcp_http','model_download','update_check')),
    host           TEXT NOT NULL,
    method         TEXT NOT NULL,
    bytes_out      INTEGER NOT NULL DEFAULT 0,
    bytes_in       INTEGER NOT NULL DEFAULT 0,
    query_text     TEXT,
    status_code    INTEGER,
    created_at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_egress_time ON egress_log(created_at DESC);

-- 6. USER FEEDBACK & SOURCE RE-RANKING SCORES
CREATE TABLE IF NOT EXISTS message_feedback (
    id          TEXT PRIMARY KEY,
    chat_id     TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    message_id  TEXT NOT NULL UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
    rating      INTEGER NOT NULL CHECK (rating IN (-1, 1)),
    reason_tag  TEXT,
    comment     TEXT,
    created_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS source_scores (
    source_key  TEXT PRIMARY KEY,
    source_type TEXT NOT NULL CHECK (source_type IN ('local_file', 'web')),
    upvotes     INTEGER NOT NULL DEFAULT 0,
    downvotes   INTEGER NOT NULL DEFAULT 0,
    weight      REAL NOT NULL DEFAULT 1.0,
    updated_at  INTEGER NOT NULL
);

-- 7. WEB-LANE MCP SERVERS (lane locked to 'web')
CREATE TABLE IF NOT EXISTS mcp_servers (
    id             TEXT PRIMARY KEY,
    name           TEXT NOT NULL UNIQUE,
    transport      TEXT NOT NULL CHECK (transport IN ('stdio', 'http')),
    command_or_url TEXT NOT NULL,
    args_json      TEXT NOT NULL DEFAULT '[]',
    env_keys_json  TEXT NOT NULL DEFAULT '[]',
    lane           TEXT NOT NULL DEFAULT 'web' CHECK (lane = 'web'),
    trust_ack_at   INTEGER,
    enabled        INTEGER NOT NULL DEFAULT 1,
    created_at     INTEGER NOT NULL
);
