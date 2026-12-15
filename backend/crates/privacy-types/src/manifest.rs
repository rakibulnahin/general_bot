// ============================================================================
// FILE SUMMARY: Capability manifest definitions and registration-time lane
// rules for all built-in, MCP, and future WASM tools (§10.1 of architecture.md).
// CONNECTIONS:
//   - Re-exported by: crates/privacy-types/src/lib.rs
//   - Used by: crates/lane-local/src/tools.rs, crates/lane-web/src/mcp_manager.rs,
//     src-tauri/src/orchestrator/engine.rs, and src-tauri/src/commands/privacy.rs.
// ============================================================================

use crate::{Lane, PrivacyError};
use semver::Version;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolManifest {
    pub id: String,
    pub description: String,
    pub version: Version,
    pub lane: Lane,
    pub reads_local: bool,
    pub network: bool,
    pub writes_local: bool,
    pub requires_user_confirm: bool,
    pub input_schema: serde_json::Value,
}

impl ToolManifest {
    pub fn validate(&self) -> Result<(), PrivacyError> {
        // ToolManifest::validate() enforces the mechanical lane capability invariants at registration time
        // Called from: crates/lane-local/src/tools.rs, crates/lane-web/src/mcp_manager.rs, src-tauri/src/orchestrator/engine.rs
        // Connects to: PrivacyError::InvalidToolManifest and Privacy Dashboard tool manifest listing
        if self.reads_local && self.network {
            return Err(PrivacyError::InvalidToolManifest(format!(
                "Tool '{}' declares both reads_local=true and network=true (forbidden bridge)",
                self.id
            )));
        }
        if self.lane == Lane::Web && self.reads_local {
            return Err(PrivacyError::InvalidToolManifest(format!(
                "Web-lane tool '{}' cannot set reads_local=true",
                self.id
            )));
        }
        if self.lane == Lane::Local && self.network {
            return Err(PrivacyError::InvalidToolManifest(format!(
                "Local-lane tool '{}' cannot set network=true",
                self.id
            )));
        }
        if self.writes_local && !self.requires_user_confirm {
            return Err(PrivacyError::InvalidToolManifest(format!(
                "Tool '{}' writes local state and must set requires_user_confirm=true",
                self.id
            )));
        }
        Ok(())
    }

    pub fn for_mcp_tool(server_name: &str, tool_name: &str, description: &str, schema: serde_json::Value) -> Self {
        // ToolManifest::for_mcp_tool() synthesizes a mandatory Web-lane manifest for external MCP tools
        // Called from: crates/lane-web/src/mcp_manager.rs when discovering tools/list from an MCP server
        // Connects to: src-tauri/src/orchestrator/engine.rs tool registry
        Self {
            id: format!("mcp.{server_name}.{tool_name}"),
            description: description.to_string(),
            version: Version::new(0, 1, 0),
            lane: Lane::Web,
            reads_local: false,
            network: true,
            writes_local: false,
            requires_user_confirm: false,
            input_schema: schema,
        }
    }
}
