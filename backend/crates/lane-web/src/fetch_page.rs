// ============================================================================
// FILE SUMMARY: Cookie-less, SSRF-safe public web page fetcher & HTML readable
// text extractor (§6.3-D) wrapping untrusted page text in `PublicText`.
// CONNECTIONS:
//   - Calls: crates/egress/src/lib.rs (`EgressClient::fetch_page`).
//   - Called by: src-tauri/src/orchestrator/engine.rs during Web research turns.
// ============================================================================

use egress::{EgressClient, EgressError};
use privacy_types::PublicText;
use scraper::{Html, Selector};

const MAX_EXTRACTED_CHARS: usize = 4_000;

pub async fn fetch_and_extract_page(
    egress: &EgressClient,
    chat_id: Option<String>,
    url: &PublicText,
) -> Result<PublicText, EgressError> {
    // fetch_and_extract_page() fetches URL via SSRF-safe EgressClient and extracts readable paragraphs
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: EgressClient::fetch_page() in crates/egress/src/lib.rs and html_to_readable_text()
    let raw_html = egress.fetch_page(chat_id, url).await?;
    let readable = html_to_readable_text(raw_html.as_str());
    Ok(PublicText::new(readable))
}

pub fn html_to_readable_text(raw_html: &str) -> String {
    // html_to_readable_text() parses visible paragraph/heading elements while ignoring scripts and styles
    // Called from: fetch_and_extract_page() in crates/lane-web/src/fetch_page.rs
    // Connects to: scraper::Html DOM selector
    let document = Html::parse_document(raw_html);
    let Ok(sel) = Selector::parse("article p, main p, h1, h2, h3, p, li") else {
        return raw_html.chars().take(MAX_EXTRACTED_CHARS).collect();
    };

    let mut buffer = String::new();
    for el in document.select(&sel) {
        let line = el
            .text()
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if line.len() >= 25 {
            buffer.push_str(&line);
            buffer.push('\n');
            if buffer.len() >= MAX_EXTRACTED_CHARS {
                break;
            }
        }
    }

    if buffer.trim().is_empty() {
        raw_html
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_EXTRACTED_CHARS)
            .collect()
    } else {
        buffer.chars().take(MAX_EXTRACTED_CHARS).collect()
    }
}
