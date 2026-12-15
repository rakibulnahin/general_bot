// ============================================================================
// FILE SUMMARY: Line-delimited JSON stdin/stdout protocol shared between the
// sandboxed `extractor-worker` binary and `lane-local` indexer.
// CONNECTIONS:
//   - Used by: crates/extractor-worker/src/{main,extractors}.rs.
//   - Mirrored in: crates/lane-local/src/indexer/extract_client.rs.
// ============================================================================

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractRequest {
    pub path: String,
    pub expected_fs_identity: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedSegment {
    pub location_type: String, // "lines" | "page" | "section" | "sheet" | "slide"
    pub line_start: Option<i64>,
    pub line_end: Option<i64>,
    pub page_num: Option<i64>,
    pub section_title: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractResponse {
    pub ok: bool,
    pub segments: Vec<ExtractedSegment>,
    pub error: Option<String>,
}
