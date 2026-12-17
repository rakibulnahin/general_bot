#!/usr/bin/env python3
# ============================================================================
# FILE SUMMARY: Automated architecture, SQLite schema/trigger/VACUUM/scrub,
# Cargo dependency airgap, IPC command parity, and file/function documentation
# compliance verification suite for GeneralBot (v2.1).
# CONNECTIONS:
#   - Verifies: backend/Cargo.toml, backend/crates/**/Cargo.toml,
#     backend/crates/storage/src/migrations/{app,index}/001_init.sql,
#     backend/src-tauri/src/lib.rs, and frontend/src/shared/lib/tauriClient.ts.
#   - Never reads: any .env file.
# ============================================================================

import pathlib
import re
import sqlite3
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
BACKEND = ROOT / "backend"
FRONTEND = ROOT / "frontend"


def strip_toml_comments(raw: str) -> str:
    # strip_toml_comments() strips '#' comment lines before inspecting actual Cargo.toml dependency declarations
    # Called from: verify_cargo_dependency_airgap() in backend/tests/verify_architecture_suite.py
    # Connects to: TOML dependency assertions
    return "\n".join(line.split("#", 1)[0] for line in raw.splitlines())


def verify_cargo_dependency_airgap() -> None:
    # verify_cargo_dependency_airgap() proves Cargo manifests enforce the Two-Lane dependency DAG
    # Called from: main() in backend/tests/verify_architecture_suite.py
    # Connects to: backend/crates/*/Cargo.toml and backend/src-tauri/Cargo.toml
    egress_toml = strip_toml_comments((BACKEND / "crates/egress/Cargo.toml").read_text())
    assert "reqwest" in egress_toml, "crates/egress must own reqwest"

    for crate_name in ["privacy-types", "storage", "lane-local", "lane-web", "extractor-worker"]:
        content = strip_toml_comments((BACKEND / f"crates/{crate_name}/Cargo.toml").read_text())
        assert "reqwest" not in content, f"{crate_name} must NEVER depend on reqwest"
        assert "tauri" not in content, f"{crate_name} must remain headless (no tauri dep)"

    lane_local_toml = strip_toml_comments((BACKEND / "crates/lane-local/Cargo.toml").read_text())
    assert "egress" not in lane_local_toml, "lane-local must NEVER depend on egress"
    assert "lane-web" not in lane_local_toml, "lane-local must NEVER depend on lane-web"

    lane_web_toml = strip_toml_comments((BACKEND / "crates/lane-web/Cargo.toml").read_text())
    assert "lane-local" not in lane_web_toml, "lane-web must NEVER depend on lane-local"
    assert "storage" not in lane_web_toml, "lane-web must NEVER depend on storage"

    tauri_toml = strip_toml_comments((BACKEND / "src-tauri/Cargo.toml").read_text())
    assert "reqwest" not in tauri_toml, "src-tauri must NEVER depend on reqwest directly"


def verify_sqlite_schemas_triggers_and_scrub() -> None:
    # verify_sqlite_schemas_triggers_and_scrub() executes real SQLite DDL, VACUUM, rename, scrub, and cascade tests
    # Called from: main() in backend/tests/verify_architecture_suite.py
    # Connects to: backend/crates/storage/src/migrations/{app,index}/001_init.sql
    app_sql = (BACKEND / "crates/storage/src/migrations/app/001_init.sql").read_text()
    app_sql_v2 = (BACKEND / "crates/storage/src/migrations/app/002_llm_providers.sql").read_text()
    idx_sql = (BACKEND / "crates/storage/src/migrations/index/001_init.sql").read_text()

    app_conn = sqlite3.connect(":memory:")
    app_conn.execute("PRAGMA foreign_keys = ON;")
    app_conn.execute("PRAGMA secure_delete = ON;")
    app_conn.executescript(app_sql)
    app_conn.execute(
        "INSERT INTO egress_log (id, purpose, host, method, created_at) VALUES ('e1', 'gemini_summarize', 'generativelanguage.googleapis.com', 'POST', 1)"
    )
    app_conn.executescript(app_sql_v2)
    migrated_purpose = app_conn.execute("SELECT purpose FROM egress_log WHERE id = 'e1'").fetchone()[0]
    assert migrated_purpose == "cloud_llm", f"Expected migrated egress_log purpose 'cloud_llm', got {migrated_purpose}"
    app_conn.execute(
        "INSERT INTO llm_providers (id, name, kind, model_id, key_ref, created_at) VALUES ('p1', 'Gemini', 'gemini', 'gemini-3.5-flash-lite', 'GEMINI_KEY', 1)"
    )

    idx_conn = sqlite3.connect(":memory:")
    idx_conn.execute("PRAGMA foreign_keys = ON;")
    idx_conn.execute("PRAGMA secure_delete = ON;")
    idx_conn.executescript(idx_sql)

    canary = "CANARYSECRET9941"

    # 1. Insert chat, user message, assistant message, memory, source, and per-chat rule
    app_conn.execute(
        "INSERT INTO chats (id, title, lane_taint, summary_local, created_at, updated_at) VALUES ('c1', 'Test', 'local_touched', ?, 1, 1)",
        (f"Summary mentioning {canary}",),
    )
    app_conn.execute(
        "INSERT INTO messages (id, chat_id, role, content, origin_tag, lane, status, created_at) VALUES ('m1', 'c1', 'user', 'Hello', 'user_prompt', 'none', 'complete', 1)"
    )
    app_conn.execute(
        "INSERT INTO messages (id, chat_id, role, content, origin_tag, lane, status, created_at) VALUES ('m2', 'c1', 'assistant', ?, 'local_file', 'local', 'complete', 2)",
        (f"Found {canary} in file [1]",),
    )
    app_conn.execute(
        "INSERT INTO message_sources (id, message_id, citation_num, source_type, title, location, path_key, snippet, support_level) VALUES ('s1', 'm2', 1, 'local_file', 'sec.md', '/u/my_priv/sec.md', '/u/my_priv/sec.md', ?, 'supported')",
        (canary,),
    )
    app_conn.execute(
        "INSERT INTO chat_memories (id, chat_id, fact, origin, source_path_key, created_at) VALUES ('mem1', 'c1', ?, 'local', '/u/my_priv/sec.md', 2)",
        (f"Fact {canary}",),
    )
    app_conn.execute(
        "INSERT INTO path_rules (id, scope, chat_id, target_path, path_key, target_kind, policy, created_at) VALUES ('r1', 'chat', 'c1', '/u/tmp', '/u/tmp', 'folder', 'ask', 2)"
    )
    app_conn.commit()

    # Verify VACUUM does NOT break INTEGER PK seq <-> messages_fts rowid sync (T9 / Change #11)
    app_conn.execute("DELETE FROM messages WHERE id = 'm1'")
    app_conn.commit()
    app_conn.execute("VACUUM;")
    fts_hits = app_conn.execute(
        "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?", (canary,)
    ).fetchone()[0]
    assert fts_hits == 1, "messages_fts must remain synced after VACUUM"

    # 2. Index files including tricky '_' wildcard sibling folder (/u/my_priv vs /u/myXpriv)
    idx_conn.execute(
        "INSERT INTO watched_folders (id, path, volume_id, added_at) VALUES ('wf1', '/u', 'vol:1', 1)"
    )
    idx_conn.execute(
        "INSERT INTO indexed_files (id, folder_id, path, path_key, file_name, parent_dir, extension, file_kind, size_bytes, content_hash, fs_identity, modified_at, indexed_at, index_status) "
        "VALUES ('f1', 'wf1', '/u/my_priv/sec.md', '/u/my_priv/sec.md', 'sec.md', '/u/my_priv', 'md', 'note', 100, 'h1', 'unix:1:10', 1, 1, 'indexed')"
    )
    idx_conn.execute(
        "INSERT INTO indexed_files (id, folder_id, path, path_key, file_name, parent_dir, extension, file_kind, size_bytes, content_hash, fs_identity, modified_at, indexed_at, index_status) "
        "VALUES ('f2', 'wf1', '/u/myXpriv/keep.md', '/u/myxpriv/keep.md', 'keep.md', '/u/myXpriv', 'md', 'note', 100, 'h2', 'unix:1:11', 1, 1, 'indexed')"
    )
    idx_conn.execute(
        "INSERT INTO file_chunks (file_id, chunk_index, location_type, content) VALUES ('f1', 0, 'lines', ?)",
        (canary,),
    )
    cid1 = idx_conn.execute("SELECT last_insert_rowid()").fetchone()[0]
    idx_conn.execute(
        "INSERT INTO file_chunk_vectors (chunk_id, embedding) VALUES (?, ?)",
        (cid1, b"\x00" * (384 * 4)),
    )
    idx_conn.execute(
        "INSERT INTO file_chunks (file_id, chunk_index, location_type, content) VALUES ('f2', 0, 'lines', 'public sibling note')"
    )

    # Test file rename FTS trigger (trg_files_rename)
    idx_conn.execute("UPDATE indexed_files SET file_name = 'renamed_keep.md' WHERE id = 'f2'")
    renamed_fts = idx_conn.execute(
        "SELECT COUNT(*) FROM file_chunks_fts WHERE file_chunks_fts MATCH 'renamed_keep'"
    ).fetchone()[0]
    assert renamed_fts == 1, "trg_files_rename must update file_name in file_chunks_fts"

    # 3. Test escaped LIKE purge + retroactive scrub on '/u/my_priv'
    escaped_like = "/u/my\\_priv/%"
    idx_conn.execute(
        "DELETE FROM indexed_files WHERE path_key = ? OR path_key LIKE ? ESCAPE '\\'",
        ("/u/my_priv", escaped_like),
    )
    assert (
        idx_conn.execute("SELECT COUNT(*) FROM indexed_files WHERE id = 'f1'").fetchone()[0] == 0
    ), "Denied folder file must be purged"
    assert (
        idx_conn.execute("SELECT COUNT(*) FROM indexed_files WHERE id = 'f2'").fetchone()[0] == 1
    ), "Escaped LIKE must NOT over-delete /u/myxpriv"
    assert (
        idx_conn.execute("SELECT COUNT(*) FROM file_chunks_fts WHERE file_chunks_fts MATCH ?", (canary,)).fetchone()[0] == 0
    ), "Trigger must purge file_chunks_fts"
    assert (
        idx_conn.execute("SELECT COUNT(*) FROM file_chunk_vectors WHERE chunk_id = ?", (cid1,)).fetchone()[0] == 0
    ), "Cascade/trigger must purge file_chunk_vectors"

    # Scrub app.db derived records
    app_conn.execute(
        "DELETE FROM message_sources WHERE path_key = ? OR path_key LIKE ? ESCAPE '\\'",
        ("/u/my_priv", escaped_like),
    )
    app_conn.execute(
        "UPDATE messages SET content = '[Content removed: its source file was later restricted.]', scrubbed = 1 WHERE id = 'm2'"
    )
    app_conn.execute(
        "DELETE FROM chat_memories WHERE source_path_key = ? OR source_path_key LIKE ? ESCAPE '\\'",
        ("/u/my_priv", escaped_like),
    )
    app_conn.execute("UPDATE chats SET summary_local = '' WHERE id = 'c1'")
    assert (
        app_conn.execute("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?", (canary,)).fetchone()[0] == 0
    ), "Scrubbed message must leave 0 canary hits in messages_fts"

    # 4. Test chat cascade deletion (T9)
    app_conn.execute("DELETE FROM chats WHERE id = 'c1'")
    for tbl in ["messages", "messages_fts", "chat_memories", "message_sources", "path_rules"]:
        rem = app_conn.execute(f"SELECT COUNT(*) FROM {tbl}").fetchone()[0]
        assert rem == 0, f"Expected 0 orphan rows in {tbl} after chat delete, got {rem}"


def verify_ipc_command_parity() -> None:
    # verify_ipc_command_parity() asserts every frontend invoke("cmd") is registered in src-tauri/src/lib.rs
    # Called from: main() in backend/tests/verify_architecture_suite.py
    # Connects to: frontend/src/shared/lib/tauriClient.ts and backend/src-tauri/src/lib.rs
    client_ts = (FRONTEND / "src/shared/lib/tauriClient.ts").read_text()
    lib_rs = (BACKEND / "src-tauri/src/lib.rs").read_text()

    invoked = set(re.findall(r'invoke<[^>]+>\(\s*"([a-z_]+)"', client_ts))
    assert len(invoked) >= 25, f"Expected >=25 IPC commands, found {len(invoked)}"
    for cmd in sorted(invoked):
        assert f"::{cmd}" in lib_rs, f"Frontend command '{cmd}' missing from tauri::generate_handler! in lib.rs"


def verify_file_and_function_documentation_rules() -> None:
    # verify_file_and_function_documentation_rules() verifies every script & function carries summary + connection comments
    # Called from: main() in backend/tests/verify_architecture_suite.py
    # Connects to: all .rs, .ts, .tsx, .sql, .sh, and .py files under backend/ and frontend/
    code_exts = {".rs", ".ts", ".tsx", ".sql", ".sh", ".py"}
    checked_files = 0
    for base in [BACKEND, FRONTEND]:
        for path in base.rglob("*"):
            if not path.is_file() or path.suffix not in code_exts:
                continue
            if "node_modules" in path.parts or "target" in path.parts or path.name.endswith(".d.ts"):
                continue
            text = path.read_text()
            checked_files += 1
            assert "FILE SUMMARY:" in text and "CONNECTIONS:" in text, (
                f"Missing mandatory FILE SUMMARY / CONNECTIONS header in {path.relative_to(ROOT)}"
            )
            if path.suffix in {".rs", ".ts", ".tsx", ".py"} and path.name != "ipc.ts" and not path.name.endswith("mod.rs"):
                if "fn " in text or "function " in text:
                    if "pub mod " in text and "fn " not in text:
                        continue
                    if path.name in {"vite.config.ts", "tailwind.config.js", "postcss.config.js"}:
                        continue
                    assert "Called from:" in text and "Connects to:" in text, (
                        f"Missing function-level Called from / Connects to comments in {path.relative_to(ROOT)}"
                    )
    assert checked_files >= 50, f"Expected >=50 documented source files, checked {checked_files}"


def main() -> int:
    # main() executes all 4 automated architectural and compliance verification checks
    # Called from: python3 CLI invocation
    # Connects to: verify_cargo_dependency_airgap, verify_sqlite_schemas_triggers_and_scrub,
    #   verify_ipc_command_parity, and verify_file_and_function_documentation_rules
    verify_cargo_dependency_airgap()
    print("[PASS] 1/4 Cargo 6-crate dependency DAG & Two-Lane airgap verified.")
    verify_sqlite_schemas_triggers_and_scrub()
    print("[PASS] 2/4 SQLite app.db + index.db DDL, FTS5 VACUUM safety, rename trigger, escaped LIKE, scrub & cascades verified.")
    verify_ipc_command_parity()
    print("[PASS] 3/4 Frontend <-> Backend Tauri v2 IPC command parity verified.")
    verify_file_and_function_documentation_rules()
    print("[PASS] 4/4 File-level and function-level summary & connection comments verified across codebase.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
