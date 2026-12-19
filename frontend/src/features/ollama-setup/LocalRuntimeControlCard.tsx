// ============================================================================
// FILE SUMMARY: Global Runtime Power Controls & Downloaded Local Model Manager
// (`LocalRuntimeControlCard.tsx`, Thoughts 4, 5, 6, 7). Provides:
//   - Explicit global Start / Stop buttons for BOTH the Local Model and the
//     Cloud / API Model (persisting across all chats and app restarts).
//   - Downloaded Local Models list with disk sizes, Loaded-in-RAM badges,
//     1-click model switching (`[Use & Start]`), and safe on-device deletion.
//   - Expandable hardware-scored catalog + custom tag downloader with live
//     progress bar and Cancel button.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/models/ModelManager.tsx (`AI` tab).
//   - Renders: OllamaSetupGate.tsx when `!snapshot.setupCompleted`.
//   - Reads & mutates: useRuntimeStore.ts.
// ============================================================================

import {
  Check,
  ChevronDown,
  ChevronUp,
  Download,
  HardDrive,
  Loader2,
  Play,
  RefreshCw,
  Square,
  Trash2,
  XCircle,
} from "lucide-react";
import { useEffect, useState } from "react";
import { OllamaSetupGate } from "./OllamaSetupGate";
import { formatBytesHuman, useRuntimeStore } from "./useRuntimeStore";

export function LocalRuntimeControlCard() {
  // LocalRuntimeControlCard() renders global Local/Cloud Start-Stop switches, downloaded models, and catalog pulls
  // Called from: frontend/src/features/models/ModelManager.tsx
  // Connects to: useRuntimeStore and OllamaSetupGate.tsx
  const {
    snapshot,
    progress,
    busyAction,
    busyModelId,
    error,
    clearError,
    refreshSnapshot,
    pullModel,
    cancelOperation,
    startModel,
    setLocalAiActive,
    setCloudAiActive,
    deleteModel,
  } = useRuntimeStore();

  const [showSetupGate, setShowSetupGate] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [catalogExpanded, setCatalogExpanded] = useState(false);
  const [customModelTag, setCustomModelTag] = useState("");

  useEffect(() => {
    void refreshSnapshot();
  }, [refreshSnapshot]);

  async function handleToggleLocalPower(): Promise<void> {
    // handleToggleLocalPower() opens OllamaSetupGate if setup is incomplete or toggles global Local AI Start/Stop
    // Called from: Local Model [Start] / [Stop] button in LocalRuntimeControlCard
    // Connects to: useRuntimeStore.setLocalAiActive() and showSetupGate state
    if (!snapshot) {
      return;
    }
    if (!snapshot.setupCompleted || snapshot.installedModels.length === 0) {
      setShowSetupGate(true);
      return;
    }
    await setLocalAiActive(!snapshot.globalLocalAiActive);
  }

  async function handleToggleCloudPower(): Promise<void> {
    // handleToggleCloudPower() toggles global Cloud / API model Start/Stop across all chats
    // Called from: Cloud / API Model [Start] / [Stop] button in LocalRuntimeControlCard
    // Connects to: useRuntimeStore.setCloudAiActive()
    if (!snapshot) {
      return;
    }
    await setCloudAiActive(!snapshot.globalCloudAiActive);
  }

  async function handleConfirmDelete(modelId: string): Promise<void> {
    // handleConfirmDelete() deletes modelId weights from disk and clears the inline confirmation prompt
    // Called from: [Confirm Delete] button on a downloaded model row
    // Connects to: useRuntimeStore.deleteModel()
    await deleteModel(modelId);
    setConfirmDeleteId(null);
  }

  const isBusy = busyAction !== "none";
  const installedIds = new Set(
    (snapshot?.installedModels ?? []).map((m) => m.modelId)
  );
  const clampedPercent = Math.max(
    0,
    Math.min(100, Math.round(progress?.percent ?? 0))
  );

  return (
    <div className="space-y-3 text-xs">
      {/* 1. Global Runtime Power Controls (Thought 4 & Thought 7) */}
      <div className="rounded-xl border border-indigo-400/25 bg-slate-950/80 p-3 space-y-2.5">
        <div className="flex items-center justify-between gap-2">
          <span className="font-semibold text-slate-100">
            Global AI Power Controls (All Chats)
          </span>
          <button
            type="button"
            disabled={isBusy}
            onClick={() => void refreshSnapshot()}
            title="Refresh runtime status"
            aria-label="Refresh runtime status"
            className="rounded p-1 text-slate-400 hover:bg-slate-800 hover:text-slate-200 disabled:opacity-40"
          >
            <RefreshCw className="h-3.5 w-3.5" />
          </button>
        </div>

        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
          {/* Local Model Global Card */}
          <div
            className={`rounded-lg border p-2.5 flex flex-col justify-between gap-2 ${
              snapshot?.globalLocalAiActive
                ? "border-emerald-500/50 bg-emerald-950/30"
                : "border-slate-800 bg-slate-900/80"
            }`}
          >
            <div className="space-y-0.5">
              <div className="text-[11px] font-semibold text-slate-200">
                Local Model (All Chats)
              </div>
              <div className="truncate text-[11px]">
                {snapshot?.globalLocalAiActive ? (
                  <span className="text-emerald-300 font-medium">
                    🟢 Running ({snapshot.activeLocalModel})
                  </span>
                ) : (
                  <span className="text-amber-300 font-medium">⏸ Stopped</span>
                )}
              </div>
              <div className="text-[10px] text-slate-400">
                {!snapshot?.setupCompleted
                  ? "1-click Ollama setup required"
                  : snapshot.activeModelLoaded
                  ? "Loaded in RAM on 127.0.0.1"
                  : "0 MB RAM used while stopped"}
              </div>
            </div>

            <button
              type="button"
              disabled={isBusy}
              onClick={() => void handleToggleLocalPower()}
              className={`inline-flex w-full items-center justify-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[11px] font-semibold transition disabled:opacity-50 ${
                snapshot?.globalLocalAiActive
                  ? "bg-rose-600/85 text-white hover:bg-rose-500"
                  : "bg-emerald-600 text-white hover:bg-emerald-500"
              }`}
            >
              {busyAction === "toggling_local" ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : snapshot?.globalLocalAiActive ? (
                <Square className="h-3 w-3 fill-current" />
              ) : (
                <Play className="h-3 w-3 fill-current" />
              )}
              <span>{snapshot?.globalLocalAiActive ? "Stop" : "Start"}</span>
            </button>
          </div>

          {/* Cloud / API Model Global Card */}
          <div
            className={`rounded-lg border p-2.5 flex flex-col justify-between gap-2 ${
              snapshot?.globalCloudAiActive
                ? "border-sky-500/50 bg-sky-950/30"
                : "border-slate-800 bg-slate-900/80"
            }`}
          >
            <div className="space-y-0.5">
              <div className="text-[11px] font-semibold text-slate-200">
                Cloud / API Model (All Chats)
              </div>
              <div className="truncate text-[11px]">
                {snapshot?.globalCloudAiActive ? (
                  <span className="text-sky-300 font-medium">
                    🟢 Running ({snapshot.activeCloudLabel || "Configured API"})
                  </span>
                ) : (
                  <span className="text-amber-300 font-medium">⏸ Stopped</span>
                )}
              </div>
              <div className="text-[10px] text-slate-400">
                {snapshot?.globalCloudAiActive
                  ? "Web lane cloud calls allowed"
                  : "All outbound cloud LLM calls blocked"}
              </div>
            </div>

            <button
              type="button"
              disabled={isBusy}
              onClick={() => void handleToggleCloudPower()}
              className={`inline-flex w-full items-center justify-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[11px] font-semibold transition disabled:opacity-50 ${
                snapshot?.globalCloudAiActive
                  ? "bg-rose-600/85 text-white hover:bg-rose-500"
                  : "bg-sky-600 text-white hover:bg-sky-500"
              }`}
            >
              {busyAction === "toggling_cloud" ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : snapshot?.globalCloudAiActive ? (
                <Square className="h-3 w-3 fill-current" />
              ) : (
                <Play className="h-3 w-3 fill-current" />
              )}
              <span>{snapshot?.globalCloudAiActive ? "Stop" : "Start"}</span>
            </button>
          </div>
        </div>

        <p className="text-[10px] leading-relaxed text-slate-400">
          Decisions apply globally across all chats and persist on next launch. Closing GeneralBot automatically unloads local models &amp; stops Ollama.
        </p>
      </div>

      {/* Guided Setup Gate if Ollama or first local model isn't set up yet */}
      {snapshot && (!snapshot.setupCompleted || showSetupGate) && (
        <OllamaSetupGate
          compact
          onReady={() => {
            setShowSetupGate(false);
          }}
        />
      )}

      {/* 2. Downloaded Local Models on This Device (Thoughts 5 & 6) */}
      {snapshot && snapshot.setupCompleted && (
        <div className="rounded-xl border border-slate-800 bg-slate-950/75 p-3 space-y-2">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 font-semibold text-emerald-300">
              <HardDrive className="h-3.5 w-3.5" />
              <span>
                Downloaded Local Models on This Device ({snapshot.installedModels.length})
              </span>
            </div>
            <span className="text-[10px] text-slate-400">
              {snapshot.systemRamGb} GB RAM
            </span>
          </div>

          {snapshot.installedModels.length === 0 ? (
            <div className="rounded-lg border border-dashed border-slate-800 py-3 text-center text-[11px] text-slate-400">
              No local models on disk right now. Download a model below to start Local AI.
            </div>
          ) : (
            <div className="space-y-1.5">
              {snapshot.installedModels.map((m) => {
                const isActive = snapshot.activeLocalModel === m.modelId;
                const isRunningNow =
                  isActive && snapshot.globalLocalAiActive && m.isLoaded;
                const isConfirmingDelete = confirmDeleteId === m.modelId;
                const isStartingThis =
                  busyAction === "starting" && busyModelId === m.modelId;
                const isDeletingThis =
                  busyAction === "deleting" && busyModelId === m.modelId;

                return (
                  <div
                    key={m.modelId}
                    className={`rounded-lg border p-2 space-y-1.5 ${
                      isActive
                        ? "border-emerald-500/60 bg-emerald-950/25"
                        : "border-slate-800 bg-slate-900/80"
                    }`}
                  >
                    <div className="flex flex-wrap items-center justify-between gap-1.5">
                      <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                        <code className="truncate font-mono text-[11.5px] font-semibold text-slate-100">
                          {m.modelId}
                        </code>
                        {isActive && (
                          <span className="inline-flex items-center gap-0.5 rounded bg-emerald-600/90 px-1.5 py-0.5 text-[9.5px] font-semibold text-white">
                            <Check className="h-2.5 w-2.5" /> Active
                          </span>
                        )}
                        {m.isLoaded && (
                          <span className="rounded border border-teal-500/40 bg-teal-950/70 px-1.5 py-0.5 text-[9.5px] text-teal-200">
                            Loaded in RAM
                          </span>
                        )}
                      </div>

                      <span className="font-mono text-[10.5px] text-slate-300">
                        {formatBytesHuman(m.sizeBytes)}
                      </span>
                    </div>

                    <div className="flex flex-wrap items-center justify-between gap-2 text-[10px] text-slate-400">
                      <span>
                        {[m.parameterSize, m.quantization]
                          .filter(Boolean)
                          .join(" • ") || "Local GGUF weights"}
                      </span>

                      {!isConfirmingDelete && (
                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            disabled={isBusy || isRunningNow}
                            onClick={() => void startModel(m.modelId)}
                            className={`inline-flex items-center gap-1 rounded px-2 py-0.5 text-[10.5px] font-medium transition disabled:opacity-50 ${
                              isRunningNow
                                ? "bg-emerald-800/60 text-emerald-100"
                                : "bg-emerald-600 text-white hover:bg-emerald-500"
                            }`}
                          >
                            {isStartingThis ? (
                              <Loader2 className="h-2.5 w-2.5 animate-spin" />
                            ) : (
                              <Play className="h-2.5 w-2.5 fill-current" />
                            )}
                            <span>{isRunningNow ? "Running" : "Use & Start"}</span>
                          </button>

                          <button
                            type="button"
                            disabled={isBusy}
                            onClick={() => setConfirmDeleteId(m.modelId)}
                            aria-label={`Delete ${m.modelId}`}
                            className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[10.5px] text-slate-300 hover:bg-rose-950 hover:text-rose-200 disabled:opacity-40"
                          >
                            <Trash2 className="h-2.5 w-2.5" />
                            <span>Delete</span>
                          </button>
                        </div>
                      )}
                    </div>

                    {isConfirmingDelete && (
                      <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-rose-500/40 bg-rose-950/60 px-2 py-1.5 text-[10.5px] text-rose-100">
                        <span>
                          Delete <code className="font-mono">{m.modelId}</code> from device ({formatBytesHuman(m.sizeBytes)})?
                        </span>
                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            disabled={isBusy}
                            onClick={() => setConfirmDeleteId(null)}
                            className="rounded bg-slate-800 px-2 py-0.5 text-[10px] text-slate-200 hover:bg-slate-700"
                          >
                            Cancel
                          </button>
                          <button
                            type="button"
                            disabled={isBusy}
                            onClick={() => void handleConfirmDelete(m.modelId)}
                            className="inline-flex items-center gap-1 rounded bg-rose-600 px-2 py-0.5 text-[10px] font-semibold text-white hover:bg-rose-500 disabled:opacity-50"
                          >
                            {isDeletingThis && (
                              <Loader2 className="h-2.5 w-2.5 animate-spin" />
                            )}
                            <span>Confirm Delete</span>
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}

          {/* 3. Download Another Local Model (Thought 5) */}
          <div className="pt-1 border-t border-slate-800/80 space-y-2">
            <button
              type="button"
              onClick={() => setCatalogExpanded((v) => !v)}
              className="flex w-full items-center justify-between rounded-lg bg-slate-900/90 px-2.5 py-1.5 text-left text-[11px] font-semibold text-sky-200 hover:bg-slate-800/90"
            >
              <span className="inline-flex items-center gap-1.5">
                <Download className="h-3.5 w-3.5 text-sky-400" />
                <span>Download Another Local Model</span>
              </span>
              {catalogExpanded ? (
                <ChevronUp className="h-3.5 w-3.5 text-slate-400" />
              ) : (
                <ChevronDown className="h-3.5 w-3.5 text-slate-400" />
              )}
            </button>

            {busyAction === "pulling" && (
              <div className="space-y-1.5 rounded-lg border border-sky-600/45 bg-slate-950/90 p-2">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="truncate text-sky-200">
                    {progress?.message ?? `Downloading ${busyModelId ?? "model"}...`}
                  </span>
                  <span className="shrink-0 font-mono font-semibold text-sky-300">
                    {clampedPercent}%
                  </span>
                </div>
                <div className="h-2 w-full overflow-hidden rounded-full bg-slate-800">
                  <div
                    className="h-full rounded-full bg-gradient-to-r from-sky-500 to-emerald-400 transition-all duration-200"
                    style={{ width: `${clampedPercent}%` }}
                  />
                </div>
                <div className="flex items-center justify-between text-[10px] text-slate-400">
                  <span>
                    {progress && progress.totalBytes > 0
                      ? `${formatBytesHuman(progress.completedBytes)} / ${formatBytesHuman(progress.totalBytes)}`
                      : "Pulling via 127.0.0.1..."}
                  </span>
                  <button
                    type="button"
                    onClick={() => void cancelOperation()}
                    className="inline-flex items-center gap-1 rounded bg-rose-950/80 px-2 py-0.5 text-[10px] font-medium text-rose-200 hover:bg-rose-900"
                  >
                    <XCircle className="h-3 w-3" />
                    <span>Cancel</span>
                  </button>
                </div>
              </div>
            )}

            {(catalogExpanded || snapshot.installedModels.length === 0) && (
              <div className="space-y-2 pt-0.5">
                <div className="space-y-1.5">
                  {snapshot.catalog.map((entry) => {
                    const isDownloaded = installedIds.has(entry.modelId);
                    return (
                      <div
                        key={entry.modelId}
                        className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-900/70 px-2.5 py-1.5"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="font-semibold text-slate-100">
                              {entry.displayName}
                            </span>
                            {entry.recommendedForDevice && (
                              <span className="rounded bg-emerald-900/75 px-1.5 py-0.5 text-[9.5px] text-emerald-200">
                                Recommended for {snapshot.systemRamGb}GB RAM
                              </span>
                            )}
                          </div>
                          <div className="text-[10px] text-slate-400">
                            <code className="font-mono">{entry.modelId}</code> • ~
                            {entry.approxDownloadGb.toFixed(1)} GB •{" "}
                            {(entry.contextTokens / 1024).toFixed(0)}K ctx • {entry.license}
                          </div>
                        </div>

                        {isDownloaded ? (
                          <span className="inline-flex items-center gap-1 rounded border border-emerald-600/40 bg-emerald-950/50 px-2 py-0.5 text-[10px] font-medium text-emerald-300">
                            Downloaded ✓
                          </span>
                        ) : (
                          <button
                            type="button"
                            disabled={isBusy}
                            onClick={() => void pullModel(entry.modelId)}
                            className="inline-flex items-center gap-1 rounded bg-sky-600/90 px-2.5 py-1 text-[10.5px] font-medium text-white hover:bg-sky-500 disabled:opacity-50"
                          >
                            <Download className="h-3 w-3" />
                            <span>Download</span>
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>

                <div className="flex gap-1.5">
                  <input
                    type="text"
                    value={customModelTag}
                    onChange={(e) => setCustomModelTag(e.target.value)}
                    placeholder="Custom Ollama model tag (e.g. gemma3:4b)"
                    className="min-w-0 flex-1 rounded border border-slate-700 bg-slate-950 px-2 py-1 text-xs text-slate-100 placeholder-slate-500 focus:border-sky-500 focus:outline-none"
                  />
                  <button
                    type="button"
                    disabled={isBusy || !customModelTag.trim()}
                    onClick={() => {
                      const tag = customModelTag.trim();
                      setCustomModelTag("");
                      void pullModel(tag);
                    }}
                    className="inline-flex shrink-0 items-center gap-1 rounded bg-sky-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-sky-500 disabled:opacity-40"
                  >
                    <Download className="h-3 w-3" />
                    <span>Download</span>
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {error && snapshot?.setupCompleted && !showSetupGate && (
        <div className="flex items-start justify-between gap-2 rounded-lg border border-rose-500/40 bg-rose-950/80 p-2 text-[11px] text-rose-200">
          <span className="break-words">{error}</span>
          <button
            type="button"
            onClick={clearError}
            className="shrink-0 underline text-rose-300 hover:text-white"
          >
            Dismiss
          </button>
        </div>
      )}
    </div>
  );
}
