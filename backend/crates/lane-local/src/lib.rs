// ============================================================================
// FILE SUMMARY: Crate root for `crates/lane-local` re-exporting air-gapped
// local search, indexing, path policy, filesystem identity, embeddings,
// 127.0.0.1 loopback LLM client, and built-in Lane L tools.
// CONNECTIONS:
//   - Submodules: embedder, fs_identity, hybrid_ranker, indexer, loopback_llm,
//     path_policy, tools.
//   - Imported by: src-tauri/src/** (NEVER by crates/lane-web or crates/egress).
// ============================================================================

pub mod embedder;
pub mod fs_identity;
pub mod hybrid_ranker;
pub mod indexer;
pub mod loopback_llm;
pub mod path_policy;
pub mod tools;
