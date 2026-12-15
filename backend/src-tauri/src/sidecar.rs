// ============================================================================
// FILE SUMMARY: Hardware-aware local model catalog (`sysinfo` RAM detection)
// and optional bundled `llama-server` sidecar lifecycle manager (§6.7-B).
// CONNECTIONS:
//   - Called by: src-tauri/src/commands/models.rs, src-tauri/src/state.rs, and
//     src-tauri/src/lib.rs (5-minute idle unload & CleanQuit shutdown).
//   - Connects to: crates/lane-local/src/loopback_llm.rs (`LoopbackLlmClient`).
// ============================================================================

use serde::{Deserialize, Serialize};
use sysinfo::System;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalogEntry {
    pub model_id: String,
    pub display_name: String,
    pub parameter_size: String,
    pub min_ram_gb: u64,
    pub context_tokens: usize,
    pub license: String,
    pub recommended_for_device: bool,
}

pub fn detect_system_ram_gb() -> u64 {
    // detect_system_ram_gb() queries physical device RAM via sysinfo to recommend a safe local model preset
    // Called from: list_recommended_catalog() in backend/src-tauri/src/sidecar.rs
    // Connects to: ModelManager.tsx and OnboardingWizard.tsx hardware recommendation badge
    let mut sys = System::new();
    sys.refresh_memory();
    (sys.total_memory() / (1024 * 1024 * 1024)).max(4)
}

pub fn list_recommended_catalog() -> Vec<ModelCatalogEntry> {
    // list_recommended_catalog() returns curated tool-capable local models with license & RAM suitability (§6.7-B)
    // Called from: src-tauri/src/commands/models.rs (list_model_catalog command)
    // Connects to: frontend/src/features/models/ModelManager.tsx
    let ram_gb = detect_system_ram_gb();
    let tier = if ram_gb < 12 {
        "small"
    } else if ram_gb <= 24 {
        "medium"
    } else {
        "large"
    };

    vec![
        ModelCatalogEntry {
            model_id: "qwen2.5:3b".to_string(),
            display_name: "Qwen 2.5 3B Instruct (Fast & Compact)".to_string(),
            parameter_size: "3B".to_string(),
            min_ram_gb: 8,
            context_tokens: 8192,
            license: "Qwen Research / Apache-2.0 check per variant".to_string(),
            recommended_for_device: tier == "small",
        },
        ModelCatalogEntry {
            model_id: "qwen2.5:7b".to_string(),
            display_name: "Qwen 2.5 7B Instruct (Balanced Tool Calling)".to_string(),
            parameter_size: "7B".to_string(),
            min_ram_gb: 16,
            context_tokens: 16384,
            license: "Apache-2.0".to_string(),
            recommended_for_device: tier == "medium",
        },
        ModelCatalogEntry {
            model_id: "llama3.1:8b".to_string(),
            display_name: "Llama 3.1 8B Instruct".to_string(),
            parameter_size: "8B".to_string(),
            min_ram_gb: 16,
            context_tokens: 16384,
            license: "Llama 3.1 Community License".to_string(),
            recommended_for_device: false,
        },
        ModelCatalogEntry {
            model_id: "qwen2.5:14b".to_string(),
            display_name: "Qwen 2.5 14B Instruct (High Reasoning)".to_string(),
            parameter_size: "14B".to_string(),
            min_ram_gb: 32,
            context_tokens: 16384,
            license: "Apache-2.0".to_string(),
            recommended_for_device: tier == "large",
        },
    ]
}

pub fn default_recommended_model_id() -> String {
    // default_recommended_model_id() picks the hardware-appropriate default local model name
    // Called from: src-tauri/src/commands/chat.rs and commands/models.rs
    // Connects to: list_recommended_catalog() in this file
    list_recommended_catalog()
        .into_iter()
        .find(|m| m.recommended_for_device)
        .map(|m| m.model_id)
        .unwrap_or_else(|| "qwen2.5:7b".to_string())
}
