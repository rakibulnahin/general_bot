// ============================================================================
// FILE SUMMARY: Hardcoded 127.0.0.1:<port>-only Loopback LLM & Ollama Model
// Lifecycle Client (§6.2.3, §6.7-B) speaking OpenAI-compatible `/v1/chat/completions`
// plus Ollama local management APIs (`/api/tags`, `/api/ps`, `/api/pull`,
// `/api/generate`, `/api/delete`) with zero DNS, zero `reqwest`, remote-model
// refusal, streaming pull progress, warm-start, delete, and RAM/VRAM unload.
// CONNECTIONS:
//   - Permitted by: backend/ci/egress-lint.sh (strictly hardcoded 127.0.0.1 IPv4).
//   - Called by: src-tauri/src/ollama_runtime/**, src-tauri/src/commands/{models,ollama_setup}.rs,
//     src-tauri/src/orchestrator/{engine,lane_router,memory}.rs, and src-tauri/src/lib.rs.
// ============================================================================

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Write as StdWrite;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream as StdTcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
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
    #[error("Operation cancelled by user")]
    Cancelled,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledLocalModel {
    pub model_id: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub parameter_size: String,
    pub quantization: String,
    pub is_loaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullProgressTick {
    pub status: String,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub percent: f32,
}

pub struct LoopbackLlmClient {
    port: u16,
    bearer_token: Option<String>,
}

impl LoopbackLlmClient {
    pub fn new(port: u16, bearer_token: Option<String>) -> Self {
        // LoopbackLlmClient::new() binds exclusively to 127.0.0.1:<port> (no host string accepted!)
        // Called from: src-tauri/src/state.rs
        // Connects to: loopback_addr() -> SocketAddr([127, 0, 0, 1], port)
        Self { port, bearer_token }
    }

    pub fn port(&self) -> u16 {
        // LoopbackLlmClient::port() returns the configured 127.0.0.1 port (default 11434)
        // Called from: src-tauri/src/ollama_runtime/mod.rs during synchronous exit unload
        // Connects to: unload_model_blocking() in this file
        self.port
    }

    fn loopback_addr(&self) -> SocketAddr {
        // loopback_addr() constructs a literal IPv4 127.0.0.1 SocketAddr without any DNS capability
        // Called from: raw_http_request, pull_model_streaming, and probe_health in loopback_llm.rs
        // Connects to: tokio::net::TcpStream::connect
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.port)
    }

    pub async fn probe_health(&self) -> bool {
        // probe_health() checks whether 127.0.0.1:<port> is accepting TCP connections
        // Called from: src-tauri/src/{ollama_runtime/**, commands/models.rs, orchestrator/engine.rs, lib.rs}
        // Connects to: TcpStream::connect(127.0.0.1:<port>)
        tokio::time::timeout(
            Duration::from_millis(500),
            TcpStream::connect(self.loopback_addr()),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
    }

    pub async fn verify_model_is_strictly_local(&self, model_name: &str) -> Result<(), LoopbackError> {
        // verify_model_is_strictly_local() refuses Ollama cloud-proxied models (§6.7-B remote-model guard)
        // Called from: chat_completion(), pull_model_streaming(), warm_load_model(), and commands/models.rs
        // Connects to: 127.0.0.1:<port> /api/show metadata check
        let lower = model_name.trim().to_lowercase();
        if lower.contains(":cloud")
            || lower.starts_with("remote/")
            || lower.starts_with("https://")
            || lower.starts_with("http://")
        {
            return Err(LoopbackError::RemoteRoutedModelRefused(
                model_name.to_string(),
            ));
        }
        let show_body = serde_json::json!({ "name": model_name.trim() }).to_string();
        if let Ok((_status, resp_body)) = self.raw_http_request("POST", "/api/show", Some(&show_body), 3).await {
            if resp_body.contains("\"remote_host\"") || resp_body.contains("\"remote_model\"") {
                return Err(LoopbackError::RemoteRoutedModelRefused(
                    model_name.to_string(),
                ));
            }
        }
        Ok(())
    }

    pub async fn list_loaded_model_names(&self) -> HashSet<String> {
        // list_loaded_model_names() queries GET /api/ps on 127.0.0.1 to inspect models currently resident in RAM/VRAM
        // Called from: list_installed_models() and unload_all_loaded_models() in loopback_llm.rs
        // Connects to: 127.0.0.1:<port> /api/ps endpoint
        let mut set = HashSet::new();
        if let Ok((status, body)) = self.raw_http_request("GET", "/api/ps", None, 3).await {
            if (200..300).contains(&status) {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
                    if let Some(arr) = json["models"].as_array() {
                        for item in arr {
                            if let Some(name) = item["name"].as_str() {
                                set.insert(name.to_string());
                            }
                            if let Some(model) = item["model"].as_str() {
                                set.insert(model.to_string());
                            }
                        }
                    }
                }
            }
        }
        set
    }

    pub async fn list_installed_models(&self) -> Result<Vec<InstalledLocalModel>, LoopbackError> {
        // list_installed_models() queries GET /api/tags and GET /api/ps on 127.0.0.1 to return locally downloaded models
        // Called from: OllamaRuntimeManager::snapshot() in src-tauri/src/ollama_runtime/mod.rs
        // Connects to: 127.0.0.1:<port> /api/tags and list_loaded_model_names()
        let loaded = self.list_loaded_model_names().await;
        let (status, body) = self.raw_http_request("GET", "/api/tags", None, 5).await?;
        if !(200..300).contains(&status) {
            return Err(LoopbackError::Protocol(format!(
                "GET /api/tags returned HTTP {status}: {body}"
            )));
        }
        let json: serde_json::Value = serde_json::from_str(&body)
            .map_err(|e| LoopbackError::Protocol(format!("Invalid /api/tags JSON: {e}")))?;

        let mut out = Vec::new();
        if let Some(arr) = json["models"].as_array() {
            for item in arr {
                let name = item["name"]
                    .as_str()
                    .or_else(|| item["model"].as_str())
                    .unwrap_or("")
                    .trim();
                if name.is_empty() || name.to_lowercase().contains(":cloud") {
                    continue;
                }
                let size_bytes = item["size"].as_u64().unwrap_or(0);
                let modified_at = item["modified_at"].as_str().unwrap_or("").to_string();
                let parameter_size = item["details"]["parameter_size"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let quantization = item["details"]["quantization_level"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let is_loaded = loaded.contains(name)
                    || loaded.contains(&format!("{name}:latest"));

                out.push(InstalledLocalModel {
                    model_id: name.to_string(),
                    size_bytes,
                    modified_at,
                    parameter_size,
                    quantization,
                    is_loaded,
                });
            }
        }
        Ok(out)
    }

    pub async fn pull_model_streaming(
        &self,
        model_name: &str,
        cancelled: &AtomicBool,
        mut on_tick: impl FnMut(PullProgressTick) + Send,
    ) -> Result<(), LoopbackError> {
        // pull_model_streaming() streams NDJSON progress from POST /api/pull on 127.0.0.1 with mid-download cancel support
        // Called from: pull_local_model() in src-tauri/src/commands/ollama_setup.rs
        // Connects to: verify_model_is_strictly_local() and 127.0.0.1:<port> /api/pull
        let clean = model_name.trim();
        if clean.is_empty() {
            return Err(LoopbackError::Protocol("Model ID cannot be empty".to_string()));
        }
        self.verify_model_is_strictly_local(clean).await?;

        let addr = self.loopback_addr();
        let stream = tokio::time::timeout(Duration::from_secs(4), TcpStream::connect(addr))
            .await
            .map_err(|_| LoopbackError::Unreachable {
                port: self.port,
                reason: "connect timeout".to_string(),
            })?
            .map_err(|e| LoopbackError::Unreachable {
                port: self.port,
                reason: e.to_string(),
            })?;

        let json_body = serde_json::json!({
            "name": clean,
            "stream": true
        })
        .to_string();

        let request = format!(
            "POST /api/pull HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
            self.port,
            json_body.len()
        );

        let (read_half, mut write_half) = stream.into_split();
        write_half
            .write_all(request.as_bytes())
            .await
            .map_err(|e| LoopbackError::Protocol(e.to_string()))?;

        let mut reader = BufReader::new(read_half);
        let mut status_code: u16 = 200;
        let mut is_chunked = false;
        let mut header_line = String::new();
        let mut first_header = true;

        loop {
            header_line.clear();
            let n = reader
                .read_line(&mut header_line)
                .await
                .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
            if n == 0 || header_line == "\r\n" || header_line == "\n" {
                break;
            }
            if first_header {
                first_header = false;
                status_code = header_line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|s| s.parse::<u16>().ok())
                    .unwrap_or(200);
            }
            if header_line
                .to_lowercase()
                .contains("transfer-encoding: chunked")
            {
                is_chunked = true;
            }
        }

        if !(200..300).contains(&status_code) {
            let mut err_buf = String::new();
            let _ = reader.read_to_string(&mut err_buf).await;
            return Err(LoopbackError::Protocol(format!(
                "Model pull failed (HTTP {status_code}): {}",
                err_buf.chars().take(240).collect::<String>()
            )));
        }

        let mut leftover = String::new();
        if is_chunked {
            let mut size_line = String::new();
            loop {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(LoopbackError::Cancelled);
                }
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
                let mut crlf = [0_u8; 2];
                let _ = reader.read_exact(&mut crlf).await;

                leftover.push_str(&String::from_utf8_lossy(&chunk_buf));
                while let Some(nl_pos) = leftover.find('\n') {
                    let line = leftover[..nl_pos].trim().to_string();
                    leftover.drain(..=nl_pos);
                    if !line.is_empty() {
                        parse_and_emit_pull_line(&line, &mut on_tick)?;
                    }
                }
            }
            if !leftover.trim().is_empty() {
                parse_and_emit_pull_line(leftover.trim(), &mut on_tick)?;
            }
        } else {
            let mut line = String::new();
            loop {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(LoopbackError::Cancelled);
                }
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .await
                    .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
                if n == 0 {
                    break;
                }
                if !line.trim().is_empty() {
                    parse_and_emit_pull_line(line.trim(), &mut on_tick)?;
                }
            }
        }

        Ok(())
    }

    pub async fn warm_load_model(&self, model_name: &str) -> Result<(), LoopbackError> {
        // warm_load_model() starts and loads the chosen local model into RAM/VRAM on 127.0.0.1
        // Called from: OllamaRuntimeManager::start_and_activate_model() and set_local_ai_active(true)
        // Connects to: verify_model_is_strictly_local() and 127.0.0.1:<port> /api/generate
        let clean = model_name.trim();
        if clean.is_empty() {
            return Err(LoopbackError::Protocol("Model ID cannot be empty".to_string()));
        }
        self.verify_model_is_strictly_local(clean).await?;
        let body = serde_json::json!({
            "model": clean,
            "prompt": "",
            "stream": false,
            "keep_alive": "10m"
        })
        .to_string();
        let (status, resp) = self
            .raw_http_request("POST", "/api/generate", Some(&body), 90)
            .await?;
        if !(200..300).contains(&status) {
            return Err(LoopbackError::Protocol(format!(
                "Failed to start model '{clean}' (HTTP {status}): {}",
                resp.chars().take(220).collect::<String>()
            )));
        }
        Ok(())
    }

    pub async fn unload_idle_model(&self, model_name: &str) -> Result<(), LoopbackError> {
        // unload_idle_model() sends keep_alive=0 to 127.0.0.1:<port> to free RAM/VRAM (§6.1)
        // Called from: src-tauri/src/lib.rs idle watchdog and unload_all_loaded_models()
        // Connects to: 127.0.0.1:<port> /api/generate keep_alive=0 endpoint
        if model_name.trim().is_empty() {
            return Ok(());
        }
        let body = serde_json::json!({
            "model": model_name.trim(),
            "stream": false,
            "keep_alive": 0
        })
        .to_string();
        let _ = self
            .raw_http_request("POST", "/api/generate", Some(&body), 4)
            .await;
        Ok(())
    }

    pub async fn unload_all_loaded_models(&self, fallback_model: Option<&str>) {
        // unload_all_loaded_models() unloads every currently resident model on 127.0.0.1 to release all RAM/VRAM
        // Called from: OllamaRuntimeManager::set_local_ai_active(false) and model switching
        // Connects to: list_loaded_model_names() and unload_idle_model()
        let mut names = self.list_loaded_model_names().await;
        if let Some(fb) = fallback_model.map(str::trim).filter(|s| !s.is_empty()) {
            names.insert(fb.to_string());
        }
        for name in names {
            let _ = self.unload_idle_model(&name).await;
        }
    }

    pub async fn delete_model(&self, model_name: &str) -> Result<(), LoopbackError> {
        // delete_model() unloads a local model from RAM/VRAM and deletes its weights from disk via DELETE /api/delete
        // Called from: delete_installed_local_model() in src-tauri/src/commands/ollama_setup.rs
        // Connects to: unload_idle_model() and 127.0.0.1:<port> /api/delete
        let clean = model_name.trim();
        if clean.is_empty() {
            return Err(LoopbackError::Protocol("Model ID cannot be empty".to_string()));
        }
        let _ = self.unload_idle_model(clean).await;
        let body = serde_json::json!({ "name": clean }).to_string();
        let (status, resp) = self
            .raw_http_request("DELETE", "/api/delete", Some(&body), 15)
            .await?;
        if !(200..300).contains(&status) {
            return Err(LoopbackError::Protocol(format!(
                "Failed to delete '{clean}' (HTTP {status}): {}",
                resp.chars().take(200).collect::<String>()
            )));
        }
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
        // Connects to: verify_model_is_strictly_local() and raw_http_request("POST", "/v1/chat/completions")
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
        let (status, resp_str) = self
            .raw_http_request("POST", "/v1/chat/completions", Some(&body_str), 90)
            .await?;
        if !(200..300).contains(&status) {
            return Err(LoopbackError::Protocol(format!(
                "Local model '{model_name}' HTTP {status}: {}",
                resp_str.chars().take(220).collect::<String>()
            )));
        }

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

    async fn raw_http_request(
        &self,
        method: &str,
        path: &str,
        json_body: Option<&str>,
        timeout_secs: u64,
    ) -> Result<(u16, String), LoopbackError> {
        // raw_http_request() speaks minimal HTTP/1.1 (GET/POST/DELETE) directly over a 127.0.0.1 TcpStream
        // Called from: all 127.0.0.1 management and inference methods in loopback_llm.rs
        // Connects to: 127.0.0.1:<port> local Ollama daemon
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

        let body_str = json_body.unwrap_or("");
        let request = if json_body.is_some() {
            format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n{auth_header}Content-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                self.port,
                body_str.len()
            )
        } else {
            format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{auth_header}Connection: close\r\n\r\n",
                self.port
            )
        };

        let io_fut = async move {
            let (read_half, mut write_half) = stream.into_split();
            write_half
                .write_all(request.as_bytes())
                .await
                .map_err(|e| LoopbackError::Protocol(e.to_string()))?;

            let mut reader = BufReader::new(read_half);
            let mut status_code: u16 = 200;
            let mut is_chunked = false;
            let mut header_line = String::new();
            let mut first = true;
            loop {
                header_line.clear();
                let n = reader
                    .read_line(&mut header_line)
                    .await
                    .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
                if n == 0 || header_line == "\r\n" || header_line == "\n" {
                    break;
                }
                if first {
                    first = false;
                    status_code = header_line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|s| s.parse::<u16>().ok())
                        .unwrap_or(200);
                }
                if header_line
                    .to_lowercase()
                    .contains("transfer-encoding: chunked")
                {
                    is_chunked = true;
                }
            }

            let body = if is_chunked {
                decode_chunked_body(&mut reader).await?
            } else {
                let mut raw = Vec::new();
                reader
                    .read_to_end(&mut raw)
                    .await
                    .map_err(|e| LoopbackError::Protocol(e.to_string()))?;
                String::from_utf8_lossy(&raw).into_owned()
            };
            Ok((status_code, body))
        };

        tokio::time::timeout(Duration::from_secs(timeout_secs), io_fut)
            .await
            .map_err(|_| LoopbackError::Protocol("Local LLM response timeout".to_string()))?
    }
}

pub fn unload_model_blocking(port: u16, model_name: &str) {
    // unload_model_blocking() synchronously sends keep_alive=0 to 127.0.0.1 during CleanQuit shutdown (Thought 7)
    // Called from: OllamaRuntimeManager::shutdown_on_app_exit() in src-tauri/src/ollama_runtime/mod.rs
    // Connects to: 127.0.0.1:<port> /api/generate
    let clean = model_name.trim();
    if clean.is_empty() {
        return;
    }
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    if let Ok(mut stream) = StdTcpStream::connect_timeout(&addr, Duration::from_millis(450)) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(600)));
        let body = serde_json::json!({
            "model": clean,
            "stream": false,
            "keep_alive": 0
        })
        .to_string();
        let req = format!(
            "POST /api/generate HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(req.as_bytes());
        let _ = stream.flush();
    }
}

fn parse_and_emit_pull_line(
    line: &str,
    on_tick: &mut impl FnMut(PullProgressTick),
) -> Result<(), LoopbackError> {
    // parse_and_emit_pull_line() parses one NDJSON progress frame from Ollama's /api/pull stream
    // Called from: LoopbackLlmClient::pull_model_streaming() in loopback_llm.rs
    // Connects to: on_tick callback -> Tauri Channel<OllamaSetupProgressEvent>
    let Ok(json) = serde_json::from_str::<serde_json::Value>(line) else {
        return Ok(());
    };
    if let Some(err_str) = json["error"].as_str() {
        return Err(LoopbackError::Protocol(err_str.to_string()));
    }
    let status = json["status"].as_str().unwrap_or("Downloading...").to_string();
    let completed = json["completed"].as_u64().unwrap_or(0);
    let total = json["total"].as_u64().unwrap_or(0);
    let percent = if total > 0 {
        ((completed as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    } else if status == "success" {
        100.0
    } else {
        0.0
    };
    on_tick(PullProgressTick {
        status,
        completed_bytes: completed,
        total_bytes: total,
        percent,
    });
    Ok(())
}

async fn decode_chunked_body<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
) -> Result<String, LoopbackError> {
    // decode_chunked_body() reassembles HTTP/1.1 Transfer-Encoding: chunked bodies from local Ollama/llama-server
    // Called from: LoopbackLlmClient::raw_http_request() in crates/lane-local/src/loopback_llm.rs
    // Connects to: JSON response parsers in loopback_llm.rs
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
