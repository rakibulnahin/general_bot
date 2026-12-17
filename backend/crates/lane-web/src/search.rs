// ============================================================================
// FILE SUMMARY: Pluggable Web-lane search providers — featuring out-of-the-box
// FREE keyless DuckDuckGo Web Search (with sanitized HTML parsing, URL scheme
// validation, and Instant Answer + Wikipedia resilience fallback), plus optional
// user-configured Brave Search API, Tavily API, and Self-Hosted SearxNG.
// Accepts ONLY `&WebQuery` so local data can never leak into search queries.
// CONNECTIONS:
//   - Calls: crates/egress/src/lib.rs (`get_search_html`, `get_search_json`, `post_search_json`).
//   - Called by: src-tauri/src/orchestrator/engine.rs and src-tauri/src/commands/settings.rs.
// ============================================================================

use egress::{EgressClient, EgressError};
use privacy_types::egress_sink::EgressPurpose;
use privacy_types::{PublicText, WebQuery};
use scraper::{Html, Selector};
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
    DuckDuckGoFree,
    Brave { api_key: Zeroizing<String> },
    Searxng { base_url: String },
    Tavily { api_key: Zeroizing<String> },
    WikipediaKeyless,
}

impl WebProviderConfig {
    pub fn display_name(&self) -> &'static str {
        // WebProviderConfig::display_name() returns the user-facing search engine label for Provenance badges
        // Called from: src-tauri/src/orchestrator/engine.rs and src-tauri/src/commands/settings.rs
        // Connects to: WebProvenanceDto.provider in React UI
        match self {
            Self::DuckDuckGoFree => "DuckDuckGo (Free)",
            Self::Brave { .. } => "Brave Search API",
            Self::Searxng { .. } => "SearxNG",
            Self::Tavily { .. } => "Tavily Search API",
            Self::WikipediaKeyless => "Wikipedia (Free)",
        }
    }

    pub fn destination_host_label(&self) -> &'static str {
        // WebProviderConfig::destination_host_label() returns the outbound hostname for QueryPreviewModal & egress badges
        // Called from: src-tauri/src/orchestrator/engine.rs
        // Connects to: ChatStreamEvent::QueryPreview and EgressRecorded
        match self {
            Self::DuckDuckGoFree => "html.duckduckgo.com",
            Self::Brave { .. } => "api.search.brave.com",
            Self::Searxng { .. } => "configured SearxNG host",
            Self::Tavily { .. } => "api.tavily.com",
            Self::WikipediaKeyless => "en.wikipedia.org",
        }
    }
}

pub async fn execute_web_search(
    egress: &EgressClient,
    chat_id: Option<String>,
    provider: &WebProviderConfig,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // execute_web_search() dispatches a validated <=400-char &WebQuery to the selected search provider via EgressClient
    // Called from: src-tauri/src/orchestrator/engine.rs and test_web_search() in commands/settings.rs
    // Connects to: search_duckduckgo_free, search_brave, search_searxng, search_tavily, search_wikipedia in this file
    match provider {
        WebProviderConfig::DuckDuckGoFree => search_duckduckgo_free(egress, chat_id, query).await,
        WebProviderConfig::Brave { api_key } => {
            search_brave(egress, chat_id, api_key.clone(), query).await
        }
        WebProviderConfig::Searxng { base_url } => {
            search_searxng(egress, chat_id, base_url, query).await
        }
        WebProviderConfig::Tavily { api_key } => {
            search_tavily(egress, chat_id, api_key.clone(), query).await
        }
        WebProviderConfig::WikipediaKeyless => search_wikipedia(egress, chat_id, query).await,
    }
}

pub async fn search_duckduckgo_free(
    egress: &EgressClient,
    chat_id: Option<String>,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // search_duckduckgo_free() provides zero-key general web search with strict HTML/URL sanitization + Instant/Wiki fallback
    // Called from: execute_web_search() in crates/lane-web/src/search.rs and fallback path in engine.rs
    // Connects to: EgressClient::get_search_html() -> html.duckduckgo.com and parse_duckduckgo_html()
    let mut hits = Vec::new();

    if let Ok(raw_html) = egress
        .get_search_html(
            chat_id.clone(),
            "https://html.duckduckgo.com/html/",
            query,
            &[("kl", "wt-wt")],
        )
        .await
    {
        hits = parse_duckduckgo_html(raw_html.as_str());
    }

    if !hits.is_empty() {
        return Ok(hits);
    }

    // Resilient keyless fallback: DuckDuckGo Instant Answer JSON + Wikipedia Search API
    if let Ok(ddg_json) = egress
        .get_search_json(
            chat_id.clone(),
            "https://api.duckduckgo.com/",
            query,
            &[("format", "json"), ("no_html", "1"), ("skip_disambig", "1")],
            None,
        )
        .await
    {
        let abs_text = sanitize_untrusted_text(ddg_json["AbstractText"].as_str().unwrap_or(""), 380);
        let abs_url = ddg_json["AbstractURL"].as_str().unwrap_or("");
        let heading = sanitize_untrusted_text(ddg_json["Heading"].as_str().unwrap_or("DuckDuckGo Instant Answer"), 140);
        if !abs_text.is_empty() && is_safe_public_http_url(abs_url) {
            hits.push(WebSearchHit {
                title: PublicText::new(heading),
                url: PublicText::new(abs_url),
                snippet: PublicText::new(abs_text),
            });
        }
        if let Some(topics) = ddg_json["RelatedTopics"].as_array() {
            for item in topics.iter().take(4) {
                let txt = sanitize_untrusted_text(item["Text"].as_str().unwrap_or(""), 340);
                let url = item["FirstURL"].as_str().unwrap_or("");
                if !txt.is_empty() && is_safe_public_http_url(url) {
                    let title: String = txt.chars().take(72).collect();
                    hits.push(WebSearchHit {
                        title: PublicText::new(title),
                        url: PublicText::new(url),
                        snippet: PublicText::new(txt),
                    });
                }
            }
        }
    }

    if hits.len() < 3 {
        if let Ok(wiki_hits) = search_wikipedia(egress, chat_id, query).await {
            for wh in wiki_hits {
                if hits.len() >= 5 {
                    break;
                }
                if !hits.iter().any(|existing| existing.url.as_str() == wh.url.as_str()) {
                    hits.push(wh);
                }
            }
        }
    }

    Ok(hits)
}

fn parse_duckduckgo_html(raw_html: &str) -> Vec<WebSearchHit> {
    // parse_duckduckgo_html() extracts organic result titles, validated destination URLs, and sanitized plain-text snippets
    // Called from: search_duckduckgo_free() in crates/lane-web/src/search.rs
    // Connects to: scraper::Html DOM parser and unwrap_ddg_redirect_url()
    let doc = Html::parse_document(raw_html);
    let (Ok(res_sel), Ok(title_sel), Ok(snip_sel)) = (
        Selector::parse(".result, .web-result"),
        Selector::parse("a.result__a"),
        Selector::parse(".result__snippet"),
    ) else {
        return Vec::new();
    };

    let mut hits = Vec::new();
    for node in doc.select(&res_sel) {
        if hits.len() >= 6 {
            break;
        }
        // Skip sponsored ad blocks
        if let Some(cls) = node.value().attr("class") {
            if cls.contains("result--ad") {
                continue;
            }
        }
        let Some(a_el) = node.select(&title_sel).next() else {
            continue;
        };
        let raw_href = a_el.value().attr("href").unwrap_or("");
        let Some(clean_url) = unwrap_ddg_redirect_url(raw_href) else {
            continue;
        };
        if !is_safe_public_http_url(&clean_url) {
            continue;
        }

        let raw_title: String = a_el.text().collect::<Vec<_>>().join(" ");
        let clean_title = sanitize_untrusted_text(&raw_title, 160);
        if clean_title.is_empty() {
            continue;
        }

        let raw_snip: String = node
            .select(&snip_sel)
            .next()
            .map(|s| s.text().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let clean_snip = sanitize_untrusted_text(&raw_snip, 380);

        if !hits.iter().any(|h: &WebSearchHit| h.url.as_str() == clean_url) {
            hits.push(WebSearchHit {
                title: PublicText::new(clean_title),
                url: PublicText::new(clean_url),
                snippet: PublicText::new(clean_snip),
            });
        }
    }

    hits
}

fn unwrap_ddg_redirect_url(raw_href: &str) -> Option<String> {
    // unwrap_ddg_redirect_url() extracts and percent-decodes the real target URL from DuckDuckGo's /l/?uddg=... wrapper
    // Called from: parse_duckduckgo_html() in crates/lane-web/src/search.rs
    // Connects to: percent_decode_str() and is_safe_public_http_url()
    let trimmed = raw_href.trim();
    if trimmed.is_empty() || trimmed.contains("duckduckgo.com/y.js") || trimmed.contains("ad_provider=") {
        return None;
    }
    if let Some(idx) = trimmed.find("uddg=") {
        let after = &trimmed[idx + 5..];
        let encoded = after.split('&').next().unwrap_or(after);
        let decoded = percent_decode_str(encoded);
        if decoded.starts_with("https://") || decoded.starts_with("http://") {
            return Some(decoded);
        }
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return Some(trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    None
}

fn percent_decode_str(input: &str) -> String {
    // percent_decode_str() decodes RFC 3986 %XX byte sequences into valid UTF-8
    // Called from: unwrap_ddg_redirect_url() in crates/lane-web/src/search.rs
    // Connects to: WebSearchHit.url validation
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_safe_public_http_url(url_str: &str) -> bool {
    // is_safe_public_http_url() rejects non-http(s) schemes, credentials, localhost, and private IP literals in search hits
    // Called from: search_duckduckgo_free() and parse_duckduckgo_html() in crates/lane-web/src/search.rs
    // Connects to: downstream SSRF-pinned fetch_page() and browser opener
    let lower = url_str.trim().to_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return false;
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or("");
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".local")
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host == "0.0.0.0"
        || host.starts_with('[')
    {
        return false;
    }
    host.contains('.')
}

fn sanitize_untrusted_text(raw: &str, max_chars: usize) -> String {
    // sanitize_untrusted_text() strips HTML tags, control/zero-width characters, and collapses whitespace on untrusted web text
    // Called from: search_duckduckgo_free(), parse_duckduckgo_html(), search_brave(), search_searxng(), search_tavily(), search_wikipedia()
    // Connects to: PublicText snippet/title constructors
    let no_tags = strip_inline_html_tags(raw);
    no_tags
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    *c,
                    '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{202A}'..='\u{202E}'
                )
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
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
            let title = sanitize_untrusted_text(item["title"].as_str().unwrap_or("Web Result"), 160);
            let url = item["url"].as_str().unwrap_or("");
            let desc = sanitize_untrusted_text(item["description"].as_str().unwrap_or(""), 380);
            if is_safe_public_http_url(url) {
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
            let title = sanitize_untrusted_text(item["title"].as_str().unwrap_or("SearxNG Result"), 160);
            let url = item["url"].as_str().unwrap_or("");
            let content = sanitize_untrusted_text(item["content"].as_str().unwrap_or(""), 380);
            if is_safe_public_http_url(url) {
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
            let title = sanitize_untrusted_text(item["title"].as_str().unwrap_or("Tavily Result"), 160);
            let url = item["url"].as_str().unwrap_or("");
            let content = sanitize_untrusted_text(item["content"].as_str().unwrap_or(""), 380);
            if is_safe_public_http_url(url) {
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

async fn search_wikipedia(
    egress: &EgressClient,
    chat_id: Option<String>,
    query: &WebQuery,
) -> Result<Vec<WebSearchHit>, EgressError> {
    // search_wikipedia() provides keyless out-of-the-box public encyclopedia lookup via Wikipedia API (§6.7-C)
    // Called from: execute_web_search() and search_duckduckgo_free() fallback in crates/lane-web/src/search.rs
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
            let title = sanitize_untrusted_text(item["title"].as_str().unwrap_or("Wikipedia"), 160);
            let raw_snippet = item["snippet"].as_str().unwrap_or("");
            let clean_snippet = sanitize_untrusted_text(raw_snippet, 380);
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
    // strip_inline_html_tags() removes inline HTML tags from search snippets
    // Called from: sanitize_untrusted_text() in crates/lane-web/src/search.rs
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
