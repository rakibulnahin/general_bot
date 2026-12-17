// ============================================================================
// FILE SUMMARY: AI Models & Runtime Manager (`ModelManager.tsx`, the `AI` tab)
// combining Multi-Provider Web-Lane Cloud AI Models & Keychain API Keys
// (`CloudModelsPanel`) with Local `127.0.0.1` Ollama / `llama-server` health,
// detected system RAM, bundled embedder residency, and local model catalog.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/window-shell/OrbCompanion.tsx when `activeDrawer === "models"`.
//   - Renders: CloudModelsPanel.tsx.
//   - Calls: getModelStatus, listModelCatalog, selectLocalModel in tauriClient.ts
//     and useAppStore.refreshModelHealth().
// ============================================================================

import { Check, Cpu, RefreshCw, X } from "lucide-react";
import { useEffect, useState } from "react";
import {
  getModelStatus,
  listModelCatalog,
  selectLocalModel,
} from "../../shared/lib/tauriClient";
import type { ModelCatalogEntry, ModelStatusDto } from "../../shared/types/ipc";
import { useAppStore } from "../window-shell/useAppStore";
import { CloudModelsPanel } from "./CloudModelsPanel";

export function ModelManager() {
  // ModelManager() lets users inspect hardware recommendations and select strictly local models
  // Called from: frontend/src/app/App.tsx
  // Connects to: backend/src-tauri/src/commands/models.rs
  const { setDrawer, refreshModelHealth } = useAppStore();
  const [status, setStatus] = useState<ModelStatusDto | null>(null);
  const [catalog, setCatalog] = useState<ModelCatalogEntry[]>([]);
  const [customModel, setCustomModel] = useState("");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  async function loadAll(): Promise<void> {
    // loadAll() fetches current 127.0.0.1 model status and hardware-scored model catalog
    // Called from: useEffect and refresh button in ModelManager
    // Connects to: getModelStatus() and listModelCatalog() in tauriClient.ts
    const [st, cat] = await Promise.all([getModelStatus(), listModelCatalog()]);
    setStatus(st);
    setCatalog(cat);
    await refreshModelHealth();
  }

  useEffect(() => {
    void loadAll();
  }, []);

  async function handleChooseModel(modelId: string): Promise<void> {
    // handleChooseModel() validates that modelId is not remote-routed and sets it active
    // Called from: catalog [Select] buttons and custom model form in ModelManager
    // Connects to: selectLocalModel() -> backend/src-tauri/src/commands/models.rs
    setErrorMsg(null);
    try {
      const next = await selectLocalModel(modelId);
      setStatus(next);
      await refreshModelHealth();
    } catch (err) {
      setErrorMsg(String(err));
    }
  }

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto space-y-3"
      aria-label="Local Model Manager"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div className="flex items-center gap-1.5 text-slate-100">
          <Cpu className="h-4 w-4 text-emerald-400" />
          <h2 className="text-sm font-semibold">AI Models &amp; API Keys</h2>
        </div>
        <button
          type="button"
          onClick={() => setDrawer("none")}
          aria-label="Close Model Manager"
          className="rounded p-1 text-slate-400 hover:bg-slate-800"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <CloudModelsPanel />

      <div className="pt-1 text-xs font-semibold text-emerald-300">
        Local Offline Models &amp; Embedder (127.0.0.1)
      </div>

      {status && (
        <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-1">
          <div className="flex items-center justify-between">
            <span>
              Local Runtime (127.0.0.1):{" "}
              <strong className={status.runtimeOnline ? "text-emerald-300" : "text-amber-300"}>
                {status.runtimeOnline ? "Online" : "Offline (start Ollama or sidecar)"}
              </strong>
            </span>
            <button
              type="button"
              onClick={() => void loadAll()}
              aria-label="Refresh local runtime health"
              className="rounded p-1 text-slate-400 hover:bg-slate-800"
            >
              <RefreshCw className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="text-[11px] text-slate-400">
            Detected System RAM: <strong>{status.systemRamGb} GB</strong> • Idle auto-unload: 5 min
          </div>
          <div className="text-[11px] text-slate-400">
            Offline Embedder: <strong>{status.embedderModel}</strong> (
            {status.embedderResident ? "loaded" : "idle-unloaded"})
          </div>
        </div>
      )}

      <div className="space-y-2">
        {catalog.map((m) => {
          const isActive = status?.activeLocalModel === m.modelId;
          return (
            <div
              key={m.modelId}
              className={`rounded-lg border p-2.5 text-xs ${
                isActive
                  ? "border-emerald-600/70 bg-emerald-950/30"
                  : "border-slate-800 bg-slate-950/60"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="font-semibold text-slate-100">{m.displayName}</span>
                {m.recommendedForDevice && (
                  <span className="rounded bg-emerald-900/70 px-1.5 py-0.5 text-[10px] text-emerald-200">
                    Recommended for {status?.systemRamGb}GB RAM
                  </span>
                )}
              </div>
              <div className="mt-1 text-[11px] text-slate-400">
                ID: <code className="font-mono">{m.modelId}</code> • Min RAM: {m.minRamGb}GB •{" "}
                {(m.contextTokens / 1024).toFixed(0)}K ctx
              </div>
              <div className="mt-0.5 text-[10px] text-slate-500">
                License: {m.license}
              </div>
              <div className="mt-2">
                <button
                  type="button"
                  onClick={() => void handleChooseModel(m.modelId)}
                  className={`inline-flex items-center gap-1 rounded px-2.5 py-1 text-[11px] font-medium ${
                    isActive
                      ? "bg-emerald-700 text-white"
                      : "bg-slate-800 text-slate-200 hover:bg-slate-700"
                  }`}
                >
                  {isActive && <Check className="h-3 w-3" />}
                  {isActive ? "Active Local Model" : "Use This Model"}
                </button>
              </div>
            </div>
          );
        })}
      </div>

      <div className="flex gap-1.5">
        <input
          type="text"
          value={customModel}
          onChange={(e) => setCustomModel(e.target.value)}
          placeholder="Custom local model tag (e.g. gemma3:4b)"
          className="flex-1 rounded border border-slate-700 bg-slate-950 px-2 py-1.5 text-xs text-slate-100"
        />
        <button
          type="button"
          onClick={() => {
            if (customModel.trim()) {
              void handleChooseModel(customModel.trim());
              setCustomModel("");
            }
          }}
          className="rounded bg-emerald-600 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
        >
          Select
        </button>
      </div>

      {errorMsg && (
        <div className="rounded bg-rose-950/80 p-2 text-xs text-rose-200">{errorMsg}</div>
      )}
    </section>
  );
}
