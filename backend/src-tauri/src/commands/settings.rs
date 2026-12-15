// ============================================================================
// FILE SUMMARY: Web Provider, Web Summarizer (Local vs. Web-only Gemini),
// Web-lane MCP Server management, and First-Run Onboarding IPC commands (§7.2).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/settings/SettingsModal.tsx and
//     frontend/src/features/onboarding/OnboardingWizard.tsx.
//   - Calls: src-tauri/src/key_store.rs, crates/lane-local/src/path_policy.rs,
//     and crates/storage/src/repo/{settings_repo,rules_repo}.rs.
// ============================================================================

use crate::error::AppError;
use crate::key_store::{get_key_status, save_secret_to_keychain, KeyStatusDto};
use crate::state::AppState;
use chrono::Utc;
use lane_local::path_policy::{
    expand_and_normalize_path, refresh_rule_cache, suggested_sensitive_default_denies,
};
use serde::{Deserialize, Serialize};
use storage::repo::rules_repo::upsert_path_rule;
use storage::repo::settings_repo::{
    get_setting_string, list_mcp_servers, remove_mcp_server, set_setting_string, upsert_mcp_server,
    McpServerRow,
};
use tauri::State;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatusDto {
    pub web_provider: String,
    pub searxng_base_url: Option<String>,
    pub web_summarizer: String,
    pub gemini_model_id: String,
    pub gemini_key: KeyStatusDto,
    pub brave_key: KeyStatusDto,
    pub tavily_key: KeyStatusDto,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingStateDto {
    pub completed: bool,
    pub suggested_denies: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConfigInput {
    pub id: Option<String>,
    pub name: String,
    pub transport: String,
    pub command_or_url: String,
    pub args: Vec<String>,
    pub trust_acknowledged: bool,
    pub enabled: bool,
}

#[tauri::command]
pub fn set_web_provider(
    state: State<'_, AppState>,
    provider: String, // "auto" | "brave" | "searxng" | "tavily" | "gemini_grounding" | "wikipedia"
    key_or_url: Option<String>,
) -> Result<ProviderStatusDto, AppError> {
    // set_web_provider() saves the chosen Web search backend and stores any API key inside OS Keychain
    // Called from: frontend/src/features/{settings/SettingsModal,onboarding/OnboardingWizard}.tsx
    // Connects to: key_store::save_secret_to_keychain(), EgressClient::set_searxng_origin(), and app_settings
    set_setting_string(&state.pools, "web_provider", &provider)?;

    if let Some(val) = key_or_url {
        match provider.as_str() {
            "brave" => {
                save_secret_to_keychain("BRAVE_SEARCH_KEY", &val).map_err(AppError::Internal)?;
            }
            "tavily" => {
                save_secret_to_keychain("TAVILY_API_KEY", &val).map_err(AppError::Internal)?;
            }
            "searxng" => {
                set_setting_string(&state.pools, "searxng_base_url", val.trim())?;
                let opt = if val.trim().is_empty() {
                    None
                } else {
                    Some(val.trim().to_string())
                };
                state.egress.set_searxng_origin(opt);
            }
            _ => {}
        }
    }

    current_provider_status(&state)
}

#[tauri::command]
pub fn set_web_summarizer(
    state: State<'_, AppState>,
    mode: String, // "local" | "gemini"
    gemini_key_input: Option<String>,
    gemini_model_id: Option<String>,
) -> Result<ProviderStatusDto, AppError> {
    // set_web_summarizer() toggles Web-lane summarization between Local LLM and Web-only Gemini
    // Called from: frontend/src/features/settings/SettingsModal.tsx and TitleBar.tsx
    // Connects to: key_store::save_secret_to_keychain("GEMINI_KEY") and app_settings
    if mode != "local" && mode != "gemini" {
        return Err(AppError::Validation("mode must be 'local' or 'gemini'".to_string()));
    }
    set_setting_string(&state.pools, "web_summarizer", &mode)?;
    if let Some(key) = gemini_key_input {
        if !key.trim().is_empty() {
            save_secret_to_keychain("GEMINI_KEY", &key).map_err(AppError::Internal)?;
        }
    }
    if let Some(mid) = gemini_model_id.filter(|s| !s.trim().is_empty()) {
        set_setting_string(&state.pools, "gemini_model_id", mid.trim())?;
    }
    current_provider_status(&state)
}

fn current_provider_status(state: &AppState) -> Result<ProviderStatusDto, AppError> {
    // current_provider_status() snapshots current Web search & summarizer configuration without exposing secrets
    // Called from: set_web_provider() and set_web_summarizer() in commands/settings.rs
    // Connects to: ProviderStatusDto in frontend/src/shared/types/ipc.ts
    Ok(ProviderStatusDto {
        web_provider: get_setting_string(&state.pools, "web_provider")?
            .unwrap_or_else(|| "auto".to_string()),
        searxng_base_url: get_setting_string(&state.pools, "searxng_base_url")?,
        web_summarizer: get_setting_string(&state.pools, "web_summarizer")?
            .unwrap_or_else(|| "local".to_string()),
        gemini_model_id: get_setting_string(&state.pools, "gemini_model_id")?
            .unwrap_or_else(|| "gemini-2.5-flash".to_string()),
        gemini_key: get_key_status("GEMINI_KEY"),
        brave_key: get_key_status("BRAVE_SEARCH_KEY"),
        tavily_key: get_key_status("TAVILY_API_KEY"),
    })
}

#[tauri::command]
pub fn manage_mcp_servers(
    state: State<'_, AppState>,
    action: String, // "list" | "upsert" | "remove"
    config: Option<McpConfigInput>,
    remove_id: Option<String>,
) -> Result<Vec<McpServerRow>, AppError> {
    // manage_mcp_servers() manages Web-lane MCP servers, requiring explicit trust_acknowledged on stdio (§6.3-E)
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: storage::repo::settings_repo::{list_mcp_servers,upsert_mcp_server,remove_mcp_server}
    match action.as_str() {
        "upsert" => {
            let cfg = config.ok_or_else(|| AppError::Validation("Missing MCP config".to_string()))?;
            if cfg.transport == "stdio" && !cfg.trust_acknowledged {
                return Err(AppError::Blocked(
                    "stdio MCP servers require explicit user trust acknowledgement".to_string(),
                ));
            }
            let now = Utc::now().timestamp();
            let row = McpServerRow {
                id: cfg.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                name: cfg.name,
                transport: cfg.transport.clone(),
                command_or_url: cfg.command_or_url,
                args: cfg.args,
                env_keys: Vec::new(),
                trust_ack_at: if cfg.trust_acknowledged {
                    Some(now)
                } else {
                    None
                },
                enabled: cfg.enabled,
                created_at: now,
            };
            upsert_mcp_server(&state.pools, &row)?;
        }
        "remove" => {
            if let Some(id) = remove_id {
                remove_mcp_server(&state.pools, &id)?;
            }
        }
        _ => {}
    }
    Ok(list_mcp_servers(&state.pools)?)
}

#[tauri::command]
pub fn get_onboarding_state(state: State<'_, AppState>) -> Result<OnboardingStateDto, AppError> {
    // get_onboarding_state() checks whether first-run wizard finished and supplies default sensitive deny paths
    // Called from: frontend/src/app/App.tsx and OnboardingWizard.tsx
    // Connects to: app_settings key `onboarding_completed` and suggested_sensitive_default_denies()
    let completed = get_setting_string(&state.pools, "onboarding_completed")?
        .map(|v| v == "true")
        .unwrap_or(false);
    Ok(OnboardingStateDto {
        completed,
        suggested_denies: suggested_sensitive_default_denies(),
    })
}

#[tauri::command]
pub fn complete_onboarding(
    state: State<'_, AppState>,
    default_deny_paths: Vec<String>,
) -> Result<(), AppError> {
    // complete_onboarding() installs selected default global deny guardrails (e.g. ~/.ssh) and marks onboarding done
    // Called from: frontend/src/features/onboarding/OnboardingWizard.tsx
    // Connects to: storage::repo::rules_repo::upsert_path_rule() and refresh_rule_cache()
    for raw in default_deny_paths {
        let norm = expand_and_normalize_path(&raw);
        let _ = upsert_path_rule(
            &state.pools,
            "global",
            None,
            &norm.display_path,
            &norm.path_key,
            "folder",
            "deny",
            None,
            norm.pending_path,
            "settings_ui",
            &[],
        );
    }
    refresh_rule_cache(&state.rules, &state.pools)?;
    set_setting_string(&state.pools, "onboarding_completed", "true")?;
    Ok(())
}
