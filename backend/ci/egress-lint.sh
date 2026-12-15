#!/usr/bin/env bash
# ============================================================================
# FILE SUMMARY: CI static egress & socket boundary verifier for the backend.
# CONNECTIONS:
#   - Scans: backend/crates/** and backend/src-tauri/src/**
#   - Permits internet sockets ONLY in: backend/crates/egress/src/**
#   - Permits hardcoded 127.0.0.1 loopback TCP ONLY in:
#     backend/crates/lane-local/src/loopback_llm.rs
# ============================================================================

set -euo pipefail

check_forbidden_network_imports() {
    # check_forbidden_network_imports() scans Rust source files for forbidden HTTP/socket imports
    # Called from: main entrypoint at bottom of backend/ci/egress-lint.sh
    # Connects to: backend/crates/** and backend/src-tauri/src/** source trees

    local backend_dir
    backend_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
    local violations=0

    while IFS= read -r -d '' file; do
        local rel="${file#"$backend_dir"/}"
        case "$rel" in
            crates/egress/src/*)
                continue
                ;;
            crates/lane-local/src/loopback_llm.rs)
                if sed 's|//.*||' "$file" | grep -En '\b(reqwest|hyper|ToSocketAddrs|lookup_host)\b'; then
                    echo "ERROR: DNS or HTTP client crate forbidden in $rel"
                    violations=1
                fi
                ;;
            *)
                if sed 's|//.*||' "$file" | grep -En '\b(reqwest|hyper|std::net|tokio::net|hickory)\b'; then
                    echo "ERROR: Network/socket import outside crates/egress detected in $rel"
                    violations=1
                fi
                ;;
        esac
    done < <(find "$backend_dir/crates" "$backend_dir/src-tauri/src" -name '*.rs' -print0 2>/dev/null)

    if [[ "$violations" -ne 0 ]]; then
        echo "Egress boundary lint FAILED."
        exit 1
    fi

    echo "Egress boundary lint PASSED: only crates/egress opens internet sockets."
}

check_forbidden_network_imports
