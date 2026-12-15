// ============================================================================
// FILE SUMMARY: Web-lane-only Model Context Protocol (MCP) JSON-RPC 2.0 client
// supporting HTTP (via `EgressClient::post_mcp_http`) and user-acknowledged
// `stdio` processes, synthesizing `Lane::Web` `ToolManifest`s (§6.3-E, §10.1).
// CONNECTIONS:
//   - Uses: crates/privacy-types/src/manifest.rs and crates/egress/src/lib.rs.
//   - Called by: src-tauri/src/orchestrator/engine.rs and commands/settings.rs.
// ============================================================================

use egress::EgressClient;
use privacy_types::manifest::ToolManifest;
use privacy_types::PublicText;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebMcpServerSpec {
    pub id: String,
    pub name: String,
    pub transport: String, // "http" | "stdio"
    pub command_or_url: String,
    pub args: Vec<String>,
    pub trust_acknowledged: bool,
}

pub async fn discover_mcp_tools(
    egress: &EgressClient,
    spec: &WebMcpServerSpec,
    bearer_token: Option<Zeroizing<String>>,
) -> Result<Vec<ToolManifest>, String> {
    // discover_mcp_tools() queries tools/list on a Web-lane MCP server and enforces Lane::Web ToolManifests
    // Called from: src-tauri/src/orchestrator/engine.rs and src-tauri/src/commands/settings.rs
    // Connects to: send_mcp_rpc() in this file and ToolManifest::for_mcp_tool() in privacy-types
    let req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    let resp = send_mcp_rpc(
        egress,
        None,
        spec,
        &PublicText::new(req.to_string()),
        bearer_token,
    )
    .await?;

    let parsed: serde_json::Value =
        serde_json::from_str(resp.as_str()).map_err(|e| format!("Invalid MCP JSON: {e}"))?;
    let mut manifests = Vec::new();
    if let Some(tools) = parsed["result"]["tools"].as_array() {
        for t in tools {
            let name = t["name"].as_str().unwrap_or("");
            let desc = t["description"].as_str().unwrap_or("External Web MCP tool");
            let schema = t
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({ "type": "object" }));
            if !name.is_empty() {
                let m = ToolManifest::for_mcp_tool(&spec.name, name, desc, schema);
                m.validate().map_err(|e| e.to_string())?;
                manifests.push(m);
            }
        }
    }
    Ok(manifests)
}

pub async fn call_mcp_web_tool(
    egress: &EgressClient,
    chat_id: Option<String>,
    spec: &WebMcpServerSpec,
    manifest: &ToolManifest,
    tool_raw_name: &str,
    public_args_json: &PublicText,
    bearer_token: Option<Zeroizing<String>>,
) -> Result<PublicText, String> {
    // call_mcp_web_tool() validates public arguments against JSON Schema and invokes tools/call in Lane W
    // Called from: src-tauri/src/orchestrator/engine.rs
    // Connects to: send_mcp_rpc() in this file (never receives LocalText)
    manifest.validate().map_err(|e| e.to_string())?;
    let parsed_args: serde_json::Value = serde_json::from_str(public_args_json.as_str())
        .map_err(|e| format!("Invalid MCP args JSON: {e}"))?;

    let validator = jsonschema::validator_for(&manifest.input_schema)
        .map_err(|e| format!("Invalid MCP schema: {e}"))?;
    if !validator.is_valid(&parsed_args) {
        return Err(format!("Arguments failed schema check for '{}'", manifest.id));
    }

    let rpc = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": tool_raw_name,
            "arguments": parsed_args
        }
    });

    let raw_resp = send_mcp_rpc(
        egress,
        chat_id,
        spec,
        &PublicText::new(rpc.to_string()),
        bearer_token,
    )
    .await?;
    Ok(PublicText::new(
        raw_resp.as_str().chars().take(4_000).collect::<String>(),
    ))
}

async fn send_mcp_rpc(
    egress: &EgressClient,
    chat_id: Option<String>,
    spec: &WebMcpServerSpec,
    public_rpc: &PublicText,
    bearer_token: Option<Zeroizing<String>>,
) -> Result<PublicText, String> {
    // send_mcp_rpc() routes HTTP MCP calls through EgressClient or spawns user-trusted stdio MCP servers
    // Called from: discover_mcp_tools and call_mcp_web_tool in crates/lane-web/src/mcp_manager.rs
    // Connects to: EgressClient::post_mcp_http() or tokio::process::Command
    if spec.transport == "http" {
        return egress
            .post_mcp_http(chat_id, &spec.command_or_url, public_rpc, bearer_token)
            .await
            .map_err(|e| e.to_string());
    }

    if !spec.trust_acknowledged {
        return Err(format!(
            "stdio MCP server '{}' requires explicit user trust acknowledgement before running",
            spec.name
        ));
    }

    let mut child = Command::new(&spec.command_or_url)
        .args(&spec.args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Failed to launch stdio MCP '{}': {e}", spec.name))?;

    let io_fut = async {
        if let Some(mut stdin) = child.stdin.take() {
            let init = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 0,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "GeneralBot", "version": "0.1.0" }
                }
            });
            let payload = format!("{}\n{}\n", init, public_rpc.as_str());
            stdin
                .write_all(payload.as_bytes())
                .await
                .map_err(|e| e.to_string())?;
        }
        let stdout = child.stdout.take().ok_or("Missing MCP stdout")?;
        let mut lines = BufReader::new(stdout).lines();
        let _init_line = lines.next_line().await.map_err(|e| e.to_string())?;
        let resp_line = lines
            .next_line()
            .await
            .map_err(|e| e.to_string())?
            .ok_or("MCP server closed stdout without response")?;
        Ok(PublicText::new(resp_line))
    };

    tokio::time::timeout(Duration::from_secs(20), io_fut)
        .await
        .map_err(|_| format!("stdio MCP '{}' timed out after 20s", spec.name))?
}
