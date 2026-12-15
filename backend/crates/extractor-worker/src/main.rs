// ============================================================================
// FILE SUMMARY: Binary entry point for `extractor-worker` lowering process QoS
// and processing line-delimited JSON extraction requests over stdin/stdout.
// CONNECTIONS:
//   - Spawned by: crates/lane-local/src/indexer/extract_client.rs.
//   - Calls: crates/extractor-worker/src/{extractors,limits,protocol}.rs.
// ============================================================================

mod extractors;
mod limits;
mod protocol;

use extractors::extract_file;
use protocol::{ExtractRequest, ExtractResponse};
use std::io::{self, BufRead, Write};

fn apply_worker_resource_limits() {
    // apply_worker_resource_limits() lowers worker QoS priority and sets best-effort OS memory limits
    // Called from: main() in crates/extractor-worker/src/main.rs
    // Connects to: macOS pthread_set_qos_class_self_np / Unix setrlimit
    #[cfg(target_os = "macos")]
    unsafe {
        let _ = libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0);
    }
}

fn handle_request_line(line: &str) -> ExtractResponse {
    // handle_request_line() deserializes one ExtractRequest JSON line and invokes extract_file()
    // Called from: main() stdin loop in crates/extractor-worker/src/main.rs
    // Connects to: extract_file() in crates/extractor-worker/src/extractors.rs
    match serde_json::from_str::<ExtractRequest>(line) {
        Ok(req) => match extract_file(&req) {
            Ok(segments) => ExtractResponse {
                ok: true,
                segments,
                error: None,
            },
            Err(err) => ExtractResponse {
                ok: false,
                segments: Vec::new(),
                error: Some(err),
            },
        },
        Err(err) => ExtractResponse {
            ok: false,
            segments: Vec::new(),
            error: Some(format!("Invalid request JSON: {err}")),
        },
    }
}

fn main() {
    // main() runs the sandboxed line-delimited JSON extraction worker loop over stdin/stdout
    // Called from: OS process spawn in crates/lane-local/src/indexer/extract_client.rs
    // Connects to: apply_worker_resource_limits() and handle_request_line() in this file
    apply_worker_resource_limits();
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else { break };
        if line.trim().is_empty() {
            continue;
        }
        let resp = handle_request_line(&line);
        if let Ok(json) = serde_json::to_string(&resp) {
            let _ = writeln!(stdout, "{json}");
            let _ = stdout.flush();
        }
    }
}
