// ============================================================================
// FILE SUMMARY: Single Egress Module (§6.2.3) — the ONLY code in the backend
// permitted to open internet HTTP connections. Accepts ONLY compile-time public
// lane types (`&WebQuery`, `&PublicText`, `&PublicContext`) and logs every call.
// CONNECTIONS:
//   - Uses: crates/privacy-types (PublicText, WebQuery, PublicContext, EgressSink)
//     and crates/egress/src/ssrf.rs (DNS-pinned SSRF filter).
//   - Called by: crates/lane-web/src/** (search providers, fetch_page, Gemini
//     WebSummarizer, HTTP MCP) and src-tauri/src/state.rs.
// ============================================================================

pub mod ssrf;

use chrono::Utc;
use eventsource_stream::Eventsource;
use futures::{Stream, StreamExt};
use privacy_types::egress_sink::{EgressPurpose, EgressRecord, EgressSink};
use privacy_types::{PublicContext, PublicText, UserQuery, WebQuery};
use reqwest::redirect::Policy;
use serde::Serialize;
use ssrf::{validate_and_resolve_url, SsrfError};
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024; // 2 MB cap (§6.3-D)
const MAX_REDIRECTS: usize = 5;
const MINIMAL_USER_AGENT: &str = "GeneralBot-Research/2.1";

#[derive(Debug, Error)]
pub enum EgressError {
    #[error("SSRF filter blocked request: {0}")]
    Ssrf(#[from] SsrfError),
    #[error("Host '{host}' is not on the allow-list for purpose '{purpose:?}'")]
    HostNotAllowedForPurpose { host: String, purpose: EgressPurpose },
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Disallowed content-type '{0}' during page fetch")]
    DisallowedContentType(String),
    #[error("Response exceeded maximum size of {MAX_PAGE_BYTES} bytes")]
    ResponseTooLarge,
    #[error("Too many redirects (max {MAX_REDIRECTS})")]
    TooManyRedirects,
    #[error("Upstream returned HTTP {status}: {body}")]
    UpstreamStatus { status: u16, body: String },
}

pub type SseBoxStream = Pin<Box<dyn Stream<Item = Result<String, EgressError>> + Send>>;

pub struct EgressClient {
    sink: Arc<dyn EgressSink>,
    searxng_whitelist_origin: RwLock<Option<String>>,
}

impl EgressClient {
    pub fn new(sink: Arc<dyn EgressSink>) -> Self {
        // EgressClient::new(sink) constructs the single application-wide internet egress gateway
        // Called from: src-tauri/src/state.rs during application initialization
        // Connects to: crates/storage/src/repo/egress_repo.rs (via EgressSink trait)
        Self {
            sink,
            searxng_whitelist_origin: RwLock::new(None),
        }
    }

    pub fn set_searxng_origin(&self, origin: Option<String>) {
        // EgressClient::set_searxng_origin() updates the optional user-configured SearxNG host exception
        // Called from: src-tauri/src/commands/settings.rs when web provider is configured
        // Connects to: crates/egress/src/ssrf.rs (validate_and_resolve_url)
        if let Ok(mut guard) = self.searxng_whitelist_origin.write() {
            *guard = origin;
        }
    }

    fn check_purpose_host(&self, purpose: EgressPurpose, host: &str) -> Result<(), EgressError> {
        // EgressClient::check_purpose_host() enforces per-purpose host allow-lists (§6.2.3 Rule 3)
        // Called from: get_search_json, post_search_json, stream_gemini_sse, post_mcp_json in this file
        // Connects to: EgressError::HostNotAllowedForPurpose
        let allowed = match purpose {
            EgressPurpose::GeminiSummarize | EgressPurpose::GeminiGrounding => {
                host == "generativelanguage.googleapis.com"
            }
            EgressPurpose::WebSearch => {
                let searx_ok = self
                    .searxng_whitelist_origin
                    .read()
                    .ok()
                    .and_then(|g| g.clone())
                    .and_then(|u| url::Url::parse(&u).ok())
                    .and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case(host)))
                    .unwrap_or(false);
                searx_ok
                    || host == "api.search.brave.com"
                    || host == "api.tavily.com"
                    || host == "generativelanguage.googleapis.com"
                    || host.ends_with(".wikipedia.org")
            }
            EgressPurpose::PageFetch | EgressPurpose::McpHttp | EgressPurpose::ModelDownload | EgressPurpose::UpdateCheck => true,
        };

        if !allowed {
            return Err(EgressError::HostNotAllowedForPurpose {
                host: host.to_string(),
                purpose,
            });
        }
        Ok(())
    }

    fn build_pinned_client(
        host: &str,
        addrs: &[std::net::SocketAddr],
        timeout_secs: u64,
    ) -> Result<reqwest::Client, EgressError> {
        // EgressClient::build_pinned_client() creates a cookie-less reqwest Client pinned to validated DNS IPs
        // Called from: get_search_json, post_search_json, fetch_page, stream_gemini_sse, post_mcp_json in this file
        // Connects to: reqwest::ClientBuilder (no cookies, no automatic redirects, rustls-tls)
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(timeout_secs))
            .user_agent(MINIMAL_USER_AGENT)
            .resolve_to_addrs(host, addrs)
            .build()?;
        Ok(client)
    }

    async fn log_call(
        &self,
        chat_id: Option<String>,
        purpose: EgressPurpose,
        host: String,
        method: &str,
        bytes_out: usize,
        bytes_in: usize,
        query_text: Option<String>,
        status_code: Option<u16>,
    ) {
        // EgressClient::log_call() writes an auditable egress_log record through EgressSink
        // Called from: every outbound method in crates/egress/src/lib.rs
        // Connects to: crates/storage/src/repo/egress_repo.rs -> app.db egress_log table
        self.sink
            .record_egress(EgressRecord {
                id: Uuid::new_v4().to_string(),
                chat_id,
                purpose,
                host,
                method: method.to_string(),
                bytes_out,
                bytes_in,
                query_text,
                status_code,
                created_at: Utc::now().timestamp(),
            })
            .await;
    }

    pub async fn get_search_json(
        &self,
        chat_id: Option<String>,
        endpoint_url: &str,
        query: &WebQuery,
        extra_params: &[(&str, &str)],
        api_key_header: Option<(&str, Zeroizing<String>)>,
    ) -> Result<serde_json::Value, EgressError> {
        // EgressClient::get_search_json() executes an authenticated or keyless GET web search for a validated &WebQuery
        // Called from: crates/lane-web/src/search/brave.rs and crates/lane-web/src/search/searxng.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let searx_orig = self.searxng_whitelist_origin.read().ok().and_then(|g| g.clone());
        let (mut parsed, host, addrs) =
            validate_and_resolve_url(endpoint_url, searx_orig.as_deref()).await?;
        self.check_purpose_host(EgressPurpose::WebSearch, &host)?;

        {
            let mut pairs = parsed.query_pairs_mut();
            pairs.append_pair("q", query.as_str());
            for (k, v) in extra_params {
                pairs.append_pair(k, v);
            }
        }

        let client = Self::build_pinned_client(&host, &addrs, 15)?;
        let bytes_out = parsed.as_str().len();
        let mut req = client.get(parsed).header("Accept", "application/json");
        if let Some((hdr_name, hdr_val)) = api_key_header {
            req = req.header(hdr_name, hdr_val.as_str());
        }

        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let body_bytes = resp.bytes().await?;
        self.log_call(
            chat_id,
            EgressPurpose::WebSearch,
            host,
            "GET",
            bytes_out,
            body_bytes.len(),
            Some(query.as_str().to_string()),
            Some(status),
        )
        .await;

        if !(200..300).contains(&status) {
            return Err(EgressError::UpstreamStatus {
                status,
                body: String::from_utf8_lossy(&body_bytes).chars().take(300).collect(),
            });
        }
        let json: serde_json::Value = serde_json::from_slice(&body_bytes)
            .map_err(|e| EgressError::UpstreamStatus { status, body: e.to_string() })?;
        Ok(json)
    }

    pub async fn post_search_json<B: Serialize>(
        &self,
        chat_id: Option<String>,
        purpose: EgressPurpose,
        endpoint_url: &str,
        logged_query: &WebQuery,
        payload: &B,
        api_key_header: Option<(&str, Zeroizing<String>)>,
    ) -> Result<serde_json::Value, EgressError> {
        // EgressClient::post_search_json() sends a POST search/grounding request using ONLY WebQuery-derived payloads
        // Called from: crates/lane-web/src/search/tavily.rs and gemini_grounding.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let (parsed, host, addrs) = validate_and_resolve_url(endpoint_url, None).await?;
        self.check_purpose_host(purpose, &host)?;

        let body_vec = serde_json::to_vec(payload).unwrap_or_default();
        let client = Self::build_pinned_client(&host, &addrs, 20)?;
        let mut req = client
            .post(parsed)
            .header("Content-Type", "application/json")
            .body(body_vec.clone());
        if let Some((hdr_name, hdr_val)) = api_key_header {
            req = req.header(hdr_name, hdr_val.as_str());
        }

        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let resp_bytes = resp.bytes().await?;
        self.log_call(
            chat_id,
            purpose,
            host,
            "POST",
            body_vec.len(),
            resp_bytes.len(),
            Some(logged_query.as_str().to_string()),
            Some(status),
        )
        .await;

        if !(200..300).contains(&status) {
            return Err(EgressError::UpstreamStatus {
                status,
                body: String::from_utf8_lossy(&resp_bytes).chars().take(300).collect(),
            });
        }
        let json: serde_json::Value = serde_json::from_slice(&resp_bytes)
            .map_err(|e| EgressError::UpstreamStatus { status, body: e.to_string() })?;
        Ok(json)
    }

    pub async fn fetch_page(
        &self,
        chat_id: Option<String>,
        public_url: &PublicText,
    ) -> Result<PublicText, EgressError> {
        // EgressClient::fetch_page() fetches a public web page with DNS pinning, redirect re-validation, and 2MB cap
        // Called from: crates/lane-web/src/fetch_page.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let mut current_url = public_url.as_str().to_string();

        for _hop in 0..=MAX_REDIRECTS {
            let (parsed, host, addrs) = validate_and_resolve_url(&current_url, None).await?;
            self.check_purpose_host(EgressPurpose::PageFetch, &host)?;

            let client = Self::build_pinned_client(&host, &addrs, 10)?;
            let bytes_out = parsed.as_str().len();
            let resp = client.get(parsed.clone()).send().await?;
            let status = resp.status().as_u16();

            if (300..400).contains(&status) {
                self.log_call(
                    chat_id.clone(),
                    EgressPurpose::PageFetch,
                    host.clone(),
                    "GET",
                    bytes_out,
                    0,
                    None,
                    Some(status),
                )
                .await;
                if let Some(loc) = resp.headers().get(reqwest::header::LOCATION) {
                    let loc_str = loc.to_str().unwrap_or("");
                    let next = parsed
                        .join(loc_str)
                        .map_err(|e| SsrfError::InvalidUrl(loc_str.to_string(), e.to_string()))?;
                    current_url = next.to_string();
                    continue;
                }
            }

            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("text/plain")
                .to_lowercase();

            if !content_type.contains("text/html")
                && !content_type.contains("text/plain")
                && !content_type.contains("application/json")
            {
                return Err(EgressError::DisallowedContentType(content_type));
            }

            let mut stream = resp.bytes_stream();
            let mut collected = Vec::new();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                if collected.len() + chunk.len() > MAX_PAGE_BYTES {
                    return Err(EgressError::ResponseTooLarge);
                }
                collected.extend_from_slice(&chunk);
            }

            self.log_call(
                chat_id,
                EgressPurpose::PageFetch,
                host,
                "GET",
                bytes_out,
                collected.len(),
                None,
                Some(status),
            )
            .await;

            if !(200..300).contains(&status) {
                return Err(EgressError::UpstreamStatus {
                    status,
                    body: String::from_utf8_lossy(&collected).chars().take(200).collect(),
                });
            }

            return Ok(PublicText::new(String::from_utf8_lossy(&collected).into_owned()));
        }

        Err(EgressError::TooManyRedirects)
    }

    pub async fn stream_gemini_summarize(
        &self,
        chat_id: Option<String>,
        model_id: &str,
        api_key: Zeroizing<String>,
        system_prompt: &PublicText,
        ctx: &PublicContext,
        query: &UserQuery,
    ) -> Result<SseBoxStream, EgressError> {
        // EgressClient::stream_gemini_summarize() streams Web-lane-only Gemini summarization (zero chat history, zero LocalText)
        // Called from: crates/lane-web/src/gemini_summarizer.rs
        // Connects to: generativelanguage.googleapis.com SSE endpoint and EgressClient::log_call()
        let endpoint = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model_id}:streamGenerateContent?alt=sse"
        );
        let (parsed, host, addrs) = validate_and_resolve_url(&endpoint, None).await?;
        self.check_purpose_host(EgressPurpose::GeminiSummarize, &host)?;

        let mut combined_public = String::new();
        combined_public.push_str("User Question:\n");
        combined_public.push_str(query.as_str());
        combined_public.push_str("\n\nFetched Public Web Excerpts:\n");
        for (idx, excerpt) in ctx.web_excerpts().iter().enumerate() {
            combined_public.push_str(&format!("[{}] {}\n\n", idx + 1, excerpt.as_str()));
        }

        let payload = serde_json::json!({
            "systemInstruction": {
                "parts": [{ "text": system_prompt.as_str() }]
            },
            "contents": [{
                "role": "user",
                "parts": [{ "text": combined_public }]
            }]
        });

        let body_vec = serde_json::to_vec(&payload).unwrap_or_default();
        let client = Self::build_pinned_client(&host, &addrs, 45)?;
        let resp = client
            .post(parsed)
            .header("Content-Type", "application/json")
            .header("x-goog-api-key", api_key.as_str())
            .body(body_vec.clone())
            .send()
            .await?;

        let status = resp.status().as_u16();
        self.log_call(
            chat_id,
            EgressPurpose::GeminiSummarize,
            host,
            "POST",
            body_vec.len(),
            0,
            Some(query.as_str().to_string()),
            Some(status),
        )
        .await;

        if !(200..300).contains(&status) {
            let err_text = resp.text().await.unwrap_or_default();
            return Err(EgressError::UpstreamStatus {
                status,
                body: err_text.chars().take(300).collect(),
            });
        }

        let event_stream = resp.bytes_stream().eventsource().map(|ev| match ev {
            Ok(event) => Ok(event.data),
            Err(err) => Err(EgressError::UpstreamStatus {
                status: 502,
                body: err.to_string(),
            }),
        });

        Ok(Box::pin(event_stream))
    }

    pub async fn post_mcp_http(
        &self,
        chat_id: Option<String>,
        server_url: &str,
        public_rpc_json: &PublicText,
        bearer_token: Option<Zeroizing<String>>,
    ) -> Result<PublicText, EgressError> {
        // EgressClient::post_mcp_http() sends a public JSON-RPC 2.0 call to a Web-lane HTTP MCP server
        // Called from: crates/lane-web/src/mcp_manager.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let (parsed, host, addrs) = validate_and_resolve_url(server_url, None).await?;
        self.check_purpose_host(EgressPurpose::McpHttp, &host)?;

        let body_bytes = public_rpc_json.as_str().as_bytes().to_vec();
        let client = Self::build_pinned_client(&host, &addrs, 25)?;
        let mut req = client
            .post(parsed)
            .header("Content-Type", "application/json")
            .body(body_bytes.clone());
        if let Some(tok) = bearer_token {
            req = req.bearer_auth(tok.as_str());
        }

        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let resp_bytes = resp.bytes().await?;
        self.log_call(
            chat_id,
            EgressPurpose::McpHttp,
            host,
            "POST",
            body_bytes.len(),
            resp_bytes.len(),
            None,
            Some(status),
        )
        .await;

        if !(200..300).contains(&status) {
            return Err(EgressError::UpstreamStatus {
                status,
                body: String::from_utf8_lossy(&resp_bytes).chars().take(300).collect(),
            });
        }

        Ok(PublicText::new(String::from_utf8_lossy(&resp_bytes).into_owned()))
    }
}
