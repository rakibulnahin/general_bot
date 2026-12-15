// ============================================================================
// FILE SUMMARY: Async Human-in-the-Loop Approval Gate (`DashMap` + `oneshot`)
// pausing a turn cleanly for: (1) protected local `ask` paths, (2) outbound web
// Query Preview (`Strict` mode or local-tainted follow-up draft), and (3) `stdio`
// MCP server trust confirmation (§6.3-E, §6.4-E, §8.3).
// CONNECTIONS:
//   - Paused by: src-tauri/src/orchestrator/{engine,lane_router}.rs and
//     src-tauri/src/commands/settings.rs.
//   - Resumed by: src-tauri/src/commands/permissions.rs (`resolve_permission`).
// ============================================================================

use dashmap::DashMap;
use std::time::Duration;
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub enum ApprovalDecision {
    Approved { edited_query: Option<String> },
    Denied,
}

pub struct ApprovalGate {
    pending: DashMap<String, oneshot::Sender<ApprovalDecision>>,
}

impl Default for ApprovalGate {
    fn default() -> Self {
        // ApprovalGate::default() initializes an empty concurrent map of pending UI approvals
        // Called from: ApprovalGate::new() in backend/src-tauri/src/approval_gate.rs
        // Connects to: AppState in backend/src-tauri/src/state.rs
        Self::new()
    }
}

impl ApprovalGate {
    pub fn new() -> Self {
        // ApprovalGate::new() constructs the lock-free DashMap holding oneshot approval channels
        // Called from: AppState::initialize() in backend/src-tauri/src/state.rs
        // Connects to: register_prompt() and resolve() in this file
        Self {
            pending: DashMap::new(),
        }
    }

    pub fn register_prompt(&self) -> (String, oneshot::Receiver<ApprovalDecision>) {
        // ApprovalGate::register_prompt() allocates a requestId and oneshot pair before emitting UI modal event
        // Called from: src-tauri/src/orchestrator/{engine,lane_router}.rs
        // Connects to: ChatStreamEvent::{PermissionRequired,QueryPreview} sent to React UI
        let req_id = Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending.insert(req_id.clone(), tx);
        (req_id, rx)
    }

    pub async fn wait_for_decision(
        &self,
        request_id: &str,
        rx: oneshot::Receiver<ApprovalDecision>,
    ) -> ApprovalDecision {
        // ApprovalGate::wait_for_decision() awaits user click up to 120s, defaulting fail-closed to Denied
        // Called from: src-tauri/src/orchestrator/{engine,lane_router}.rs
        // Connects to: resolve() called by src-tauri/src/commands/permissions.rs
        match tokio::time::timeout(Duration::from_secs(120), rx).await {
            Ok(Ok(decision)) => decision,
            _ => {
                self.pending.remove(request_id);
                ApprovalDecision::Denied
            }
        }
    }

    pub fn resolve(&self, request_id: &str, decision: ApprovalDecision) -> bool {
        // ApprovalGate::resolve() delivers the user's UI modal decision to the waiting async turn task
        // Called from: src-tauri/src/commands/permissions.rs (resolve_permission command)
        // Connects to: waiting wait_for_decision() future in orchestrator
        if let Some((_, tx)) = self.pending.remove(request_id) {
            let _ = tx.send(decision);
            return true;
        }
        false
    }
}
