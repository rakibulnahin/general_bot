// ============================================================================
// FILE SUMMARY: Pluggable Web-lane search providers (Brave Search API, SearxNG,
// Tavily, Gemini Grounding, and keyless Wikipedia fallback) accepting ONLY `&WebQuery`.
// CONNECTIONS:
//   - Calls: crates/egress/src/lib.rs (`EgressClient::get_search_json` / `post_search_json`).
//   - Called by: src-tauri/src/orchestrator/engine.rs during Lane W and Hybrid turns.
// ============================================================================

use egress::{EgressClient, EgressError};
use privacy_types::egress_sink::EgressPurpose;
use privacy_types::{PublicText, WebQuery};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchHit {
    pub title: PublicText,
    pub url: PublicText,
    pub snippet: PublicText,
}

#[derive(Debug, Clone)]
pub enum WebProviderConfig {
    Brave { api_key: Zeroizing<String> },
    Searxng { base_url: String },
    Tavily { api_key: Zeroizing<String> },
    GeminiGrounding {
        api_key: Zeroizing<String>,
        model_id: String,
    },
    WikipediaKeyless,
}

pub async fn execute_web_search(
    egress: &EgressClient,
    chat_id: Option<String>,
    provider: &WebProviderConfig,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // execute_web_search() dispatches a validated <=400-char &WebQuery to the configured search provider via EgressClient
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: search_brave, search_searxng, search_tavily, search_gemini_grounding, search_wikipedia in this file
    match provider {
        WebProviderConfig::Brave { api_key } => {
            search_brave(egress, chat_id, api_key.clone(), query).await
        }
        WebProviderConfig::Searxng { base_url } => {
            search_searxng(egress, chat_id, base_url, query).await
        }
        WebProviderConfig::Tavily { api_key } => {
            search_tavily(egress, chat_id, api_key.clone(), query).await
        }
        WebProviderConfig::GeminiGrounding { api_key, model_id } => {
            search_gemini_grounding(egress, chat_id, api_key.clone(), model_id, query).await
        }
        WebProviderConfig::WikipediaKeyless => search_wikipedia(egress, chat_id, query).await,
    }
}

async fn search_brave(
    egress: &EgressClient,
    chat_id: Option<String>,
    api_key: Zeroizing<String>,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // search_brave() queries Brave Search API using X-Subscription-Token stored in OS Keychain
    // Called from: execute_web_search() in crates/lane-web/src/search.rs
    // Connects to: EgressClient::get_search_json() -> api.search.brave.com
    let json = egress
        .get_search_json(
            chat_id,
            "https://api.search.brave.com/res/v1/web/search",
            query,
            &[("count", "5")],
            Some(("X-Subscription-Token", api_key)),
        )
        .await?;

    let mut hits = Vec::new();
    if let Some(arr) = json["web"]["results"].as_array() {
        for item in arr.iter().take(5) {
            let title = item["title"].as_str().unwrap_or("Web Result");
            let url = item["url"].as_str().unwrap_or("");
            let desc = item["description"].as_str().unwrap_or("");
            if url.starts_with("http") {
                hits.push(WebSearchHit {
                    title: PublicText::new(title),
                    url: PublicText::new(url),
                    snippet: PublicText::new(desc),
                });
            }
        }
    }
    Ok(hits)
}

async fn search_searxng(
    egress: &EgressClient,
    chat_id: Option<String>,
    base_url: &str,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // search_searxng() queries a user-supplied SearxNG instance JSON endpoint (§6.7-C)
    // Called from: execute_web_search() in crates/lane-web/src/search.rs
    // Connects to: EgressClient::get_search_json() -> {base_url}/search
    let endpoint = format!("{}/search", base_url.trim_end_matches('/'));
    let json = egress
        .get_search_json(chat_id, &endpoint, query, &[("format", "json")], None)
        .await?;

    let mut hits = Vec::new();
    if let Some(arr) = json["results"].as_array() {
        for item in arr.iter().take(5) {
            let title = item["title"].as_str().unwrap_or("SearxNG Result");
            let url = item["url"].as_str().unwrap_or("");
            let content = item["content"].as_str().unwrap_or("");
            if url.starts_with("http") {
                hits.push(WebSearchHit {
                    title: PublicText::new(title),
                    url: PublicText::new(url),
                    snippet: PublicText::new(content),
                });
            }
        }
    }
    Ok(hits)
}

async fn search_tavily(
    egress: &EgressClient,
    chat_id: Option<String>,
    api_key: Zeroizing<String>,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // search_tavily() queries Tavily search API with Authorization Bearer header
    // Called from: execute_web_search() in crates/lane-web/src/search.rs
    // Connects to: EgressClient::post_search_json() -> api.tavily.com
    let body = serde_json::json!({
        "query": query.as_str(),
        "max_results": 5
    });
    let bearer = Zeroizing::new(format!("Bearer {}", api_key.as_str()));
    let json = egress
        .post_search_json(
            chat_id,
            EgressPurpose::WebSearch,
            "https://api.tavily.com/search",
            query,
            &body,
            Some(("Authorization", bearer)),
        )
        .await?;

    let mut hits = Vec::new();
    if let Some(arr) = json["results"].as_array() {
        for item in arr.iter().take(5) {
            let title = item["title"].as_str().unwrap_or("Tavily Result");
            let url = item["url"].as_str().unwrap_or("");
            let content = item["content"].as_str().unwrap_or("");
            if url.starts_with("http") {
                hits.push(WebSearchHit {
                    title: PublicText::new(title),
                    url: PublicText::new(url),
                    snippet: PublicText::new(content),
                });
            }
        }
    }
    Ok(hits)
}

async fn search_gemini_grounding(
    egress: &EgressClient,
    chat_id: Option<String>,
    api_key: Zeroizing<String>,
    model_id: &str,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // search_gemini_grounding() executes Google Search grounding via Gemini API in Web lane ONLY
    // Called from: execute_web_search() in crates/lane-web/src/search.rs
    // Connects to: EgressClient::post_search_json() -> generativelanguage.googleapis.com
    let effective_model = if model_id.trim().is_empty() {
        "gemini-2.5-flash"
    } else {
        model_id
    };
    let endpoint = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{effective_model}:generateContent"
    );
    let body = serde_json::json!({
        "contents": [{ "role": "user", "parts": [{ "text": query.as_str() }] }],
        "tools": [{ "google_search": {} }]
    });

    let json = egress
        .post_search_json(
            chat_id,
            EgressPurpose::GeminiGrounding,
            &endpoint,
            query,
            &body,
            Some(("x-goog-api-key", api_key)),
        )
        .await?;

    let mut hits = Vec::new();
    let cand = &json["candidates"][0];
    let text_summary = cand["content"]["parts"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string();

    if let Some(chunks) = cand["groundingMetadata"]["groundingChunks"].as_array() {
        for ch in chunks.iter().take(5) {
            let uri = ch["web"]["uri"].as_str().unwrap_or("");
            let title = ch["web"]["title"].as_str().unwrap_or("Grounded Web Source");
            if uri.starts_with("http") {
                hits.push(WebSearchHit {
                    title: PublicText::new(title),
                    url: PublicText::new(uri),
                    snippet: PublicText::new(text_summary.chars().take(420).collect::<String>()),
                });
            }
        }
    }
    Ok(hits)
}

async fn search_wikipedia(
    egress: &EgressClient,
    chat_id: Option<String>,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // search_wikipedia() provides keyless out-of-the-box public web lookup via Wikipedia API (§6.7-C)
    // Called from: execute_web_search() in crates/lane-web/src/search.rs
    // Connects to: EgressClient::get_search_json() -> en.wikipedia.org
    let json = egress
        .get_search_json(
            chat_id,
            "https://en.wikipedia.org/w/api.php",
            query,
            &[
                ("action", "query"),
                ("list", "search"),
                ("srsearch", query.as_str()),
                ("utf8", "1"),
                ("format", "json"),
            ],
            None,
        )
        .await?;

    let mut hits = Vec::new();
    if let Some(arr) = json["query"]["search"].as_array() {
        for item in arr.iter().take(5) {
            let title = item["title"].as_str().unwrap_or("Wikipedia");
            let raw_snippet = item["snippet"].as_str().unwrap_or("");
            let clean_snippet = strip_inline_html_tags(raw_snippet);
            let slug = title.replace(' ', "_");
            let url = format!("https://en.wikipedia.org/wiki/{slug}");
            hits.push(WebSearchHit {
                title: PublicText::new(title),
                url: PublicText::new(url),
                snippet: PublicText::new(clean_snippet),
            });
        }
    }
    Ok(hits)
}

fn strip_inline_html_tags(input: &str) -> String {
    // strip_inline_html_tags() removes `<span class="searchmatch">` tags from Wikipedia snippets
    // Called from: search_wikipedia() in crates/lane-web/src/search.rs
    // Connects to: WebSearchHit.snippet PublicText
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}
