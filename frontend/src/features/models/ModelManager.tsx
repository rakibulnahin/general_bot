// ============================================================================
// FILE SUMMARY: AI Models & Runtime Manager (`ModelManager.tsx`, the `AI` tab)
// mounting the modular `LocalRuntimeControlCard` (global Local & Cloud Start/Stop
// switches, 1-click Ollama setup, downloaded models, and catalog pulls),
// `CloudModelsPanel` (multi-provider Web-lane Cloud AI models & Keychain API keys),
// and bundled offline embedder residency status.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/window-shell/OrbCompanion.tsx when `activeDrawer === "models"`.
//   - Renders: LocalRuntimeControlCard.tsx and CloudModelsPanel.tsx.
//   - Calls: getModelStatus in tauriClient.ts.
// ============================================================================

import { Cpu, X } from "lucide-react";
import { useEffect, useState } from "react";
import { getModelStatus } from "../../shared/lib/tauriClient";
import type { ModelStatusDto } from "../../shared/types/ipc";
import { LocalRuntimeControlCard } from "../ollama-setup/LocalRuntimeControlCard";
import { useAppStore } from "../window-shell/useAppStore";
import { CloudModelsPanel } from "./CloudModelsPanel";

export function ModelManager() {
  // ModelManager() mounts global Local/Cloud runtime controls, downloaded local models, and Web-lane API keys
  // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
  // Connects to: LocalRuntimeControlCard, CloudModelsPanel, and getModelStatus()
  const { setDrawer } = useAppStore();
  const [embedderStatus, setEmbedderStatus] = useState<ModelStatusDto | null>(null);

  useEffect(() => {
    async function loadEmbedderStatus(): Promise<void> {
      // loadEmbedderStatus() fetches bundled offline embedder residency metadata for display
      // Called from: ModelManager mount useEffect
      // Connects to: getModelStatus() in frontend/src/shared/lib/tauriClient.ts
      try {
        setEmbedderStatus(await getModelStatus());
      } catch {
        setEmbedderStatus(null);
      }
    }

    void loadEmbedderStatus();
  }, []);

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto space-y-3"
      aria-label="AI Models and Runtime Manager"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div className="flex items-center gap-1.5 text-slate-100">
          <Cpu className="h-4 w-4 text-emerald-400" />
          <h2 className="text-sm font-semibold">AI Models &amp; Runtime Control</h2>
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

      <LocalRuntimeControlCard />

      <CloudModelsPanel />

      {embedderStatus && (
        <div className="rounded-lg border border-slate-800 bg-slate-950/60 px-2.5 py-2 text-[11px] text-slate-400">
          Offline Search Embedder:{" "}
          <strong className="text-slate-200">{embedderStatus.embedderModel}</strong> (
          {embedderStatus.embedderResident ? "loaded in RAM" : "idle-unloaded"})
        </div>
      )}
    </section>
  );
}
