# GeneralBot Privacy Guarantee (User-Facing Statement)

GeneralBot is engineered around a structural two-lane privacy boundary:

1. **G1 — Your local files never reach network code:** File contents, file names, folder paths, metadata, chunks, embeddings, and anything derived from them (local summaries and local chat memories) stay strictly inside **Lane L (Local)**. They have no code path to any internet-capable module.
2. **G2 — Only your literal or confirmed web query leaves in Web searches:** When **Lane W (Web)** runs, only your literal typed question (or a query you explicitly confirm in the Query Preview box) and page-fetch URLs leave your device. Every outbound request is recorded in your local **Egress Log** inside the Privacy Dashboard.
3. **G3 — No cloud override for local files:** Cloud models such as Google Gemini operate exclusively in **Lane W** to summarize public web pages. There is no button or prompt that sends local file snippets to a cloud model.
4. **G4 — Zero telemetry or silent crash uploads:** GeneralBot sends zero analytics, telemetry, or automatic crash reports.

### Honest Limitations
* If you personally type private details directly into a Web search query, those typed words are sent to your chosen web search provider (enable **Strict Mode** in the Privacy Dashboard to preview every outgoing web query before it is sent).
* Third-party programs you choose to run externally (such as an external `stdio` MCP server or external Ollama installation) run with your user account's OS permissions; GeneralBot therefore restricts all MCP servers to **Lane W** and never passes local file data to them.
