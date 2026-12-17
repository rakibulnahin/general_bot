// ============================================================================
// FILE SUMMARY: Web Search Provider Configuration (Free keyless DuckDuckGo /
// Wikipedia default + optional Brave, Tavily, and SearxNG with middle-masked
// key management & live search test), Web-lane MCP Server management, and
// First-Run Onboarding IPC commands (§7.2).
// CONNECTIONS:
//   - Invoked by: frontend/src/features/settings/SettingsModal.tsx and
//     frontend/src/features/onboarding/OnboardingWizard.tsx.
//   - Calls: src-tauri/src/key_store.rs, src-tauri/src/orchestrator/engine.rs,
//     crates/lane-web/src/search.rs, crates/lane-local/src/path_policy.rs,
//     and crates/storage/src/repo/{settings_repo,rules_repo}.rs.
// ============================================================================

use crate::commands::models::ConnectionTestDto;
use crate::error::AppError;
use crate::key_store::{
    delete_secret_from_keychain, get_key_status, save_secret_to_keychain, KeyStatusDto,
};
use crate::orchestrator::engine::resolve_web_provider_config;
use crate::state::AppState;
use chrono::Utc;
use lane_local::path_policy::{
    expand_and_normalize_path, refresh_rule_cache, suggested_sensitive_default_denies,
};
use lane_web::search::execute_web_search;
use privacy_types::{UserQuery, WebQuery};
use serde::{Deserialize, Serialize};
use std::time::Instant;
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
pub fn get_web_provider_status(state: State<'_, AppState>) -> Result<ProviderStatusDto, AppError> {
    // get_web_provider_status() returns active web search mode and middle-masked optional search API keys
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: current_provider_status() in commands/settings.rs
    current_provider_status(&state)
}

#[tauri::command]
pub fn set_web_provider(
    state: State<'_, AppState>,
    provider: String, // "auto" | "duckduckgo" | "brave" | "searxng" | "tavily" | "wikipedia"
    key_or_url: Option<String>,
) -> Result<ProviderStatusDto, AppError> {
    // set_web_provider() saves the chosen Web search backend and stores any optional API key in OS Keychain
    // Called from: frontend/src/features/{settings/SettingsModal,onboarding/OnboardingWizard}.tsx
    // Connects to: key_store::save_secret_to_keychain(), EgressClient::set_searxng_origin(), and app_settings
    set_setting_string(&state.pools, "web_provider", provider.trim())?;

    if let Some(val) = key_or_url {
        let trimmed = val.trim();
        match provider.trim() {
            "brave" if !trimmed.is_empty() => {
                save_secret_to_keychain("BRAVE_SEARCH_KEY", trimmed).map_err(AppError::Internal)?;
            }
            "tavily" if !trimmed.is_empty() => {
                save_secret_to_keychain("TAVILY_API_KEY", trimmed).map_err(AppError::Internal)?;
            }
            "searxng" => {
                set_setting_string(&state.pools, "searxng_base_url", trimmed)?;
                let opt = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
                state.egress.set_searxng_origin(opt);
            }
            _ => {}
        }
    }

    current_provider_status(&state)
}

#[tauri::command]
pub fn remove_web_key(
    state: State<'_, AppState>,
    provider: String, // "brave" | "tavily"
) -> Result<ProviderStatusDto, AppError> {
    // remove_web_key() removes a stored Brave or Tavily search API key from OS Keychain
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: key_store::delete_secret_from_keychain()
    match provider.trim() {
        "brave" => delete_secret_from_keychain("BRAVE_SEARCH_KEY"),
        "tavily" => delete_secret_from_keychain("TAVILY_API_KEY"),
        _ => {
            return Err(AppError::Validation(
                "provider must be 'brave' or 'tavily'".to_string(),
            ))
        }
    }
    current_provider_status(&state)
}

#[tauri::command]
pub async fn test_web_search(state: State<'_, AppState>) -> Result<ConnectionTestDto, AppError> {
    // test_web_search() runs a harmless live probe against the active Web search provider and reports hit count & latency
    // Called from: frontend/src/features/settings/SettingsModal.tsx
    // Connects to: resolve_web_provider_config() in engine.rs and execute_web_search() in lane-web
    let t0 = Instant::now();
    let cfg = resolve_web_provider_config(&state);
    let label = cfg.display_name();
    let uq = UserQuery::from_typed_input("Sydney Australia")?;
    let wq = WebQuery::from_user_query(&uq)?;

    match execute_web_search(&state.egress, None, &cfg, &wq).await {
        Ok(hits) => {
            let latency_ms = t0.elapsed().as_millis() as u64;
            if hits.is_empty() {
                Ok(ConnectionTestDto {
                    ok: false,
                    latency_ms,
                    message: format!("{label} responded in {latency_ms}ms, but returned 0 results."),
                })
            } else {
                Ok(ConnectionTestDto {
                    ok: true,
                    latency_ms,
                    message: format!(
                        "{label} is working — returned {} results in {latency_ms}ms.",
                        hits.len()
                    ),
                })
            }
        }
        Err(err) => Ok(ConnectionTestDto {
            ok: false,
            latency_ms: t0.elapsed().as_millis() as u64,
            message: format!("{label} error: {err}"),
        }),
    }
}

fn current_provider_status(state: &AppState) -> Result<ProviderStatusDto, AppError> {
    // current_provider_status() snapshots current Web search configuration with middle-masked key previews
    // Called from: get_web_provider_status, set_web_provider, and remove_web_key in commands/settings.rs
    // Connects to: ProviderStatusDto in frontend/src/shared/types/ipc.ts
    Ok(ProviderStatusDto {
        web_provider: get_setting_string(&state.pools, "web_provider")?
            .unwrap_or_else(|| "auto".to_string()),
        searxng_base_url: get_setting_string(&state.pools, "searxng_base_url")?,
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
            let cfg = config
                .ok_or_else(|| AppError::Validation("Missing MCP config".to_string()))?;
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
