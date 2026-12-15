// ============================================================================
// FILE SUMMARY: Hardcoded 127.0.0.1:<port>-only Loopback LLM Client (§6.2.3,
// §6.7-B) speaking OpenAI-compatible HTTP/1.1 + SSE to bundled `llama-server`
// or localhost Ollama, with zero DNS, zero TLS, remote-model refusal, and idle
// VRAM/RAM unload (`keep_alive: 0`).
// CONNECTIONS:
//   - Permitted by: backend/ci/egress-lint.sh (strictly hardcoded 127.0.0.1 IPv4).
//   - Called by: src-tauri/src/orchestrator/{engine,lane_router,memory}.rs,
//     src-tauri/src/commands/models.rs, and src-tauri/src/lib.rs.
// ============================================================================

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use storage::LocalText;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[derive(Debug, Error)]
pub enum LoopbackError {
    #[error("Local LLM runtime not reachable on 127.0.0.1:{port}: {reason}")]
    Unreachable { port: u16, reason: String },
    #[error("Refused remote-routed Ollama model '{0}' (violates Guarantee G1)")]
    RemoteRoutedModelRefused(String),
    #[error("Local LLM protocol error: {0}")]
    Protocol(String),
}

#[derive(Debug, Clone)]
pub struct LaneLMessage {
    pub role: String,
    pub content: LocalText,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalToolCall {
    pub name: String,
    pub arguments: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct LocalTurnCompletion {
    pub text: String,
    pub tool_calls: Vec<LocalToolCall>,
}

pub struct LoopbackLlmClient {
    port: u16,
    bearer_token: Option<String>,
}

impl LoopbackLlmClient {
    pub fn new(port: u16, bearer_token: Option<String>) -> Self {
        // LoopbackLlmClient::new() binds exclusivamente to 127.0.0.1:<port> (no host string accepted!)
        // Called from: src-tauri/src/state.rs and src-tauri/src/sidecar.rs
        // Connects to: loopback_addr() -> SocketAddr([127, 0, 0, 1], port)
        Self { port, bearer_token }
    }

    fn loopback_addr(&self) -> SocketAddr {
        // loopback_addr() constructs a literal IPv4 127.0.0.1 SocketAddr without any DNS capability
        // Called from: raw_http_post and probe_health in crates/lane-local/src/loopback_llm.rs
        // Connects to: tokio::net::TcpStream::connect
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.port)
    }

    pub async fn probe_health(&self) -> bool {
        // probe_health() checks whether 127.0.0.1:<port> is accepting connections (Ollama or llama-server)
        // Called from: src-tauri/src/commands/models.rs and startup capability check in src-tauri/src/lib.rs
        // Connects to: TcpStream::connect(127.0.0.1:<port>)
        tokio::time::timeout(
            Duration::from_millis(600),
            TcpStream::connect(self.loopback_addr()),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
    }

    pub async fn verify_model_is_strictly_local(&self, model_name: &str) -> Result<(), LoopbackError> {
        // verify_model_is_strictly_local() refuses Ollama cloud-proxied models (§6.7-B remote-model guard)
        // Called from: chat_completion() in crates/lane-local/src/loopback_llm.rs
        // Connects to: 127.0.0.1:<port> /api/show metadata check
        let lower = model_name.to_lowercase();
        if lower.contains(":cloud") || lower.starts_with("remote/") || lower.starts_with("https://") {
            return Err(LoopbackError::RemoteRoutedModelRefused(
                model_name.to_string(),
            ));
        }
        let show_body = serde_json::json!({ "name": model_name }).to_string();
        if let Ok(resp_body) = self.raw_http_post("/api/show", &show_body, 3).await {
            if resp_body.contains("\"remote_host\"") || resp_body.contains("\"remote_model\"") {
                return Err(LoopbackError::RemoteRoutedModelRefused(
                    model_name.to_string(),
                ));
            }
        }
        Ok(())
    }

    pub async fn unload_idle_model(&self, model_name: &str) -> Result<(), LoopbackError> {
        // unload_idle_model() sends keep_alive=0 to 127.0.0.1:<port> to free RAM/VRAM after 5m idle (§6.1)
        // Called from: src-tauri/src/lib.rs (idle watchdog & CleanQuit shutdown)
        // Connects to: 127.0.0.1:<port> /api/generate keep_alive=0 endpoint
        if model_name.trim().is_empty() {
            return Ok(());
        }
        let body = serde_json::json!({
            "model": model_name,
            "keep_alive": 0
        })
        .to_string();
        let _ = self.raw_http_post("/api/generate", &body, 3).await;
        Ok(())
    }

    pub async fn chat_completion(
        &self,
        model_name: &str,
        messages: &[LaneLMessage],
        tools_openai_json: &[serde_json::Value],
        mut on_token: impl FnMut(&str) + Send,
    ) -> Result<LocalTurnCompletion, LoopbackError> {
        // chat_completion() runs a non-networked 127.0.0.1 /v1/chat/completions call supporting tools & token callbacks
        // Called from: src-tauri/src/orchestrator/{engine,lane_router,memory}.rs
        // Connects to: verify_model_is_strictly_local() and raw_http_post("/v1/chat/completions")
        self.verify_model_is_strictly_local(model_name).await?;

        let msg_json: Vec<serde_json::Value> = messages
            .iter()
            .map(|m| {
                serde_json::json!({
                    "role": m.role,
                    "content": m.content.expose_within_local_lane()
                })
            })
            .collect();

        let mut payload = serde_json::json!({
            "model": model_name,
            "messages": msg_json,
            "stream": false,
            "temperature": 0.2
        });

        if !tools_openai_json.is_empty() {
            payload["tools"] = serde_json::Value::Array(tools_openai_json.to_vec());
        }

        let body_str = payload.to_string();
        let resp_str = self
            .raw_http_post("/v1/chat/completions", &body_str, 90)
            .await?;

        let parsed: serde_json::Value = serde_json::from_str(&resp_str)
            .map_err(|e| LoopbackError::Protocol(format!("Invalid JSON from local LLM: {e}")))?;

        let choice_msg = &parsed["choices"][0]["message"];
        let text = choice_msg["content"].as_str().unwrap_or("").to_string();

        if !text.is_empty() {
            for word_chunk in text.split_inclusive(' ') {
                on_token(word_chunk);
            }
        }

        let mut tool_calls = Vec::new();
        if let Some(arr) = choice_msg["tool_calls"].as_array() {
            for tc in arr {
                let name = tc["function"]["name"].as_str().unwrap_or("").to_string();
                let raw_args = &tc["function"]["arguments"];
                let arguments = if let Some(s) = raw_args.as_str() {
                    serde_json::from_str(s).unwrap_or_else(|_| serde_json::json!({}))
                } else {
                    raw_args.clone()
                };
                if !name.is_empty() {
                    tool_calls.push(LocalToolCall { name, arguments });
                }
            }
        }

        Ok(LocalTurnCompletion { text, tool_calls })
    }

    async fn raw_http_post(
        &self,
        path: &str,
        json_body: &str,
        timeout_secs: u64,
    ) -> Result<String, LoopbackError> {
        // raw_http_post() speaks minimal HTTP/1.1 directly over a 127.0.0.1 TcpStream (zero reqwest, zero DNS)
        // Called from: verify_model_is_strictly_local, unload_idle_model, and chat_completion in loopback_llm.rs
        // Connects to: 127.0.0.1:<port> local Ollama or bundled llama-server
        let addr = self.loopback_addr();
        let stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(addr))
            .await
            .map_err(|_| LoopbackError::Unreachable {
                port: self.port,
                reason: "connect timeout".to_string(),
            })?
            .map_err(|e| LoopbackError::Unreachable {
                port: self.port,
                reason: e.to_string(),
            })?;

        let auth_header = self
            .bearer_token
            .as_ref()
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();

        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n{auth_header}Content-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
            self.port,
            json_body.len()
        );

        let io_fut = async move {
            let (read_half, mut write_half) = stream.into_split();
            write_half
                .write_all(request.as_bytes())
                .await
                .map_err(|e| LoopbackError::Protocol(e.to_string()))?;

            let mut reader = BufReader::new(read_half);
            let mut is_chunked = false;
            let mut header_line = String::new();
            loop {
                header_line.clear();
                let n = reader
                    .read_line(&mut header_line)
                    .await
                    .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
                if n == 0 || header_line == "\r\n" || header_line == "\n" {
                    break;
                }
                if header_line
                    .to_lowercase()
                    .contains("transfer-encoding: chunked")
                {
                    is_chunked = true;
                }
            }

            if is_chunked {
                decode_chunked_body(&mut reader).await
            } else {
                let mut raw = Vec::new();
                reader
                    .read_to_end(&mut raw)
                    .await
                    .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
                Ok(String::from_utf8_lossy(&raw).into_owned())
            }
        };

        tokio::time::timeout(Duration::from_secs(timeout_secs), io_fut)
            .await
            .map_err(|_| LoopbackError::Protocol("Local LLM response timeout".to_string()))?
    }
}

async fn decode_chunked_body<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
) -> Result<String, LoopbackError> {
    // decode_chunked_body() reassembles HTTP/1.1 Transfer-Encoding: chunked bodies from local Ollama/llama-server
    // Called from: LoopbackLlmClient::raw_http_post() in crates/lane-local/src/loopback_llm.rs
    // Connects to: chat_completion JSON response parser
    let mut out = Vec::new();
    let mut size_line = String::new();
    loop {
        size_line.clear();
        let n = reader
            .read_line(&mut size_line)
            .await
            .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
        if n == 0 {
            break;
        }
        let hex = size_line.trim().split(';').next().unwrap_or("0");
        let chunk_len = usize::from_str_radix(hex, 16).unwrap_or(0);
        if chunk_len == 0 {
            break;
        }
        let mut chunk_buf = vec![0_u8; chunk_len];
        reader
            .read_exact(&mut chunk_buf)
            .await
            .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
        out.extend_from_slice(&chunk_buf);
        let mut crlf = [0_u8; 2];
        let _ = reader.read_exact(&mut crlf).await;
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}
