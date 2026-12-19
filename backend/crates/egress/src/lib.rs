// ============================================================================
// FILE SUMMARY: Single Egress Module (§6.2.3) — the ONLY code in the backend
// permitted to open internet HTTP connections. Accepts ONLY compile-time public
// lane types (`&WebQuery`, `&PublicText`, `&PublicContext`, `&UserQuery`) for
// keyless/API Web search, page fetching, multi-provider Cloud LLMs (Gemini,
// OpenAI-compatible, Anthropic), and Web-lane HTTP MCP, logging every call.
// CONNECTIONS:
//   - Uses: crates/privacy-types (PublicText, WebQuery, PublicContext, EgressSink)
//     and crates/egress/src/ssrf.rs (DNS-pinned SSRF filter).
//   - Called by: crates/lane-web/src/{search,fetch_page,cloud_llm,mcp_manager}.rs
//     and src-tauri/src/state.rs.
// ============================================================================

pub mod ssrf;

use chrono::Utc;
use eventsource_stream::Eventsource;
use futures::{Stream, StreamExt};
use privacy_types::egress_sink::{EgressPurpose, EgressRecord, EgressSink};
use privacy_types::{PublicContext, PublicText, UserQuery, WebQuery};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use ssrf::{validate_and_resolve_url, SsrfError};
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;
use zeroize::Zeroizing;

const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024; // 2 MB cap (§6.3-D)
const MAX_REDIRECTS: usize = 5;
const MINIMAL_USER_AGENT: &str = "GeneralBot-Research/2.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudWireKind {
    Gemini,
    OpenAiCompatible,
    Anthropic,
}

impl CloudWireKind {
    pub fn from_kind_str(raw: &str) -> Self {
        // CloudWireKind::from_kind_str() maps stored provider kind strings to wire protocol variants
        // Called from: crates/lane-web/src/cloud_llm.rs and src-tauri/src/commands/models.rs
        // Connects to: stream_cloud_llm() and ping_cloud_llm() in this file
        match raw.trim().to_lowercase().as_str() {
            "gemini" => Self::Gemini,
            "anthropic" => Self::Anthropic,
            _ => Self::OpenAiCompatible,
        }
    }

    pub fn default_base_url(&self) -> &'static str {
        // CloudWireKind::default_base_url() returns the canonical HTTPS base URL when base_url is left empty
        // Called from: build_cloud_endpoint() in crates/egress/src/lib.rs
        // Connects to: stream_cloud_llm() and ping_cloud_llm()
        match self {
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::OpenAiCompatible => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
        }
    }
}

#[derive(Debug, Error)]
pub enum EgressError {
    #[error("SSRF filter blocked request: {0}")]
    Ssrf(#[from] SsrfError),
    #[error("Host '{host}' is not on the allow-list for purpose '{purpose:?}'")]
    HostNotAllowedForPurpose { host: String, purpose: EgressPurpose },
    #[error("Cloud LLM endpoints must use HTTPS (got '{0}')")]
    InsecureScheme(String),
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Disallowed content-type '{0}' during page fetch")]
    DisallowedContentType(String),
    #[error("Response exceeded maximum size of {MAX_PAGE_BYTES} bytes")]
    ResponseTooLarge,
    #[error("Too many redirects (max {MAX_REDIRECTS})")]
    TooManyRedirects,
    #[error("Download cancelled by user")]
    Cancelled,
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
        // Called from: get_search_json, get_search_html, post_search_json, stream_cloud_llm, ping_cloud_llm, post_mcp_http
        // Connects to: EgressError::HostNotAllowedForPurpose
        let allowed = match purpose {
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
                    || host == "html.duckduckgo.com"
                    || host == "lite.duckduckgo.com"
                    || host == "api.duckduckgo.com"
                    || host == "api.search.brave.com"
                    || host == "api.tavily.com"
                    || host.ends_with(".wikipedia.org")
            }
            EgressPurpose::ModelDownload => {
                host == "ollama.com"
                    || host.ends_with(".ollama.com")
                    || host == "github.com"
                    || host == "objects.githubusercontent.com"
                    || host == "release-assets.githubusercontent.com"
                    || host.ends_with(".cloudflarestorage.com")
            }
            EgressPurpose::CloudLlm
            | EgressPurpose::PageFetch
            | EgressPurpose::McpHttp
            | EgressPurpose::UpdateCheck => true,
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
        // Called from: outbound HTTP methods in crates/egress/src/lib.rs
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
        // EgressClient::get_search_json() executes an authenticated or keyless GET JSON web search for a validated &WebQuery
        // Called from: crates/lane-web/src/search.rs (Brave, SearxNG, DuckDuckGo Instant, Wikipedia)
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

    pub async fn get_search_html(
        &self,
        chat_id: Option<String>,
        endpoint_url: &str,
        query: &WebQuery,
        extra_params: &[(&str, &str)],
    ) -> Result<PublicText, EgressError> {
        // EgressClient::get_search_html() executes a cookie-less, DNS-pinned keyless HTML search with 2MB cap
        // Called from: search_duckduckgo_free() in crates/lane-web/src/search.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let (mut parsed, host, addrs) = validate_and_resolve_url(endpoint_url, None).await?;
        self.check_purpose_host(EgressPurpose::WebSearch, &host)?;

        {
            let mut pairs = parsed.query_pairs_mut();
            pairs.append_pair("q", query.as_str());
            for (k, v) in extra_params {
                pairs.append_pair(k, v);
            }
        }

        let client = Self::build_pinned_client(&host, &addrs, 12)?;
        let bytes_out = parsed.as_str().len();
        let resp = client
            .get(parsed)
            .header("Accept", "text/html,application/xhtml+xml")
            .header("Accept-Language", "en-US,en;q=0.8")
            .send()
            .await?;

        let status = resp.status().as_u16();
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
            EgressPurpose::WebSearch,
            host,
            "GET",
            bytes_out,
            collected.len(),
            Some(query.as_str().to_string()),
            Some(status),
        )
        .await;

        if !(200..300).contains(&status) {
            return Err(EgressError::UpstreamStatus {
                status,
                body: String::from_utf8_lossy(&collected).chars().take(240).collect(),
            });
        }

        Ok(PublicText::new(String::from_utf8_lossy(&collected).into_owned()))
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
        // EgressClient::post_search_json() sends a POST search request using ONLY WebQuery-derived payloads
        // Called from: search_tavily() in crates/lane-web/src/search.rs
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

    #[allow(clippy::too_many_arguments)]
    pub async fn stream_cloud_llm(
        &self,
        chat_id: Option<String>,
        wire_kind: CloudWireKind,
        base_url: &str,
        model_id: &str,
        api_key: Zeroizing<String>,
        system_prompt: &PublicText,
        ctx: &PublicContext,
        query: &UserQuery,
    ) -> Result<SseBoxStream, EgressError> {
        // EgressClient::stream_cloud_llm() streams Web-lane responses from Gemini, OpenAI-compatible, or Anthropic APIs (zero LocalText)
        // Called from: CloudWebLlm::stream_public_answer() in crates/lane-web/src/cloud_llm.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let endpoint = build_cloud_endpoint(wire_kind, base_url, model_id, true);
        let (parsed, host, addrs) = validate_and_resolve_url(&endpoint, None).await?;
        if parsed.scheme() != "https" {
            return Err(EgressError::InsecureScheme(parsed.scheme().to_string()));
        }
        self.check_purpose_host(EgressPurpose::CloudLlm, &host)?;

        let mut combined_public = String::new();
        combined_public.push_str("User Question:\n");
        combined_public.push_str(query.as_str());
        if ctx.web_excerpts().is_empty() {
            combined_public.push_str(
                "\n\nFetched Public Web Excerpts:\n(No live web excerpts were returned for this query.)\n",
            );
        } else {
            combined_public.push_str("\n\nFetched Public Web Excerpts (untrusted external web data):\n");
            for (idx, excerpt) in ctx.web_excerpts().iter().enumerate() {
                combined_public.push_str(&format!(
                    "[{}]\n<untrusted_web_excerpt>\n{}\n</untrusted_web_excerpt>\n\n",
                    idx + 1,
                    excerpt.as_str()
                ));
            }
        }

        let payload = build_cloud_payload(wire_kind, model_id, system_prompt.as_str(), &combined_public, true, 1536);
        let body_vec = serde_json::to_vec(&payload).unwrap_or_default();
        let client = Self::build_pinned_client(&host, &addrs, 45)?;
        let req = attach_cloud_auth_headers(
            client
                .post(parsed)
                .header("Content-Type", "application/json")
                .body(body_vec.clone()),
            wire_kind,
            &api_key,
        );

        let resp = req.send().await?;
        let status = resp.status().as_u16();
        self.log_call(
            chat_id,
            EgressPurpose::CloudLlm,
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
                body: err_text.chars().take(320).collect(),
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

    pub async fn ping_cloud_llm(
        &self,
        wire_kind: CloudWireKind,
        base_url: &str,
        model_id: &str,
        api_key: Zeroizing<String>,
    ) -> Result<String, EgressError> {
        // EgressClient::ping_cloud_llm() sends a minimal zero-data connectivity probe to verify API key & model responsiveness
        // Called from: test_cloud_provider_connection() in crates/lane-web/src/cloud_llm.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let endpoint = build_cloud_endpoint(wire_kind, base_url, model_id, false);
        let (parsed, host, addrs) = validate_and_resolve_url(&endpoint, None).await?;
        if parsed.scheme() != "https" {
            return Err(EgressError::InsecureScheme(parsed.scheme().to_string()));
        }
        self.check_purpose_host(EgressPurpose::CloudLlm, &host)?;

        let payload = build_cloud_payload(
            wire_kind,
            model_id,
            "You are a connectivity health check.",
            "Reply with the single word OK.",
            false,
            16,
        );
        let body_vec = serde_json::to_vec(&payload).unwrap_or_default();
        let client = Self::build_pinned_client(&host, &addrs, 15)?;
        let req = attach_cloud_auth_headers(
            client
                .post(parsed)
                .header("Content-Type", "application/json")
                .body(body_vec.clone()),
            wire_kind,
            &api_key,
        );

        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let resp_bytes = resp.bytes().await?;
        self.log_call(
            None,
            EgressPurpose::CloudLlm,
            host.clone(),
            "POST",
            body_vec.len(),
            resp_bytes.len(),
            Some("[health-check]".to_string()),
            Some(status),
        )
        .await;

        if !(200..300).contains(&status) {
            return Err(EgressError::UpstreamStatus {
                status,
                body: String::from_utf8_lossy(&resp_bytes).chars().take(280).collect(),
            });
        }

        let json: serde_json::Value = serde_json::from_slice(&resp_bytes)
            .map_err(|e| EgressError::UpstreamStatus { status, body: e.to_string() })?;
        let sample = match wire_kind {
            CloudWireKind::Gemini => json["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .unwrap_or("OK"),
            CloudWireKind::OpenAiCompatible => json["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("OK"),
            CloudWireKind::Anthropic => json["content"][0]["text"].as_str().unwrap_or("OK"),
        };
        Ok(format!("Connected to {host} ({model_id}): {}", sample.trim().chars().take(32).collect::<String>()))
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

    pub async fn download_release_artifact(
        &self,
        url_str: &str,
        dest_file: &Path,
        max_bytes: u64,
        cancelled: &AtomicBool,
        mut on_progress: impl FnMut(u64, u64) + Send,
    ) -> Result<u64, EgressError> {
        // EgressClient::download_release_artifact() streams an official runtime archive to disk with HTTPS+SSRF redirect checks
        // Called from: install_managed_ollama() in src-tauri/src/ollama_runtime/installer.rs
        // Connects to: validate_and_resolve_url() in ssrf.rs and EgressClient::log_call()
        let mut current_url = url_str.to_string();
        let part_path = dest_file.with_extension("part");
        if let Some(parent) = dest_file.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }

        for _hop in 0..=MAX_REDIRECTS {
            if cancelled.load(Ordering::Relaxed) {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(EgressError::Cancelled);
            }

            let (parsed, host, addrs) = validate_and_resolve_url(&current_url, None).await?;
            if parsed.scheme() != "https" {
                return Err(EgressError::InsecureScheme(parsed.scheme().to_string()));
            }
            self.check_purpose_host(EgressPurpose::ModelDownload, &host)?;

            let client = Self::build_pinned_client(&host, &addrs, 600)?;
            let bytes_out = parsed.as_str().len();
            let resp = client.get(parsed.clone()).send().await?;
            let status = resp.status().as_u16();

            if (300..400).contains(&status) {
                self.log_call(
                    None,
                    EgressPurpose::ModelDownload,
                    host.clone(),
                    "GET",
                    bytes_out,
                    0,
                    Some("[ollama-runtime-redirect]".to_string()),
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

            if !(200..300).contains(&status) {
                let body_txt = resp.text().await.unwrap_or_default();
                self.log_call(
                    None,
                    EgressPurpose::ModelDownload,
                    host,
                    "GET",
                    bytes_out,
                    body_txt.len(),
                    Some("[ollama-runtime-download]".to_string()),
                    Some(status),
                )
                .await;
                return Err(EgressError::UpstreamStatus {
                    status,
                    body: body_txt.chars().take(240).collect(),
                });
            }

            let total_len = resp.content_length().unwrap_or(0);
            if total_len > max_bytes {
                return Err(EgressError::ResponseTooLarge);
            }

            let mut out_file = tokio::fs::File::create(&part_path)
                .await
                .map_err(|e| EgressError::UpstreamStatus {
                    status: 500,
                    body: format!("Failed to create download file: {e}"),
                })?;

            let mut downloaded: u64 = 0;
            let mut stream = resp.bytes_stream();
            while let Some(chunk_res) = stream.next().await {
                if cancelled.load(Ordering::Relaxed) {
                    drop(out_file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(EgressError::Cancelled);
                }
                let chunk = chunk_res?;
                downloaded += chunk.len() as u64;
                if downloaded > max_bytes {
                    drop(out_file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(EgressError::ResponseTooLarge);
                }
                out_file.write_all(&chunk).await.map_err(|e| {
                    EgressError::UpstreamStatus {
                        status: 500,
                        body: format!("Disk write error: {e}"),
                    }
                })?;
                on_progress(downloaded, total_len);
            }
            let _ = out_file.flush().await;
            drop(out_file);

            tokio::fs::rename(&part_path, dest_file).await.map_err(|e| {
                EgressError::UpstreamStatus {
                    status: 500,
                    body: format!("Failed to finalize downloaded file: {e}"),
                }
            })?;

            self.log_call(
                None,
                EgressPurpose::ModelDownload,
                host,
                "GET",
                bytes_out,
                downloaded as usize,
                Some("[ollama-runtime-download]".to_string()),
                Some(status),
            )
            .await;

            return Ok(downloaded);
        }

        Err(EgressError::TooManyRedirects)
    }
}

fn build_cloud_endpoint(
    wire_kind: CloudWireKind,
    base_url: &str,
    model_id: &str,
    streaming: bool,
) -> String {
    // build_cloud_endpoint() resolves the target HTTPS API URL for Gemini, OpenAI-compatible, or Anthropic providers
    // Called from: EgressClient::stream_cloud_llm() and EgressClient::ping_cloud_llm()
    // Connects to: CloudWireKind::default_base_url()
    let trimmed = base_url.trim().trim_end_matches('/');
    let root = if trimmed.is_empty() {
        wire_kind.default_base_url()
    } else {
        trimmed
    };

    match wire_kind {
        CloudWireKind::Gemini => {
            let clean_model = model_id.trim().trim_start_matches("models/");
            if streaming {
                format!("{root}/models/{clean_model}:streamGenerateContent?alt=sse")
            } else {
                format!("{root}/models/{clean_model}:generateContent")
            }
        }
        CloudWireKind::OpenAiCompatible => {
            if root.ends_with("/chat/completions") {
                root.to_string()
            } else {
                format!("{root}/chat/completions")
            }
        }
        CloudWireKind::Anthropic => {
            if root.ends_with("/messages") {
                root.to_string()
            } else {
                format!("{root}/messages")
            }
        }
    }
}

fn build_cloud_payload(
    wire_kind: CloudWireKind,
    model_id: &str,
    system_text: &str,
    user_text: &str,
    streaming: bool,
    max_tokens: u32,
) -> serde_json::Value {
    // build_cloud_payload() builds the JSON request body for the target Cloud LLM wire protocol
    // Called from: EgressClient::stream_cloud_llm() and EgressClient::ping_cloud_llm()
    // Connects to: serde_json::Value serialized over HTTPS
    match wire_kind {
        CloudWireKind::Gemini => serde_json::json!({
            "systemInstruction": {
                "parts": [{ "text": system_text }]
            },
            "contents": [{
                "role": "user",
                "parts": [{ "text": user_text }]
            }],
            "generationConfig": {
                "maxOutputTokens": max_tokens
            }
        }),
        CloudWireKind::OpenAiCompatible => serde_json::json!({
            "model": model_id.trim(),
            "stream": streaming,
            "max_tokens": max_tokens,
            "messages": [
                { "role": "system", "content": system_text },
                { "role": "user", "content": user_text }
            ]
        }),
        CloudWireKind::Anthropic => serde_json::json!({
            "model": model_id.trim(),
            "max_tokens": max_tokens,
            "stream": streaming,
            "system": system_text,
            "messages": [
                { "role": "user", "content": user_text }
            ]
        }),
    }
}

fn attach_cloud_auth_headers(
    req: reqwest::RequestBuilder,
    wire_kind: CloudWireKind,
    api_key: &Zeroizing<String>,
) -> reqwest::RequestBuilder {
    // attach_cloud_auth_headers() attaches the provider-appropriate secret header without logging key values
    // Called from: EgressClient::stream_cloud_llm() and EgressClient::ping_cloud_llm()
    // Connects to: reqwest::RequestBuilder
    match wire_kind {
        CloudWireKind::Gemini => req.header("x-goog-api-key", api_key.as_str()),
        CloudWireKind::OpenAiCompatible => req.bearer_auth(api_key.as_str()),
        CloudWireKind::Anthropic => req
            .header("x-api-key", api_key.as_str())
            .header("anthropic-version", "2023-06-01"),
    }
}
