// ============================================================================
// FILE SUMMARY: Typed Tauri v2 IPC client wrapping `invoke()` and `Channel()`
// for every command in `backend/src-tauri/src/commands/**` (§7.2).
// CONNECTIONS:
//   - Imported by: all stores and components in frontend/src/features/**.
//   - Connects over Tauri IPC to: backend/src-tauri/src/lib.rs invoke_handler.
// ============================================================================

import { Channel, invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type {
  AppInfoDto,
  AuditEvent,
  ChatDetail,
  ChatMemoriesDto,
  ChatStreamEvent,
  ChatSummary,
  ConnectionTestDto,
  EgressEntry,
  IndexProgressSnapshot,
  LlmProviderDto,
  LlmProviderInput,
  McpServerRow,
  ModelCatalogEntry,
  ModelStatusDto,
  OllamaSetupProgressEvent,
  OnboardingStateDto,
  PathRule,
  PrivacyMode,
  PrivacyStatusDto,
  ProviderStatusDto,
  RuntimeControlSnapshotDto,
  SearchScope,
  SourceCard,
  WatchedFolderStatus,
  WindowMode,
} from "../types/ipc";

export const EXPECTED_IPC_API_VERSION = 2;

let activeNativeDialogCount = 0;

export function isNativeDialogOpen(): boolean {
  // isNativeDialogOpen() reports whether a native Finder/Explorer file picker is open so focus-loss does not auto-minimize
  // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
  // Connects to: pickDirectoryDialog() and pickFileDialog() in this file
  return activeNativeDialogCount > 0;
}

export async function fetchAppInfo(): Promise<AppInfoDto> {
  // fetchAppInfo() verifies backend IPC apiVersion and fetches recovery banners
  // Called from: frontend/src/app/App.tsx
  // Connects to: backend/src-tauri/src/commands/chat.rs (get_app_info)
  return invoke<AppInfoDto>("get_app_info");
}

export async function pickDirectoryDialog(): Promise<string | null> {
  // pickDirectoryDialog() opens the native macOS Finder / Windows Explorer folder picker
  // Called from: frontend/src/features/{settings/SettingsModal,guardrails/GuardrailsManager,onboarding/OnboardingWizard}.tsx
  // Connects to: @tauri-apps/plugin-dialog (allowed in capabilities/default.json)
  activeNativeDialogCount += 1;
  try {
    const selected = await openDialog({ directory: true, multiple: false });
    return typeof selected === "string" ? selected : null;
  } finally {
    window.setTimeout(() => {
      activeNativeDialogCount = Math.max(0, activeNativeDialogCount - 1);
    }, 250);
  }
}

export async function pickFileDialog(): Promise<string | null> {
  // pickFileDialog() opens the native OS single-file picker for file-level guardrail rules or backups
  // Called from: frontend/src/features/{guardrails/GuardrailsManager,settings/SettingsModal}.tsx
  // Connects to: @tauri-apps/plugin-dialog
  activeNativeDialogCount += 1;
  try {
    const selected = await openDialog({ directory: false, multiple: false });
    return typeof selected === "string" ? selected : null;
  } finally {
    window.setTimeout(() => {
      activeNativeDialogCount = Math.max(0, activeNativeDialogCount - 1);
    }, 250);
  }
}

export async function streamChatTurn(
  chatId: string,
  prompt: string,
  scope: SearchScope,
  onEvent: (ev: ChatStreamEvent) => void
): Promise<void> {
  // streamChatTurn() opens a Tauri v2 streaming Channel and invokes send_message on the Rust orchestrator
  // Called from: frontend/src/features/chat/useChatStore.ts
  // Connects to: backend/src-tauri/src/commands/chat.rs (send_message)
  const channel = new Channel<ChatStreamEvent>();
  channel.onmessage = onEvent;
  await invoke<void>("send_message", { chatId, prompt, scope, onEvent: channel });
}

export async function cancelActiveTurn(chatId: string): Promise<void> {
  // cancelActiveTurn() cancels an in-flight streaming generation for chatId
  // Called from: frontend/src/features/chat/Composer.tsx
  // Connects to: backend/src-tauri/src/commands/chat.rs (cancel_turn)
  await invoke<void>("cancel_turn", { chatId });
}

export async function listChats(searchQuery?: string): Promise<ChatSummary[]> {
  // listChats() loads pinned and recent chats from app.db
  // Called from: frontend/src/features/chat/useChatStore.ts
  // Connects to: backend/src-tauri/src/commands/chat.rs (list_chats)
  return invoke<ChatSummary[]>("list_chats", { searchQuery: searchQuery ?? null });
}

export async function createChat(localModel?: string): Promise<ChatDetail> {
  // createChat() creates a fresh persisted chat session in app.db
  // Called from: frontend/src/features/chat/useChatStore.ts
  // Connects to: backend/src-tauri/src/commands/chat.rs (create_chat)
  return invoke<ChatDetail>("create_chat", {
    localModel: localModel ?? null,
  });
}

export async function getChat(chatId: string): Promise<ChatDetail> {
  // getChat() fetches full messages and verified citation cards for chatId
  // Called from: frontend/src/features/chat/useChatStore.ts
  // Connects to: backend/src-tauri/src/commands/chat.rs (get_chat)
  return invoke<ChatDetail>("get_chat", { chatId });
}

export async function togglePinChat(chatId: string, pinned: boolean): Promise<void> {
  // togglePinChat() stars/unstars a chat so it stays pinned across reboots
  // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
  // Connects to: backend/src-tauri/src/commands/chat.rs (toggle_pin_chat)
  await invoke<void>("toggle_pin_chat", { chatId, pinned });
}

export async function deleteChat(chatId: string): Promise<void> {
  // deleteChat() cascades deletion across messages, memories, rules, and audit logs
  // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
  // Connects to: backend/src-tauri/src/commands/chat.rs (delete_chat)
  await invoke<void>("delete_chat", { chatId });
}

export async function searchFilesFindMode(
  query: string,
  folderHint?: string,
  ext?: string
): Promise<SourceCard[]> {
  // searchFilesFindMode() runs instant No-LLM hybrid local file search (§1.1 Job 1)
  // Called from: frontend/src/features/search-citations/FindModePanel.tsx
  // Connects to: backend/src-tauri/src/commands/indexer.rs (search_files)
  return invoke<SourceCard[]>("search_files", {
    query,
    folderHint: folderHint ?? null,
    ext: ext ?? null,
  });
}

export async function openOrRevealSource(
  sourceId: string,
  mode: "open" | "reveal"
): Promise<void> {
  // openOrRevealSource() passes ONLY an opaque sourceId to Rust's audited open_source handler (§6.3-B)
  // Called from: frontend/src/features/search-citations/SourceCardList.tsx and MarkdownMessage.tsx
  // Connects to: backend/src-tauri/src/commands/window.rs (open_source)
  await invoke<void>("open_source", { sourceId, mode });
}

export async function resolvePermissionPrompt(
  requestId: string,
  decision: "approve" | "deny",
  editedQuery?: string
): Promise<void> {
  // resolvePermissionPrompt() answers Protected Path, Query Preview, or MCP Trust modals
  // Called from: frontend/src/features/{guardrails/PermissionModal,privacy/QueryPreviewModal}.tsx
  // Connects to: backend/src-tauri/src/commands/permissions.rs (resolve_permission)
  await invoke<void>("resolve_permission", {
    requestId,
    decision,
    editedQuery: editedQuery ?? null,
  });
}

export async function listPathRules(chatId?: string): Promise<PathRule[]> {
  // listPathRules() fetches Global and active Per-Chat path guardrails
  // Called from: frontend/src/features/guardrails/GuardrailsManager.tsx
  // Connects to: backend/src-tauri/src/commands/permissions.rs (list_path_rules)
  return invoke<PathRule[]>("list_path_rules", { chatId: chatId ?? null });
}

export async function upsertPathRule(
  path: string,
  scope: "global" | "chat",
  policy: "deny" | "ask",
  chatId?: string
): Promise<PathRule> {
  // upsertPathRule() saves a Global or Per-Chat path rule and triggers quarantine/scrub on global deny
  // Called from: frontend/src/features/guardrails/GuardrailsManager.tsx
  // Connects to: backend/src-tauri/src/commands/permissions.rs (upsert_path_rule)
  return invoke<PathRule>("upsert_path_rule", {
    path,
    scope,
    chatId: chatId ?? null,
    policy,
  });
}

export async function promotePathRule(ruleId: string): Promise<PathRule> {
  // promotePathRule() upgrades a Per-Chat rule into a persistent Global guardrail
  // Called from: frontend/src/features/guardrails/{GuardrailBanner,GuardrailsManager}.tsx
  // Connects to: backend/src-tauri/src/commands/permissions.rs (promote_path_rule)
  return invoke<PathRule>("promote_path_rule", { ruleId });
}

export async function removePathRule(
  ruleId: string,
  reindexIfWatched = false
): Promise<void> {
  // removePathRule() removes a path guardrail (and optionally triggers folder re-indexing)
  // Called from: frontend/src/features/guardrails/{GuardrailBanner,GuardrailsManager}.tsx
  // Connects to: backend/src-tauri/src/commands/permissions.rs (remove_path_rule)
  await invoke<void>("remove_path_rule", { ruleId, reindexIfWatched });
}

export async function getChatMemories(chatId: string): Promise<ChatMemoriesDto> {
  // getChatMemories() loads split public/local summaries and origin-tagged facts
  // Called from: frontend/src/features/memory-audit/MemoryDrawer.tsx
  // Connects to: backend/src-tauri/src/commands/memory_audit.rs (get_chat_memories)
  return invoke<ChatMemoriesDto>("get_chat_memories", { chatId });
}

export async function deleteChatMemory(memoryId: string): Promise<void> {
  // deleteChatMemory() deletes one remembered fact from app.db
  // Called from: frontend/src/features/memory-audit/MemoryDrawer.tsx
  // Connects to: backend/src-tauri/src/commands/memory_audit.rs (delete_chat_memory)
  await invoke<void>("delete_chat_memory", { memoryId });
}

export async function getChatAuditLog(chatId: string): Promise<AuditEvent[]> {
  // getChatAuditLog() fetches per-chat lane, tool, and guardrail audit events
  // Called from: frontend/src/features/memory-audit/AuditLogDrawer.tsx
  // Connects to: backend/src-tauri/src/commands/memory_audit.rs (get_chat_audit_log)
  return invoke<AuditEvent[]>("get_chat_audit_log", { chatId });
}

export async function submitFeedback(
  chatId: string,
  messageId: string,
  rating: 1 | -1,
  reasonTag?: string
): Promise<void> {
  // submitFeedback() submits 👍/👎 rating and updates Bayesian source_scores
  // Called from: frontend/src/features/chat/FeedbackBar.tsx
  // Connects to: backend/src-tauri/src/commands/feedback.rs (submit_feedback)
  await invoke<void>("submit_feedback", {
    chatId,
    messageId,
    rating,
    reasonTag: reasonTag ?? null,
    comment: null,
  });
}

export async function manageWatchedFolders(
  action: "list" | "add" | "remove" | "reindex",
  path?: string
): Promise<WatchedFolderStatus[]> {
  // manageWatchedFolders() adds, removes, lists, or re-indexes watched device folders
  // Called from: frontend/src/features/{settings/SettingsModal,onboarding/OnboardingWizard}.tsx
  // Connects to: backend/src-tauri/src/commands/indexer.rs (manage_watched_folders)
  return invoke<WatchedFolderStatus[]>("manage_watched_folders", {
    action,
    path: path ?? null,
  });
}

export async function setIndexingPaused(paused: boolean): Promise<IndexProgressSnapshot> {
  // setIndexingPaused() pauses or resumes background indexing threads
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/indexer.rs (set_indexing_state)
  return invoke<IndexProgressSnapshot>("set_indexing_state", { paused });
}

export async function getIndexStats(): Promise<IndexProgressSnapshot> {
  // getIndexStats() fetches live chunk counts and indexing progress
  // Called from: frontend/src/features/{settings/SettingsModal,window-shell/CollapsedPill}.tsx
  // Connects to: backend/src-tauri/src/commands/indexer.rs (get_index_stats)
  return invoke<IndexProgressSnapshot>("get_index_stats");
}

export async function setWindowModeIpc(mode: WindowMode): Promise<void> {
  // setWindowModeIpc() switches Expanded <-> Collapsed Pill <-> Tray or triggers CleanQuit
  // Called from: frontend/src/features/window-shell/{TitleBar,CollapsedPill,useAppStore}.ts
  // Connects to: backend/src-tauri/src/commands/window.rs (set_window_mode)
  await invoke<void>("set_window_mode", { mode });
}

export async function setSolidWindowChrome(solid: boolean): Promise<void> {
  // setSolidWindowChrome() enables native opaque window decorations for accessibility (§8.2)
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/window.rs (set_solid_window_chrome)
  await invoke<void>("set_solid_window_chrome", { solid });
}

export async function getPrivacyStatus(): Promise<PrivacyStatusDto> {
  // getPrivacyStatus() loads live lane status, Keychain badges, FileVault/BitLocker status, and tool manifests
  // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
  // Connects to: backend/src-tauri/src/commands/privacy.rs (get_privacy_status)
  return invoke<PrivacyStatusDto>("get_privacy_status");
}

export async function setPrivacyMode(mode: PrivacyMode): Promise<void> {
  // setPrivacyMode() toggles Standard vs. Strict (preview every web query)
  // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
  // Connects to: backend/src-tauri/src/commands/privacy.rs (set_privacy_mode)
  await invoke<void>("set_privacy_mode", { mode });
}

export async function getEgressLog(): Promise<EgressEntry[]> {
  // getEgressLog() loads the user-visible network egress audit table
  // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
  // Connects to: backend/src-tauri/src/commands/privacy.rs (get_egress_log)
  return invoke<EgressEntry[]>("get_egress_log");
}

export async function clearEgressLog(): Promise<void> {
  // clearEgressLog() wipes recorded egress log entries
  // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
  // Connects to: backend/src-tauri/src/commands/privacy.rs (clear_egress_log)
  await invoke<void>("clear_egress_log");
}

export async function exportEgressLog(): Promise<string> {
  // exportEgressLog() exports egress_log JSON to disk and returns the saved path
  // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
  // Connects to: backend/src-tauri/src/commands/privacy.rs (export_egress_log)
  return invoke<string>("export_egress_log", { destPath: null });
}

export async function getModelStatus(): Promise<ModelStatusDto> {
  // getModelStatus() checks 127.0.0.1 LLM health, active model, RAM, and embedder residency
  // Called from: frontend/src/features/{models/ModelManager,window-shell/TitleBar}.tsx
  // Connects to: backend/src-tauri/src/commands/models.rs (get_model_status)
  return invoke<ModelStatusDto>("get_model_status");
}

export async function listModelCatalog(): Promise<ModelCatalogEntry[]> {
  // listModelCatalog() loads hardware-recommended local models and license metadata
  // Called from: frontend/src/features/models/ModelManager.tsx
  // Connects to: backend/src-tauri/src/commands/models.rs (list_model_catalog)
  return invoke<ModelCatalogEntry[]>("list_model_catalog");
}

export async function selectLocalModel(modelId: string): Promise<ModelStatusDto> {
  // selectLocalModel() switches the active local model (after remote-routed model check)
  // Called from: frontend/src/features/models/ModelManager.tsx
  // Connects to: backend/src-tauri/src/commands/models.rs (select_local_model)
  return invoke<ModelStatusDto>("select_local_model", { modelId });
}

export async function setWebProvider(
  provider: string,
  keyOrUrl?: string
): Promise<ProviderStatusDto> {
  // setWebProvider() configures Auto / DuckDuckGo / Brave / SearxNG / Tavily / Wikipedia
  // Called from: frontend/src/features/{settings/SettingsModal,onboarding/OnboardingWizard}.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (set_web_provider)
  return invoke<ProviderStatusDto>("set_web_provider", {
    provider,
    keyOrUrl: keyOrUrl ?? null,
  });
}

export async function getWebProviderStatus(): Promise<ProviderStatusDto> {
  // getWebProviderStatus() loads the web search provider choice plus masked Brave/Tavily key status
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (get_web_provider_status)
  return invoke<ProviderStatusDto>("get_web_provider_status");
}

export async function removeWebKey(
  provider: "brave" | "tavily"
): Promise<ProviderStatusDto> {
  // removeWebKey() deletes a stored Brave or Tavily API key from the OS Keychain
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (remove_web_key)
  return invoke<ProviderStatusDto>("remove_web_key", { provider });
}

export async function testWebSearch(): Promise<ConnectionTestDto> {
  // testWebSearch() runs a live probe query against the configured web search provider
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (test_web_search)
  return invoke<ConnectionTestDto>("test_web_search");
}

export async function listLlmProviders(): Promise<LlmProviderDto[]> {
  // listLlmProviders() loads configured cloud LLM providers with masked keys only
  // Called from: frontend/src/features/{models/CloudModelsPanel,window-shell/useAppStore}.ts
  // Connects to: backend/src-tauri/src/commands/settings.rs (list_llm_providers)
  return invoke<LlmProviderDto[]>("list_llm_providers");
}

export async function saveLlmProvider(
  input: LlmProviderInput
): Promise<LlmProviderDto[]> {
  // saveLlmProvider() adds or edits a cloud LLM provider (API key is write-only, stored in Keychain)
  // Called from: frontend/src/features/models/CloudModelsPanel.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (save_llm_provider)
  return invoke<LlmProviderDto[]>("save_llm_provider", { input });
}

export async function removeLlmProvider(id: string): Promise<LlmProviderDto[]> {
  // removeLlmProvider() deletes a cloud LLM provider and its stored key
  // Called from: frontend/src/features/models/CloudModelsPanel.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (remove_llm_provider)
  return invoke<LlmProviderDto[]>("remove_llm_provider", { id });
}

export async function setActiveSummarizer(choice: string): Promise<LlmProviderDto[]> {
  // setActiveSummarizer() picks which model answers Web questions ("local" or a provider id)
  // Called from: frontend/src/features/models/CloudModelsPanel.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (set_active_summarizer)
  return invoke<LlmProviderDto[]>("set_active_summarizer", { choice });
}

export async function testLlmProvider(id: string): Promise<ConnectionTestDto> {
  // testLlmProvider() checks whether a cloud provider (or "local" runtime) responds
  // Called from: frontend/src/features/models/CloudModelsPanel.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (test_llm_provider)
  return invoke<ConnectionTestDto>("test_llm_provider", { id });
}

export async function manageMcpServers(
  action: "list" | "upsert" | "remove",
  config?: {
    id?: string;
    name: string;
    transport: "stdio" | "http";
    commandOrUrl: string;
    args: string[];
    trustAcknowledged: boolean;
    enabled: boolean;
  },
  removeId?: string
): Promise<McpServerRow[]> {
  // manageMcpServers() manages Web-lane MCP servers with mandatory trust check on stdio
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (manage_mcp_servers)
  return invoke<McpServerRow[]>("manage_mcp_servers", {
    action,
    config: config ?? null,
    removeId: removeId ?? null,
  });
}

export async function getOnboardingState(): Promise<OnboardingStateDto> {
  // getOnboardingState() checks first-run wizard state and suggested sensitive deny paths
  // Called from: frontend/src/app/App.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (get_onboarding_state)
  return invoke<OnboardingStateDto>("get_onboarding_state");
}

export async function completeOnboarding(defaultDenyPaths: string[]): Promise<void> {
  // completeOnboarding() saves initial global deny rules and completes onboarding
  // Called from: frontend/src/features/onboarding/OnboardingWizard.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs (complete_onboarding)
  await invoke<void>("complete_onboarding", { defaultDenyPaths });
}

export async function exportEncryptedBackup(): Promise<string> {
  // exportEncryptedBackup() exports an AEAD-encrypted snapshot of app.db
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/backup.rs (export_backup)
  return invoke<string>("export_backup", { destPath: null });
}

export async function deleteAllAppData(): Promise<void> {
  // deleteAllAppData() wipes all stored chats, memories, egress logs, rules, and file indexes
  // Called from: frontend/src/features/settings/SettingsModal.tsx
  // Connects to: backend/src-tauri/src/commands/backup.rs (delete_all_data)
  await invoke<void>("delete_all_data");
}

export async function generateDiagnosticsBundle(): Promise<string> {
  // generateDiagnosticsBundle() creates a local path-redacted, prompt-free diagnostic JSON file
  // Called from: frontend/src/features/privacy/PrivacyDashboard.tsx
  // Connects to: backend/src-tauri/src/commands/backup.rs (get_diagnostics_bundle)
  return invoke<string>("get_diagnostics_bundle");
}

export async function getRuntimeControlSnapshot(): Promise<RuntimeControlSnapshotDto> {
  // getRuntimeControlSnapshot() fetches live Ollama detection, installed models, catalog, and global Start/Stop flags
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (get_runtime_control_snapshot)
  return invoke<RuntimeControlSnapshotDto>("get_runtime_control_snapshot");
}

export async function connectExistingOllama(): Promise<RuntimeControlSnapshotDto> {
  // connectExistingOllama() attaches GeneralBot to a pre-existing system Ollama binary or 127.0.0.1:11434 daemon
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (connect_existing_ollama)
  return invoke<RuntimeControlSnapshotDto>("connect_existing_ollama");
}

export async function installOllamaOneClick(
  onProgress: (ev: OllamaSetupProgressEvent) => void
): Promise<RuntimeControlSnapshotDto> {
  // installOllamaOneClick() downloads, extracts, and launches an app-managed Ollama runtime while streaming progress
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (install_ollama_one_click)
  const channel = new Channel<OllamaSetupProgressEvent>();
  channel.onmessage = onProgress;
  return invoke<RuntimeControlSnapshotDto>("install_ollama_one_click", {
    onProgress: channel,
  });
}

export async function pullLocalModel(
  modelId: string,
  onProgress: (ev: OllamaSetupProgressEvent) => void
): Promise<RuntimeControlSnapshotDto> {
  // pullLocalModel() streams model layer downloads via 127.0.0.1 Ollama /api/pull and refreshes installedModels
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (pull_local_model)
  const channel = new Channel<OllamaSetupProgressEvent>();
  channel.onmessage = onProgress;
  return invoke<RuntimeControlSnapshotDto>("pull_local_model", {
    modelId,
    onProgress: channel,
  });
}

export async function cancelOllamaOperation(): Promise<void> {
  // cancelOllamaOperation() aborts an active 1-click Ollama binary download or local model pull
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (cancel_ollama_operation)
  await invoke<void>("cancel_ollama_operation");
}

export async function startAndActivateLocalModel(
  modelId: string
): Promise<RuntimeControlSnapshotDto> {
  // startAndActivateLocalModel() warm-loads modelId into RAM, marks Ollama setup complete, and activates Local AI globally
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (start_and_activate_local_model)
  return invoke<RuntimeControlSnapshotDto>("start_and_activate_local_model", {
    modelId,
  });
}

export async function setGlobalLocalAiActive(
  active: boolean
): Promise<RuntimeControlSnapshotDto> {
  // setGlobalLocalAiActive() persists and applies the global Start/Stop switch for Local AI across all chats
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (set_global_local_ai_active)
  return invoke<RuntimeControlSnapshotDto>("set_global_local_ai_active", {
    active,
  });
}

export async function setGlobalCloudAiActive(
  active: boolean
): Promise<RuntimeControlSnapshotDto> {
  // setGlobalCloudAiActive() persists and applies the global Start/Stop switch for Cloud/API LLMs across all chats
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (set_global_cloud_ai_active)
  return invoke<RuntimeControlSnapshotDto>("set_global_cloud_ai_active", {
    active,
  });
}

export async function deleteInstalledLocalModel(
  modelId: string
): Promise<RuntimeControlSnapshotDto> {
  // deleteInstalledLocalModel() unloads modelId from RAM and deletes its local weights from disk
  // Called from: frontend/src/features/ollama-setup/useRuntimeStore.ts
  // Connects to: backend/src-tauri/src/commands/ollama_setup.rs (delete_installed_local_model)
  return invoke<RuntimeControlSnapshotDto>("delete_installed_local_model", {
    modelId,
  });
}
