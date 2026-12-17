-- ============================================================================
-- FILE SUMMARY: Schema migration (user_version = 2) for app.db adding the
-- user-managed cloud LLM provider registry (`llm_providers`), per-message
-- response provenance (`messages.provenance_json`), and rebuilding `egress_log`
-- so the unified `cloud_llm` outbound purpose is allowed (replacing the old
-- Gemini-only purposes).
-- CONNECTIONS:
--   - Executed by: crates/storage/src/migrate.rs after 001_init.sql.
--   - Queried/Mutated by: crates/storage/src/repo/{llm_repo,chats_repo,egress_repo}.rs.
-- ============================================================================

-- 1. CLOUD LLM PROVIDERS (secrets live in the OS keychain; `key_ref` is only the keychain entry name)
CREATE TABLE IF NOT EXISTS llm_providers (
    id                TEXT PRIMARY KEY,
    name              TEXT NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN ('gemini', 'openai_compatible', 'anthropic')),
    base_url          TEXT NOT NULL DEFAULT '',
    model_id          TEXT NOT NULL,
    key_ref           TEXT NOT NULL,
    enabled           INTEGER NOT NULL DEFAULT 1,
    sort_order        INTEGER NOT NULL DEFAULT 0,
    last_test_ok      INTEGER,
    last_test_at      INTEGER,
    last_test_message TEXT NOT NULL DEFAULT '',
    created_at        INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_llm_providers_order ON llm_providers(sort_order ASC, created_at ASC);

-- 2. PER-RESPONSE PROVENANCE (JSON: which model/web provider/device files produced the answer)
ALTER TABLE messages ADD COLUMN provenance_json TEXT NOT NULL DEFAULT '';

-- 3. EGRESS LOG PURPOSE TAXONOMY: gemini_summarize / gemini_grounding -> cloud_llm
CREATE TABLE egress_log_v2 (
    id             TEXT PRIMARY KEY,
    chat_id        TEXT REFERENCES chats(id) ON DELETE SET NULL,
    purpose        TEXT NOT NULL CHECK (purpose IN
                   ('web_search','page_fetch','cloud_llm','mcp_http','model_download','update_check')),
    host           TEXT NOT NULL,
    method         TEXT NOT NULL,
    bytes_out      INTEGER NOT NULL DEFAULT 0,
    bytes_in       INTEGER NOT NULL DEFAULT 0,
    query_text     TEXT,
    status_code    INTEGER,
    created_at     INTEGER NOT NULL
);
INSERT INTO egress_log_v2 (id, chat_id, purpose, host, method, bytes_out, bytes_in, query_text, status_code, created_at)
SELECT id, chat_id,
       CASE WHEN purpose IN ('gemini_summarize', 'gemini_grounding') THEN 'cloud_llm' ELSE purpose END,
       host, method, bytes_out, bytes_in, query_text, status_code, created_at
FROM egress_log;
DROP TABLE egress_log;
ALTER TABLE egress_log_v2 RENAME TO egress_log;
CREATE INDEX IF NOT EXISTS idx_egress_time ON egress_log(created_at DESC);
