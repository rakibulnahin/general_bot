// ============================================================================
// FILE SUMMARY: Multi-Provider Cloud AI Models & Masked API Key Manager
// (`CloudModelsPanel.tsx`) for the Web Lane. Lets users test the local 127.0.0.1
// runtime, choose the Active Web Responder (`"local"` or a configured cloud LLM),
// add/edit/remove Gemini, OpenAI-compatible (OpenAI, Groq, OpenRouter, DeepSeek),
// and Anthropic providers with write-only OS Keychain keys, and run live connection
// health checks showing latency and masked key provenance (`Keychain` / `.env`).
// CONNECTIONS:
//   - Rendered by: frontend/src/features/models/ModelManager.tsx (`AI` tab).
//   - Reads & mutates: frontend/src/features/ollama-setup/useRuntimeStore.ts.
//   - Calls: listLlmProviders, saveLlmProvider, removeLlmProvider,
//     setActiveSummarizer, testLlmProvider in frontend/src/shared/lib/tauriClient.ts,
//     and useAppStore.{refreshSummarizerLabel, refreshModelHealth}.
// ============================================================================

import {
  Check,
  Cloud,
  KeyRound,
  Loader2,
  Pencil,
  Play,
  Plus,
  Trash2,
  Zap,
} from "lucide-react";
import { useEffect, useState } from "react";
import {
  listLlmProviders,
  removeLlmProvider,
  saveLlmProvider,
  setActiveSummarizer,
  testLlmProvider,
} from "../../shared/lib/tauriClient";
import type {
  ConnectionTestDto,
  LlmKind,
  LlmProviderDto,
} from "../../shared/types/ipc";
import { useRuntimeStore } from "../ollama-setup/useRuntimeStore";
import { useAppStore } from "../window-shell/useAppStore";

interface CloudPreset {
  label: string;
  name: string;
  kind: LlmKind;
  baseUrl: string;
  modelId: string;
}

const CLOUD_PRESETS: CloudPreset[] = [
  {
    label: "Google Gemini",
    name: "Google Gemini",
    kind: "gemini",
    baseUrl: "https://generativelanguage.googleapis.com",
    modelId: "gemini-3.5-flash-lite",
  },
  {
    label: "OpenAI",
    name: "OpenAI",
    kind: "openai_compatible",
    baseUrl: "https://api.openai.com/v1",
    modelId: "gpt-4o-mini",
  },
  {
    label: "Groq",
    name: "Groq",
    kind: "openai_compatible",
    baseUrl: "https://api.groq.com/openai/v1",
    modelId: "llama-3.3-70b-versatile",
  },
  {
    label: "OpenRouter",
    name: "OpenRouter",
    kind: "openai_compatible",
    baseUrl: "https://openrouter.ai/api/v1",
    modelId: "openai/gpt-4o-mini",
  },
  {
    label: "DeepSeek",
    name: "DeepSeek",
    kind: "openai_compatible",
    baseUrl: "https://api.deepseek.com/v1",
    modelId: "deepseek-chat",
  },
  {
    label: "Anthropic Claude",
    name: "Anthropic Claude",
    kind: "anthropic",
    baseUrl: "https://api.anthropic.com",
    modelId: "claude-3-5-haiku-latest",
  },
];

function formatKindBadge(kind: LlmKind): string {
  // formatKindBadge() maps an internal LlmKind enum to a compact human-readable badge label
  // Called from: CloudModelsPanel provider card render loop
  // Connects to: LlmProviderDto.kind in frontend/src/shared/types/ipc.ts
  if (kind === "gemini") {
    return "Gemini";
  }
  if (kind === "anthropic") {
    return "Anthropic";
  }
  return "OpenAI-Compat";
}

function formatKeySourceBadge(source: LlmProviderDto["keySource"]): string {
  // formatKeySourceBadge() maps key provenance ('keychain' | 'dev_env' | 'missing') to a UI tag
  // Called from: CloudModelsPanel provider card key badge
  // Connects to: LlmProviderDto.keySource in frontend/src/shared/types/ipc.ts
  if (source === "keychain") {
    return "Keychain";
  }
  if (source === "dev_env") {
    return ".env";
  }
  return "Missing key";
}

export function CloudModelsPanel() {
  // CloudModelsPanel() manages Web-lane AI responder selection, local AI quick-test, and cloud LLM CRUD + testing
  // Called from: frontend/src/features/models/ModelManager.tsx
  // Connects to: backend/src-tauri/src/commands/settings.rs via tauriClient.ts
  const { activeLocalModel, refreshModelHealth, refreshSummarizerLabel } =
    useAppStore();
  const {
    snapshot,
    busyAction,
    setCloudAiActive,
    refreshSnapshot,
  } = useRuntimeStore();

  const [providers, setProviders] = useState<LlmProviderDto[]>([]);
  const [localTest, setLocalTest] = useState<ConnectionTestDto | null>(null);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [liveTests, setLiveTests] = useState<Record<string, ConnectionTestDto>>({});
  const [showForm, setShowForm] = useState(false);
  const [editing, setEditing] = useState<LlmProviderDto | null>(null);

  const [name, setName] = useState("Google Gemini");
  const [kind, setKind] = useState<LlmKind>("gemini");
  const [baseUrl, setBaseUrl] = useState("https://generativelanguage.googleapis.com");
  const [showOptionalBaseUrl, setShowOptionalBaseUrl] = useState(false);
  const [modelId, setModelId] = useState("gemini-3.5-flash-lite");
  const [apiKey, setApiKey] = useState("");
  const [enabled, setEnabled] = useState(true);
  const [saving, setSaving] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  async function loadProviders(): Promise<void> {
    // loadProviders() fetches the current masked list of configured cloud LLM providers
    // Called from: useEffect and mutation/test handlers in CloudModelsPanel
    // Connects to: listLlmProviders() in frontend/src/shared/lib/tauriClient.ts
    try {
      const list = await listLlmProviders();
      setProviders(list);
    } catch (err) {
      setErrorMsg(String(err));
    }
  }

  useEffect(() => {
    void loadProviders();
  }, []);

  function applyPreset(preset: CloudPreset): void {
    // applyPreset() auto-fills Display Name, Kind, Base URL, and suggested Model ID in the add/edit form
    // Called from: quick-preset pill buttons in CloudModelsPanel
    // Connects to: CloudModelsPanel inline form state
    setName(preset.name);
    setKind(preset.kind);
    setBaseUrl(preset.baseUrl);
    setModelId(preset.modelId);
    setShowOptionalBaseUrl(preset.kind === "openai_compatible");
  }

  function openAddForm(): void {
    // openAddForm() resets the inline form to Google Gemini defaults for adding a new cloud provider
    // Called from: [+ Add AI Model / API Key] button in CloudModelsPanel
    // Connects to: applyPreset() and showForm state
    setEditing(null);
    applyPreset(CLOUD_PRESETS[0]);
    setApiKey("");
    setEnabled(true);
    setErrorMsg(null);
    setShowForm(true);
  }

  function openEditForm(p: LlmProviderDto): void {
    // openEditForm() populates the inline form from an existing provider while keeping API key write-only
    // Called from: [Edit] button on each provider card in CloudModelsPanel
    // Connects to: saveLlmProvider() in frontend/src/shared/lib/tauriClient.ts
    setEditing(p);
    setName(p.name);
    setKind(p.kind);
    setBaseUrl(p.baseUrl);
    setShowOptionalBaseUrl(p.kind === "openai_compatible" || Boolean(p.baseUrl));
    setModelId(p.modelId);
    setApiKey("");
    setEnabled(p.enabled);
    setErrorMsg(null);
    setShowForm(true);
  }

  function closeForm(): void {
    // closeForm() hides the add/edit provider form and clears any transient password input
    // Called from: [Cancel] button and handleSaveProvider() in CloudModelsPanel
    // Connects to: CloudModelsPanel form visibility state
    setShowForm(false);
    setEditing(null);
    setApiKey("");
  }

  function handleKindSelect(nextKind: LlmKind): void {
    // handleKindSelect() updates provider kind and fills sensible default baseUrl when switching kinds
    // Called from: Provider Kind <select> in CloudModelsPanel
    // Connects to: kind and baseUrl state
    setKind(nextKind);
    if (nextKind === "gemini" && !editing) {
      setBaseUrl("https://generativelanguage.googleapis.com");
      setShowOptionalBaseUrl(false);
    } else if (nextKind === "anthropic" && !editing) {
      setBaseUrl("https://api.anthropic.com");
      setShowOptionalBaseUrl(false);
    } else if (nextKind === "openai_compatible") {
      if (!baseUrl || baseUrl.includes("googleapis.com") || baseUrl.includes("anthropic.com")) {
        setBaseUrl("https://api.openai.com/v1");
      }
      setShowOptionalBaseUrl(true);
    }
  }

  async function handleSelectSummarizer(choice: string): Promise<void> {
    // handleSelectSummarizer() switches the Active Web Responder to 'local' or an enabled cloud provider ID
    // Called from: Active Web Responder <select> and [Use for Web] card button in CloudModelsPanel
    // Connects to: setActiveSummarizer() in tauriClient.ts and useAppStore.refreshSummarizerLabel()
    setErrorMsg(null);
    try {
      const updated = await setActiveSummarizer(choice);
      setProviders(updated);
      await Promise.all([refreshSummarizerLabel(), refreshSnapshot()]);
    } catch (err) {
      setErrorMsg(String(err));
    }
  }

  async function handleTestLocal(): Promise<void> {
    // handleTestLocal() probes the 127.0.0.1 local LLM runtime and displays live latency and status
    // Called from: [Test Local AI] button in CloudModelsPanel
    // Connects to: testLlmProvider("local") in tauriClient.ts and useAppStore.refreshModelHealth()
    setTestingId("local");
    setLocalTest(null);
    try {
      const res = await testLlmProvider("local");
      setLocalTest(res);
      await refreshModelHealth();
    } catch (err) {
      setLocalTest({ ok: false, latencyMs: 0, message: String(err) });
    } finally {
      setTestingId(null);
    }
  }

  async function handleTestProvider(id: string): Promise<void> {
    // handleTestProvider() runs a live health check against a configured cloud LLM and refreshes stored status
    // Called from: [Test] button on a provider card in CloudModelsPanel
    // Connects to: testLlmProvider(id) and listLlmProviders() in tauriClient.ts
    setTestingId(id);
    setErrorMsg(null);
    try {
      const res = await testLlmProvider(id);
      setLiveTests((prev) => ({ ...prev, [id]: res }));
      setProviders(await listLlmProviders());
    } catch (err) {
      setLiveTests((prev) => ({
        ...prev,
        [id]: { ok: false, latencyMs: 0, message: String(err) },
      }));
    } finally {
      setTestingId(null);
    }
  }

  async function handleSaveProvider(): Promise<void> {
    // handleSaveProvider() persists a new or edited cloud LLM provider and write-only Keychain API key
    // Called from: [Save] button in the CloudModelsPanel inline form
    // Connects to: saveLlmProvider() in tauriClient.ts and useAppStore.refreshSummarizerLabel()
    if (!name.trim() || !modelId.trim()) {
      setErrorMsg("Display Name and Model ID are required.");
      return;
    }
    setSaving(true);
    setErrorMsg(null);
    try {
      const updated = await saveLlmProvider({
        id: editing?.id,
        name: name.trim(),
        kind,
        baseUrl: baseUrl.trim(),
        modelId: modelId.trim(),
        apiKey: apiKey.trim() ? apiKey.trim() : null,
        enabled,
      });
      setProviders(updated);
      await Promise.all([refreshSummarizerLabel(), refreshSnapshot()]);
      closeForm();
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleRemoveProvider(id: string): Promise<void> {
    // handleRemoveProvider() deletes a configured cloud LLM provider and wipes its OS Keychain entry
    // Called from: [Remove] button on a provider card in CloudModelsPanel
    // Connects to: removeLlmProvider() in tauriClient.ts and useAppStore.refreshSummarizerLabel()
    setErrorMsg(null);
    try {
      const updated = await removeLlmProvider(id);
      setProviders(updated);
      await Promise.all([refreshSummarizerLabel(), refreshSnapshot()]);
      if (editing?.id === id) {
        closeForm();
      }
    } catch (err) {
      setErrorMsg(String(err));
    }
  }

  const activeProvider = providers.find((p) => p.isActive && p.enabled);
  const activeChoice = activeProvider ? activeProvider.id : "local";
  const enabledProviders = providers.filter((p) => p.enabled);

  return (
    <div className="space-y-2.5">
      {/* Local Runtime Quick-Test Card */}
      <div className="rounded-lg border border-emerald-800/50 bg-emerald-950/25 p-2.5 text-xs space-y-1.5">
        <div className="flex items-center justify-between gap-2">
          <div className="min-w-0">
            <div className="font-semibold text-emerald-200">
              🔒 Local AI Runtime ({activeLocalModel})
            </div>
            <div className="text-[10.5px] text-slate-400">
              127.0.0.1 loopback only — answers all local-file &amp; offline turns
            </div>
          </div>
          <button
            type="button"
            disabled={testingId === "local"}
            onClick={() => void handleTestLocal()}
            className="inline-flex shrink-0 items-center gap-1 rounded bg-emerald-700/80 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-emerald-600 disabled:opacity-50"
          >
            {testingId === "local" ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : (
              <Zap className="h-3 w-3" />
            )}
            <span>Test Local AI</span>
          </button>
        </div>

        {localTest && (
          <div
            className={`rounded px-2 py-1 text-[11px] ${
              localTest.ok
                ? "bg-emerald-950/70 text-emerald-200"
                : "bg-rose-950/70 text-rose-200"
            }`}
          >
            {localTest.ok ? "✓" : "✕"} {localTest.latencyMs}ms · {localTest.message}
          </div>
        )}
      </div>

      {/* Web-Lane Cloud AI Models & API Keys Section */}
      <div className="rounded-lg border border-sky-800/50 bg-slate-950/70 p-2.5 text-xs space-y-2.5">
        <div className="flex items-start justify-between gap-2">
          <div className="space-y-0.5">
            <div className="flex items-center gap-1.5 font-semibold text-sky-200">
              <Cloud className="h-3.5 w-3.5 text-sky-400" />
              <span>
                Web-Lane AI Models &amp; API Keys (Local files never sent to cloud APIs)
              </span>
            </div>
            <p className="text-[10.5px] text-slate-400">
              Keys live in macOS Keychain / Windows Credential Manager and only display middle-masked.
            </p>
          </div>
        </div>

        {snapshot?.globalCloudAiActive === false && (
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-amber-500/45 bg-amber-950/55 px-2.5 py-2 text-[11px] text-amber-200">
            <span>
              ⏸ Cloud API models are globally Stopped — click Start above to enable cloud Web answers.
            </span>
            <button
              type="button"
              disabled={busyAction !== "none"}
              onClick={() => void setCloudAiActive(true)}
              className="inline-flex shrink-0 items-center gap-1 rounded bg-amber-500 px-2.5 py-1 text-[10.5px] font-semibold text-slate-950 hover:bg-amber-400 disabled:opacity-50"
            >
              {busyAction === "toggling_cloud" ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Play className="h-3 w-3 fill-current" />
              )}
              <span>Start API Model</span>
            </button>
          </div>
        )}

        {/* Active Web Responder Selector */}
        <div className="space-y-1">
          <label
            htmlFor="active-web-responder"
            className="block text-[10.5px] font-medium text-slate-300"
          >
            Active Web Responder:
          </label>
          <select
            id="active-web-responder"
            value={activeChoice}
            onChange={(e) => void handleSelectSummarizer(e.target.value)}
            className="w-full rounded border border-slate-700 bg-slate-900 px-2 py-1.5 text-xs text-slate-100 focus:border-sky-500 focus:outline-none"
          >
            <option value="local">🔒 Local Model (100% Offline)</option>
            {enabledProviders.map((p) => (
              <option key={p.id} value={p.id}>
                ☁️ {p.name} · {p.modelId} ({formatKeySourceBadge(p.keySource)})
              </option>
            ))}
          </select>
        </div>

        {/* Configured Cloud LLM Providers List */}
        <div className="space-y-2">
          {providers.map((p) => {
            const live = liveTests[p.id];
            const hasCheck = Boolean(live) || p.lastTestOk !== null;
            const checkOk = live ? live.ok : Boolean(p.lastTestOk);
            const checkText = live
              ? `${live.ok ? "✓" : "✕"} ${live.latencyMs}ms${live.message ? ` · ${live.message}` : ""}`
              : `${p.lastTestOk ? "✓" : "✕"} ${p.lastTestMessage || (p.lastTestOk ? "OK" : "Failed")}`;

            return (
              <div
                key={p.id}
                className={`rounded-lg border p-2 space-y-1.5 ${
                  p.isActive
                    ? "border-sky-500/70 bg-sky-950/30"
                    : "border-slate-800 bg-slate-900/80"
                }`}
              >
                <div className="flex flex-wrap items-center justify-between gap-1.5">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="font-semibold text-slate-100">{p.name}</span>
                    <span className="rounded bg-indigo-950/80 border border-indigo-700/50 px-1.5 py-0.5 text-[9.5px] text-indigo-200">
                      {formatKindBadge(p.kind)}
                    </span>
                    {p.isActive && (
                      <span className="inline-flex items-center gap-0.5 rounded bg-sky-600/90 px-1.5 py-0.5 text-[9.5px] font-semibold text-white">
                        <Check className="h-2.5 w-2.5" /> Active
                      </span>
                    )}
                    {!p.enabled && (
                      <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[9.5px] text-slate-400">
                        Disabled
                      </span>
                    )}
                  </div>
                  <code className="font-mono text-[10.5px] text-sky-300">{p.modelId}</code>
                </div>

                {/* Masked API Key + Source + Health Badges */}
                <div className="flex flex-wrap items-center gap-1.5 text-[10px]">
                  <span
                    className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 font-mono ${
                      p.keySource === "missing"
                        ? "border-amber-700/50 bg-amber-950/50 text-amber-300"
                        : "border-slate-700 bg-slate-950 text-slate-200"
                    }`}
                  >
                    <KeyRound className="h-2.5 w-2.5" />
                    <span>{p.keyMasked ?? "No key set"}</span>
                    <span className="rounded bg-white/10 px-1 text-[9px] font-sans">
                      {formatKeySourceBadge(p.keySource)}
                    </span>
                  </span>

                  {hasCheck && (
                    <span
                      className={`rounded border px-1.5 py-0.5 truncate max-w-full ${
                        checkOk
                          ? "border-emerald-700/50 bg-emerald-950/50 text-emerald-300"
                          : "border-rose-700/50 bg-rose-950/50 text-rose-300"
                      }`}
                      title={checkText}
                    >
                      {checkText}
                    </span>
                  )}
                </div>

                {/* Per-Provider Actions */}
                <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                  <button
                    type="button"
                    disabled={testingId === p.id}
                    onClick={() => void handleTestProvider(p.id)}
                    className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[10.5px] text-slate-200 hover:bg-slate-700 disabled:opacity-50"
                  >
                    {testingId === p.id && <Loader2 className="h-2.5 w-2.5 animate-spin" />}
                    <span>Test</span>
                  </button>

                  {!p.isActive && p.enabled && (
                    <button
                      type="button"
                      onClick={() => void handleSelectSummarizer(p.id)}
                      className="rounded bg-sky-700/80 px-2 py-0.5 text-[10.5px] font-medium text-white hover:bg-sky-600"
                    >
                      Use for Web
                    </button>
                  )}

                  <button
                    type="button"
                    onClick={() => openEditForm(p)}
                    className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[10.5px] text-slate-300 hover:bg-slate-700"
                  >
                    <Pencil className="h-2.5 w-2.5" />
                    <span>Edit</span>
                  </button>

                  <button
                    type="button"
                    onClick={() => void handleRemoveProvider(p.id)}
                    className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[10.5px] text-slate-300 hover:bg-rose-950 hover:text-rose-200"
                  >
                    <Trash2 className="h-2.5 w-2.5" />
                    <span>Remove</span>
                  </button>
                </div>
              </div>
            );
          })}

          {providers.length === 0 && !showForm && (
            <div className="rounded border border-dashed border-slate-800 py-2.5 text-center text-[11px] text-slate-400">
              No cloud AI models configured yet. Web answers currently use your Local Model.
            </div>
          )}
        </div>

        {/* Add Button or Inline Add/Edit Form */}
        {!showForm ? (
          <button
            type="button"
            onClick={openAddForm}
            className="inline-flex w-full items-center justify-center gap-1.5 rounded-lg border border-sky-500/40 bg-sky-600/20 py-1.5 text-xs font-medium text-sky-200 transition hover:bg-sky-600/35"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>+ Add AI Model / API Key</span>
          </button>
        ) : (
          <div className="rounded-lg border border-sky-700/50 bg-slate-900/95 p-2.5 space-y-2">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-sky-200">
                {editing ? `Edit ${editing.name}` : "Add Cloud AI Model / API Key"}
              </span>
              {!editing && (
                <span className="text-[10px] text-slate-400">Quick presets:</span>
              )}
            </div>

            {!editing && (
              <div className="flex flex-wrap gap-1">
                {CLOUD_PRESETS.map((preset) => (
                  <button
                    key={preset.label}
                    type="button"
                    onClick={() => applyPreset(preset)}
                    className={`rounded-full border px-2 py-0.5 text-[10px] transition ${
                      name === preset.name && modelId === preset.modelId
                        ? "border-sky-400 bg-sky-500/25 text-sky-100"
                        : "border-slate-700 bg-slate-950 text-slate-300 hover:border-slate-500"
                    }`}
                  >
                    {preset.label}
                  </button>
                ))}
              </div>
            )}

            <div className="grid grid-cols-2 gap-1.5">
              <div>
                <label className="block text-[10px] text-slate-400">Display Name</label>
                <input
                  type="text"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="e.g. Google Gemini"
                  className="mt-0.5 w-full rounded border border-slate-700 bg-slate-950 px-2 py-1 text-xs text-slate-100"
                />
              </div>

              <div>
                <label className="block text-[10px] text-slate-400">Provider Kind</label>
                <select
                  value={kind}
                  onChange={(e) => handleKindSelect(e.target.value as LlmKind)}
                  className="mt-0.5 w-full rounded border border-slate-700 bg-slate-950 px-2 py-1 text-xs text-slate-100"
                >
                  <option value="gemini">Google Gemini</option>
                  <option value="openai_compatible">OpenAI-Compatible</option>
                  <option value="anthropic">Anthropic Claude</option>
                </select>
              </div>
            </div>

            {(kind === "openai_compatible" || showOptionalBaseUrl) ? (
              <div>
                <label className="block text-[10px] text-slate-400">
                  Base URL {kind !== "openai_compatible" && "(optional override)"}
                </label>
                <input
                  type="text"
                  value={baseUrl}
                  onChange={(e) => setBaseUrl(e.target.value)}
                  placeholder="https://api.openai.com/v1"
                  className="mt-0.5 w-full rounded border border-slate-700 bg-slate-950 px-2 py-1 font-mono text-[11px] text-slate-100"
                />
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setShowOptionalBaseUrl(true)}
                className="text-[10px] text-sky-400 underline hover:text-sky-300"
              >
                Customize endpoint Base URL (optional)
              </button>
            )}

            <div>
              <label className="block text-[10px] text-slate-400">Model ID</label>
              <input
                type="text"
                value={modelId}
                onChange={(e) => setModelId(e.target.value)}
                placeholder="e.g. gemini-3.5-flash-lite or gpt-4o-mini"
                className="mt-0.5 w-full rounded border border-slate-700 bg-slate-950 px-2 py-1 font-mono text-[11px] text-slate-100"
              />
            </div>

            <div>
              <label className="block text-[10px] text-slate-400">
                API Key (write-only → OS Keychain)
              </label>
              <input
                type="password"
                value={apiKey}
                onChange={(e) => setApiKey(e.target.value)}
                placeholder={
                  editing
                    ? `Leave blank to keep ${editing.keyMasked ?? "existing key"}`
                    : "Paste API key (stored securely in OS Keychain)"
                }
                className="mt-0.5 w-full rounded border border-slate-700 bg-slate-950 px-2 py-1 text-xs text-slate-100"
              />
            </div>

            <label className="flex items-center gap-2 text-[11px] text-slate-300">
              <input
                type="checkbox"
                checked={enabled}
                onChange={(e) => setEnabled(e.target.checked)}
              />
              <span>Enabled for Web-lane selection</span>
            </label>

            <div className="flex items-center justify-end gap-1.5 pt-1">
              <button
                type="button"
                onClick={closeForm}
                className="rounded bg-slate-800 px-2.5 py-1 text-xs text-slate-300 hover:bg-slate-700"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={saving}
                onClick={() => void handleSaveProvider()}
                className="inline-flex items-center gap-1 rounded bg-sky-600 px-3 py-1 text-xs font-medium text-white hover:bg-sky-500 disabled:opacity-50"
              >
                {saving && <Loader2 className="h-3 w-3 animate-spin" />}
                <span>Save</span>
              </button>
            </div>
          </div>
        )}

        {errorMsg && (
          <div className="rounded bg-rose-950/80 p-2 text-[11px] text-rose-200">
            {errorMsg}
          </div>
        )}
      </div>
    </div>
  );
}
