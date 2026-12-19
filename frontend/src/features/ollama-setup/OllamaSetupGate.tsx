// ============================================================================
// FILE SUMMARY: Reusable Guided Ollama Setup & Local Filesystem Gate Wizard
// (`OllamaSetupGate.tsx`, Thoughts 2 & 3). Walks users through:
//   1. Connecting an existing Ollama runtime OR 1-Click Installing Ollama with
//      a live byte-level progress bar and Cancel support.
//   2. Choosing & downloading a hardware-scored local model (or using an
//      already-downloaded model).
//   3. Starting the model to unlock watched folders, file search, and My Files Q&A.
// CONNECTIONS:
//   - Rendered by: LocalRuntimeControlCard.tsx, OnboardingWizard.tsx,
//     FindModePanel.tsx, SettingsModal.tsx, Composer.tsx, and MessageList.tsx.
//   - Reads & mutates: useRuntimeStore.ts (`connectExisting`, `installOneClick`,
//     `pullModel`, `cancelOperation`, `startModel`, `refreshSnapshot`).
// ============================================================================

import {
  CheckCircle2,
  Download,
  HardDrive,
  Loader2,
  Play,
  PlugZap,
  RefreshCw,
  XCircle,
} from "lucide-react";
import { useEffect, useState } from "react";
import { formatBytesHuman, useRuntimeStore } from "./useRuntimeStore";

export interface OllamaSetupGateProps {
  compact?: boolean;
  title?: string;
  onReady?: () => void;
}

export function OllamaSetupGate({
  compact = false,
  title = "Set Up Private On-Device AI (Ollama)",
  onReady,
}: OllamaSetupGateProps) {
  // OllamaSetupGate() renders the 3-step guided Ollama connection/install, model download, and model start wizard
  // Called from: OnboardingWizard, FindModePanel, SettingsModal, LocalRuntimeControlCard, Composer, and MessageList
  // Connects to: useRuntimeStore actions and Tauri IPC commands in commands/ollama_setup.rs
  const {
    snapshot,
    progress,
    busyAction,
    busyModelId,
    error,
    clearError,
    refreshSnapshot,
    connectExisting,
    installOneClick,
    pullModel,
    cancelOperation,
    startModel,
  } = useRuntimeStore();

  const [customTag, setCustomTag] = useState("");
  const [selectedReadyModel, setSelectedReadyModel] = useState<string | null>(null);

  useEffect(() => {
    if (!snapshot) {
      void refreshSnapshot();
    }
  }, [snapshot, refreshSnapshot]);

  useEffect(() => {
    if (
      snapshot &&
      snapshot.installedModels.length > 0 &&
      (!selectedReadyModel ||
        !snapshot.installedModels.some((m) => m.modelId === selectedReadyModel))
    ) {
      const preferred =
        snapshot.installedModels.find(
          (m) => m.modelId === snapshot.activeLocalModel
        )?.modelId ?? snapshot.installedModels[0].modelId;
      setSelectedReadyModel(preferred);
    }
  }, [snapshot, selectedReadyModel]);

  async function handleStartAndUnlock(modelId: string): Promise<void> {
    // handleStartAndUnlock() starts modelId on 127.0.0.1, completes the filesystem setup gate, and notifies parent views
    // Called from: [Start & Unlock Local Files] and [Start Model] buttons in OllamaSetupGate
    // Connects to: useRuntimeStore.startModel() and optional onReady() callback
    const updated = await startModel(modelId);
    if (updated?.setupCompleted) {
      onReady?.();
    }
  }

  async function handlePullModel(modelId: string): Promise<void> {
    // handlePullModel() pulls modelId via Ollama /api/pull and pre-selects it for Step 3 Start Model
    // Called from: catalog [Download Model] buttons and custom model tag input in OllamaSetupGate
    // Connects to: useRuntimeStore.pullModel()
    const updated = await pullModel(modelId);
    if (updated) {
      setSelectedReadyModel(modelId.trim());
    }
  }

  const isBusy = busyAction !== "none";
  const detectionState = snapshot?.detectionState ?? "not_installed";
  const isOllamaDetected =
    detectionState === "running" || detectionState === "installed_stopped";
  const isDaemonReady = detectionState === "running";
  const needsExplicitConnect =
    detectionState === "installed_stopped" ||
    (detectionState === "running" && snapshot?.installSource === "none");
  const installedIds = new Set(
    (snapshot?.installedModels ?? []).map((m) => m.modelId)
  );
  const clampedPercent = Math.max(
    0,
    Math.min(100, Math.round(progress?.percent ?? 0))
  );

  return (
    <div
      className={`rounded-xl border border-emerald-500/35 bg-slate-950/85 ${
        compact ? "p-2.5 space-y-2.5" : "p-3.5 space-y-3"
      } text-xs text-slate-100 shadow-lg`}
    >
      {/* Header explaining Thought 2 requirement */}
      <div className="flex items-start justify-between gap-2">
        <div className="space-y-0.5">
          <div className="flex items-center gap-1.5 font-semibold text-emerald-300">
            <HardDrive className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
            <span>{title}</span>
          </div>
          <p className="text-[11px] leading-relaxed text-slate-300">
            Set up or connect your private on-device Ollama runtime before accessing local files &amp; folders.
          </p>
        </div>

        <button
          type="button"
          disabled={isBusy}
          onClick={() => void refreshSnapshot()}
          title="Re-scan device for Ollama"
          aria-label="Re-scan device for Ollama"
          className="rounded-lg p-1 text-slate-400 transition hover:bg-slate-800 hover:text-slate-200 disabled:opacity-40"
        >
          <RefreshCw className="h-3.5 w-3.5" />
        </button>
      </div>

      {/* Step 1: Detect / Connect or 1-Click Install Ollama */}
      <div className="rounded-lg border border-slate-800 bg-slate-900/80 p-2.5 space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-semibold text-slate-100">
            Step 1 — Connect or Install Ollama
          </span>
          {isOllamaDetected && (
            <span className="inline-flex items-center gap-1 rounded-full border border-emerald-500/40 bg-emerald-950/60 px-2 py-0.5 text-[10px] font-medium text-emerald-200">
              <CheckCircle2 className="h-3 w-3 text-emerald-400" />
              <span>✓ Ollama Detected on Your Device</span>
            </span>
          )}
        </div>

        {isOllamaDetected ? (
          <div className="space-y-2">
            <div className="truncate font-mono text-[10.5px] text-slate-400">
              {snapshot?.binaryPath
                ? `Binary: ${snapshot.binaryPath}`
                : "Daemon: 127.0.0.1:11434"}
            </div>

            {needsExplicitConnect ? (
              <button
                type="button"
                disabled={isBusy}
                onClick={() => void connectExisting()}
                className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white shadow transition hover:bg-emerald-500 disabled:opacity-50"
              >
                {busyAction === "connecting" ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <PlugZap className="h-3.5 w-3.5" />
                )}
                <span>Connect Ollama</span>
              </button>
            ) : (
              <div className="text-[11px] text-emerald-300">
                ✓ Local Ollama server is running on <code className="font-mono">127.0.0.1:11434</code>.
              </div>
            )}
          </div>
        ) : (
          <div className="space-y-2">
            <p className="text-[11px] text-slate-400">
              No Ollama installation detected yet. Install a private, app-managed Ollama runtime in one click (no terminal needed).
            </p>

            {busyAction === "installing" ? (
              <div className="space-y-1.5 rounded-lg border border-emerald-700/40 bg-slate-950/80 p-2">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="truncate text-emerald-200">
                    {progress?.message ?? "Installing Ollama..."}
                  </span>
                  <span className="shrink-0 font-mono font-semibold text-emerald-300">
                    {clampedPercent}%
                  </span>
                </div>
                <div className="h-2 w-full overflow-hidden rounded-full bg-slate-800">
                  <div
                    className="h-full rounded-full bg-gradient-to-r from-emerald-500 to-teal-300 transition-all duration-200"
                    style={{ width: `${clampedPercent}%` }}
                  />
                </div>
                <div className="flex items-center justify-between text-[10px] text-slate-400">
                  <span>
                    {progress && progress.totalBytes > 0
                      ? `${formatBytesHuman(progress.completedBytes)} / ${formatBytesHuman(progress.totalBytes)}`
                      : "Streaming verified HTTPS release..."}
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
            ) : (
              <button
                type="button"
                disabled={isBusy}
                onClick={() => void installOneClick()}
                className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white shadow transition hover:bg-emerald-500 disabled:opacity-50"
              >
                <Download className="h-3.5 w-3.5" />
                <span>1-Click Setup Ollama</span>
              </button>
            )}
          </div>
        )}
      </div>

      {/* Step 2 & Step 3: Choose & Download Model -> Start Model */}
      {isDaemonReady && snapshot && (
        <>
          <div className="rounded-lg border border-slate-800 bg-slate-900/80 p-2.5 space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-slate-100">
                Step 2 — Choose &amp; Download Local Model
              </span>
              <span className="text-[10px] text-slate-400">
                System RAM: {snapshot.systemRamGb} GB
              </span>
            </div>

            {/* Already-installed models on this device */}
            {snapshot.installedModels.length > 0 && (
              <div className="space-y-1.5">
                <div className="text-[10.5px] font-medium text-emerald-300">
                  Already Downloaded on Your Device:
                </div>
                {snapshot.installedModels.map((m) => {
                  const isStartingThis =
                    busyAction === "starting" && busyModelId === m.modelId;
                  return (
                    <div
                      key={m.modelId}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-600/40 bg-emerald-950/25 px-2.5 py-1.5"
                    >
                      <div className="min-w-0">
                        <div className="truncate font-mono text-[11px] font-semibold text-emerald-100">
                          {m.modelId}
                        </div>
                        <div className="text-[10px] text-slate-400">
                          {formatBytesHuman(m.sizeBytes)}
                          {m.parameterSize ? ` • ${m.parameterSize}` : ""}
                          {m.quantization ? ` • ${m.quantization}` : ""}
                        </div>
                      </div>
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => void handleStartAndUnlock(m.modelId)}
                        className="inline-flex items-center gap-1 rounded-lg bg-emerald-600 px-2.5 py-1 text-[11px] font-semibold text-white shadow hover:bg-emerald-500 disabled:opacity-50"
                      >
                        {isStartingThis ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Play className="h-3 w-3 fill-current" />
                        )}
                        <span>Start &amp; Unlock Local Files</span>
                      </button>
                    </div>
                  );
                })}
              </div>
            )}

            {/* Live model pull progress bar */}
            {busyAction === "pulling" && (
              <div className="space-y-1.5 rounded-lg border border-sky-600/45 bg-slate-950/85 p-2">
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
                      : "Pulling model layers via 127.0.0.1..."}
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

            {/* Hardware-scored recommended catalog */}
            <div className="space-y-1.5 max-h-44 overflow-y-auto pr-0.5">
              {snapshot.catalog.map((entry) => {
                const alreadyInstalled = installedIds.has(entry.modelId);
                return (
                  <div
                    key={entry.modelId}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-950/75 px-2.5 py-1.5"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="font-semibold text-slate-100">
                          {entry.displayName}
                        </span>
                        {entry.recommendedForDevice && (
                          <span className="rounded bg-emerald-900/75 px-1.5 py-0.5 text-[9.5px] font-medium text-emerald-200">
                            Recommended for {snapshot.systemRamGb}GB RAM
                          </span>
                        )}
                      </div>
                      <div className="text-[10px] text-slate-400">
                        <code className="font-mono">{entry.modelId}</code> • ~
                        {entry.approxDownloadGb.toFixed(1)} GB • Min {entry.minRamGb}GB RAM
                      </div>
                    </div>

                    {alreadyInstalled ? (
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => {
                          setSelectedReadyModel(entry.modelId);
                          void handleStartAndUnlock(entry.modelId);
                        }}
                        className="inline-flex items-center gap-1 rounded bg-emerald-700/85 px-2 py-1 text-[10.5px] font-semibold text-white hover:bg-emerald-600 disabled:opacity-50"
                      >
                        <Play className="h-2.5 w-2.5 fill-current" />
                        <span>Start Model</span>
                      </button>
                    ) : (
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => void handlePullModel(entry.modelId)}
                        className="inline-flex items-center gap-1 rounded bg-sky-600/90 px-2.5 py-1 text-[10.5px] font-medium text-white hover:bg-sky-500 disabled:opacity-50"
                      >
                        <Download className="h-3 w-3" />
                        <span>Download Model</span>
                      </button>
                    )}
                  </div>
                );
              })}
            </div>

            {/* Custom model tag pull form */}
            <div className="flex gap-1.5 pt-0.5">
              <input
                type="text"
                value={customTag}
                onChange={(e) => setCustomTag(e.target.value)}
                placeholder="Or custom tag (e.g. gemma3:4b)"
                className="min-w-0 flex-1 rounded border border-slate-700 bg-slate-950 px-2 py-1 text-xs text-slate-100 placeholder-slate-500 focus:border-sky-500 focus:outline-none"
              />
              <button
                type="button"
                disabled={isBusy || !customTag.trim()}
                onClick={() => {
                  const tag = customTag.trim();
                  setCustomTag("");
                  void handlePullModel(tag);
                }}
                className="inline-flex shrink-0 items-center gap-1 rounded bg-slate-800 px-2.5 py-1 text-[11px] font-medium text-slate-100 hover:bg-slate-700 disabled:opacity-40"
              >
                <Download className="h-3 w-3" />
                <span>Download Model</span>
              </button>
            </div>
          </div>

          {/* Step 3: Explicit Start Model Card */}
          {snapshot.installedModels.length > 0 && selectedReadyModel && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-500/45 bg-emerald-950/35 p-2.5">
              <div className="min-w-0">
                <div className="font-semibold text-emerald-200">
                  Step 3 — Start Model &amp; Unlock Local Files
                </div>
                <div className="truncate text-[10.5px] text-slate-300">
                  Ready to load <code className="font-mono text-emerald-300">{selectedReadyModel}</code> on 127.0.0.1
                </div>
              </div>
              <button
                type="button"
                disabled={isBusy}
                onClick={() => void handleStartAndUnlock(selectedReadyModel)}
                className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-500 px-3 py-1.5 text-xs font-semibold text-slate-950 shadow transition hover:bg-emerald-400 disabled:opacity-50"
              >
                {busyAction === "starting" ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Play className="h-3.5 w-3.5 fill-current" />
                )}
                <span>Start Model</span>
              </button>
            </div>
          )}
        </>
      )}

      {error && (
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
