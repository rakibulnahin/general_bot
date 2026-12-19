// ============================================================================
// FILE SUMMARY: Strict TypeScript mirrors of all Rust IPC DTOs and streaming
// `ChatStreamEvent` variants defined in `backend/src-tauri/src/**` (§7.1, §7.2).
// CONNECTIONS:
//   - Used by: frontend/src/shared/lib/tauriClient.ts and all feature stores
//     and components under frontend/src/features/**.
//   - Mirrors: backend/src-tauri/src/orchestrator/mod.rs and commands/*.rs.
// ============================================================================

export type LanePlan = "local" | "web" | "hybrid";
export type LlmKind = "gemini" | "openai_compatible" | "anthropic";
export type SearchScope = "auto" | "device" | "web";
export type WindowMode =
  | "orb"
  | "ring"
  | "history"
  | "expanded"
  | "modal"
  | "pill"
  | "tray"
  | "quit";
export type PrivacyMode = "standard" | "strict";
export type SupportLevel = "supported" | "weak" | "unchecked";

export interface AppInfoDto {
  apiVersion: number;
  version: string;
  os: string;
  recoveredFromBackup: string | null;
  indexWasRebuilt: boolean;
}

export interface SourceCard {
  sourceId: string;
  citationNum: number;
  sourceType: "local_file" | "web";
  title: string;
  location: string;
  locatorDetail: string | null;
  snippet: string;
  quoteSpan: string | null;
  supportLevel: SupportLevel;
  stale: boolean;
  offline: boolean;
  openAllowed: boolean;
}

export interface StoredMessage {
  seq: number;
  id: string;
  chatId: string;
  role: "user" | "assistant" | "system";
  content: string;
  originTag: "user_prompt" | "web_result" | "local_file" | "mixed";
  lane: "none" | "local" | "web" | "hybrid";
  status: "streaming" | "complete" | "interrupted" | "error";
  scrubbed: boolean;
  tokenCount: number;
  createdAt: number;
  sources: SourceCard[];
  provenance: ProvenanceDto | null;
}

export interface ChatSummary {
  id: string;
  title: string;
  localModelName: string;
  webSummarizer: string;
  laneTaint: "clean" | "local_touched";
  isPinned: boolean;
  updatedAt: number;
}

export interface ChatDetail {
  chat: ChatSummary;
  messages: StoredMessage[];
}

export interface PathRule {
  id: string;
  scope: "global" | "chat";
  chatId: string | null;
  targetPath: string;
  pathKey: string;
  targetKind: "file" | "folder";
  policy: "deny" | "ask";
  fsIdentity: string | null;
  pendingPath: boolean;
  source: "chat_command" | "settings_ui";
  createdAt: number;
}

export interface ChatMemory {
  id: string;
  chatId: string;
  fact: string;
  origin: "user" | "web" | "local";
  sourcePathKey: string | null;
  confidence: number;
  createdAt: number;
}

export interface ChatMemoriesDto {
  summaryPublic: string;
  summaryLocal: string;
  facts: ChatMemory[];
}

export interface AuditEvent {
  id: string;
  chatId: string;
  messageId: string | null;
  eventType: string;
  actor: string;
  lane: "local" | "web" | "system";
  payloadSummary: string;
  guardrailVerdict: string;
  latencyMs: number | null;
  createdAt: number;
}

export interface WatchedFolderStatus {
  id: string;
  path: string;
  volumeId: string;
  recursive: boolean;
  enabled: boolean;
  availability: "online" | "offline";
  lastScannedAt: number | null;
  indexedFileCount: number;
}

export interface IndexProgressSnapshot {
  paused: boolean;
  pauseReason: string | null;
  filesProcessed: number;
  filesQueued: number;
  totalChunks: number;
}

export interface KeyStatusDto {
  hasKey: boolean;
  source: string;
  masked: string | null;
}

export interface ToolManifestDto {
  id: string;
  description: string;
  version: string;
  lane: "local" | "web";
  reads_local: boolean;
  network: boolean;
  writes_local: boolean;
  requires_user_confirm: boolean;
}

export interface PrivacyStatusDto {
  privacyMode: PrivacyMode;
  localModel: string;
  localLlmOnline: boolean;
  webProvider: string;
  webSummarizerLabel: string;
  configuredCloudProviders: number;
  braveKey: KeyStatusDto;
  tavilyKey: KeyStatusDto;
  osDiskEncryption: string;
  egressCount: number;
  toolManifests: ToolManifestDto[];
}

export interface EgressEntry {
  id: string;
  chatId: string | null;
  purpose: string;
  host: string;
  method: string;
  bytesOut: number;
  bytesIn: number;
  queryText: string | null;
  statusCode: number | null;
  createdAt: number;
}

export interface ModelStatusDto {
  activeLocalModel: string;
  runtimeOnline: boolean;
  systemRamGb: number;
  embedderModel: string;
  embedderResident: boolean;
}

export interface ModelCatalogEntry {
  modelId: string;
  displayName: string;
  parameterSize: string;
  minRamGb: number;
  approxDownloadGb: number;
  contextTokens: number;
  license: string;
  recommendedForDevice: boolean;
}

export interface InstalledLocalModel {
  modelId: string;
  sizeBytes: number;
  modifiedAt: string;
  parameterSize: string;
  quantization: string;
  isLoaded: boolean;
}

export interface OllamaSetupProgressEvent {
  stage:
    | "downloading_ollama"
    | "extracting_ollama"
    | "starting_daemon"
    | "pulling_model"
    | "ready"
    | "error";
  message: string;
  completedBytes: number;
  totalBytes: number;
  percent: number;
}

export interface RuntimeControlSnapshotDto {
  setupCompleted: boolean;
  detectionState: "not_installed" | "installed_stopped" | "running";
  installSource: "none" | "app_managed" | "system_existing";
  binaryPath: string | null;
  globalLocalAiActive: boolean;
  globalCloudAiActive: boolean;
  activeLocalModel: string;
  activeModelLoaded: boolean;
  activeCloudProviderId: string | null;
  activeCloudLabel: string;
  installedModels: InstalledLocalModel[];
  catalog: ModelCatalogEntry[];
  systemRamGb: number;
}

export interface ProviderStatusDto {
  webProvider: string;
  searxngBaseUrl: string | null;
  braveKey: KeyStatusDto;
  tavilyKey: KeyStatusDto;
}

export interface LlmProviderDto {
  id: string;
  name: string;
  kind: LlmKind;
  baseUrl: string;
  modelId: string;
  enabled: boolean;
  keyMasked: string | null;
  keySource: "keychain" | "dev_env" | "missing";
  isActive: boolean;
  lastTestOk: boolean | null;
  lastTestAt: number | null;
  lastTestMessage: string;
}

export interface LlmProviderInput {
  id?: string;
  name: string;
  kind: LlmKind;
  baseUrl: string;
  modelId: string;
  apiKey?: string | null;
  enabled: boolean;
}

export interface ConnectionTestDto {
  ok: boolean;
  latencyMs: number;
  message: string;
}

export interface AnsweredByDto {
  kind: "local_model" | "cloud_model" | "none";
  name: string;
  model: string;
  keySource: string | null;
}

export interface WebProvenanceDto {
  provider: string;
  hits: number;
  query: string;
  error: string | null;
}

export interface ProvenanceDto {
  plan: "local" | "web" | "hybrid";
  routing: string;
  answeredBy: AnsweredByDto;
  web: WebProvenanceDto | null;
  deviceFiles: number;
  notes: string[];
  offerWeb: boolean;
}

export interface McpServerRow {
  id: string;
  name: string;
  transport: "stdio" | "http";
  commandOrUrl: string;
  args: string[];
  envKeys: string[];
  trustAckAt: number | null;
  enabled: boolean;
  createdAt: number;
}

export interface OnboardingStateDto {
  completed: boolean;
  suggestedDenies: string[];
}

export type ChatStreamEvent =
  | {
      event: "turnStarted";
      data: {
        messageId: string;
        plan: LanePlan;
        localModel: string | null;
        webSummarizer: string | null;
      };
    }
  | {
      event: "toolStarted";
      data: { toolName: string; lane: "local" | "web"; querySummary: string };
    }
  | {
      event: "toolCompleted";
      data: { toolName: string; hitCount: number; latencyMs: number };
    }
  | {
      event: "queryPreview";
      data: {
        requestId: string;
        queryText: string;
        destination: string;
        rewritten: boolean;
        strict: boolean;
        piiWarnings: string[];
      };
    }
  | {
      event: "permissionRequired";
      data: {
        requestId: string;
        kind: "protected_path" | "mcp_trust";
        destination: string;
        reason: string;
        preview: string;
      };
    }
  | {
      event: "guardrailRuleAdded";
      data: {
        ruleId: string;
        scope: "global" | "chat";
        targetPath: string;
        policy: "deny" | "ask";
      };
    }
  | {
      event: "egressRecorded";
      data: { purpose: string; host: string; bytesOut: number };
    }
  | { event: "token"; data: { delta: string } }
  | { event: "sourcesChecked"; data: { sources: SourceCard[] } }
  | {
      event: "turnCompleted";
      data: {
        messageId: string;
        totalLatencyMs: number;
        provenance: ProvenanceDto | null;
      };
    }
  | { event: "turnError"; data: { message: string; recoverable: boolean } };
