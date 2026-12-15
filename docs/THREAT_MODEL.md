# GeneralBot Threat Model (v2.1)

This living threat model mirrors Appendix A of `../architecture.md` and governs every crate inside `../backend/` and every UI component inside `../frontend/`.

| # | Threat | Vector | Structural Mitigation | Crate / File Enforcing |
| :-: | :--- | :--- | :--- | :--- |
| 1 | Local data leaked to cloud LLM | Gemini HTTP payload | Compile-time `LocalText` ≠ `PublicText`; Gemini implements `WebSummarizer` only | `backend/crates/privacy-types/src/lib.rs`, `backend/crates/lane-web/src/gemini_summarizer.rs` |
| 2 | Local data leaked into search query | LLM-rewritten query | `WebQuery` requires literal `UserQuery`, `PublicContext` rewrite, or user-clicked `ApprovedPreviewToken` (≤ 400 chars) | `backend/crates/privacy-types/src/lib.rs`, `backend/src-tauri/src/orchestrator/lane_router.rs` |
| 3 | WebView exfiltration | Remote Markdown image/link, XSS | Strict air-gapped CSP (`img-src 'self' data:`), `rehype-sanitize`, remote image drop, verified-URL-only links | `backend/src-tauri/tauri.conf.json`, `frontend/src/shared/lib/safeMarkdown.ts` |
| 4 | MCP / extension exfiltration | `stdio` or HTTP MCP server | `ToolManifest` rejects `reads_local && network`; MCP tools forced to `Lane::Web` + Trust Modal | `backend/crates/privacy-types/src/manifest.rs`, `backend/crates/lane-web/src/mcp_manager.rs` |
| 5 | Prompt injection (files & web) | Hostile instructions in PDFs/HTML | Lane L has zero network crates; Lane W has zero `storage`/`lane-local` dependency; `set_path_guardrail` is tighten-only | `backend/Cargo.toml`, `backend/deny.toml` |
| 6 | SSRF / local network probing | `fetch_page` targeting RFC1918 / metadata | Custom DNS resolution + IP range block + validated IP pinning on every redirect | `backend/crates/egress/src/ssrf.rs` |
| 7 | Malicious file parsing | Crafted PDF/DOCX/XLSX/ZIP bomb | Out-of-process `extractor-worker` binary with wall-clock, entry-count, compression-ratio, and output caps | `backend/crates/extractor-worker/src/limits.rs` |
| 8 | Executable launch via citation Open | `.exe`, `.sh`, `.app`, `.bat` in index | `open_source` takes opaque `sourceId`; executables/scripts are strictly Reveal-only | `backend/src-tauri/src/commands/window.rs` |
| 9 | Path rule bypass | Symlinks, hardlinks, Unicode NFD/NFC, TOCTOU | `dunce` canonicalization + NFC + `caseless` folding + `(volume, inode)` `fs_identity` + open-then-verify | `backend/crates/lane-local/src/path_policy.rs`, `backend/crates/lane-local/src/fs_identity.rs` |
| 10 | Derived-data persistence after Deny | Summaries, memories, prior answers | Origin tags + split `summary_public`/`summary_local` + `scrub.rs` retroactive wipe | `backend/crates/storage/src/scrub.rs` |
