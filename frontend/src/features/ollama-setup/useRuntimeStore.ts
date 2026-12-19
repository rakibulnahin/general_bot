// ============================================================================
// FILE SUMMARY: Modular Zustand runtime store (`useRuntimeStore.ts`) managing
// Ollama detection, 1-click installation, streaming model pulls, model deletion,
// active local model switching, and persistent global Start/Stop switches for
// both Local AI and Cloud/API AI across all chats.
// CONNECTIONS:
//   - Used by: OllamaSetupGate.tsx, LocalRuntimeControlCard.tsx, App.tsx,
//     OrbCompanion.tsx, ModelManager.tsx, CloudModelsPanel.tsx,
//     OnboardingWizard.tsx, FindModePanel.tsx, SettingsModal.tsx,
//     Composer.tsx, and MessageList.tsx.
//   - Calls: getRuntimeControlSnapshot, connectExistingOllama,
//     installOllamaOneClick, pullLocalModel, cancelOllamaOperation,
//     startAndActivateLocalModel, setGlobalLocalAiActive,
//     setGlobalCloudAiActive, and deleteInstalledLocalModel in tauriClient.ts.
// ============================================================================

import { create } from "zustand";
import {
  cancelOllamaOperation,
  connectExistingOllama,
  deleteInstalledLocalModel,
  getRuntimeControlSnapshot,
  installOllamaOneClick,
  pullLocalModel,
  setGlobalCloudAiActive,
  setGlobalLocalAiActive,
  startAndActivateLocalModel,
} from "../../shared/lib/tauriClient";
import type {
  OllamaSetupProgressEvent,
  RuntimeControlSnapshotDto,
} from "../../shared/types/ipc";
import { useAppStore } from "../window-shell/useAppStore";

export type RuntimeBusyAction =
  | "none"
  | "connecting"
  | "installing"
  | "pulling"
  | "starting"
  | "toggling_local"
  | "toggling_cloud"
  | "deleting";

export function formatBytesHuman(bytes: number): string {
  // formatBytesHuman() formats raw byte counts into readable MB or GB labels for progress bars and model cards
  // Called from: OllamaSetupGate.tsx and LocalRuntimeControlCard.tsx
  // Connects to: InstalledLocalModel.sizeBytes and OllamaSetupProgressEvent byte fields
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 MB";
  }
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) {
    return `${gb.toFixed(1)} GB`;
  }
  const mb = bytes / (1024 * 1024);
  return `${Math.max(0.1, mb).toFixed(1)} MB`;
}

async function syncAppShellHealth(): Promise<void> {
  // syncAppShellHealth() refreshes useAppStore local model health and cloud summarizer labels after runtime mutations
  // Called from: useRuntimeStore mutation actions after receiving an updated RuntimeControlSnapshotDto
  // Connects to: useAppStore.refreshModelHealth() and useAppStore.refreshSummarizerLabel()
  const appState = useAppStore.getState();
  await Promise.all([
    appState.refreshModelHealth(),
    appState.refreshSummarizerLabel(),
  ]);
}

interface RuntimeStoreState {
  snapshot: RuntimeControlSnapshotDto | null;
  progress: OllamaSetupProgressEvent | null;
  busyAction: RuntimeBusyAction;
  busyModelId: string | null;
  error: string | null;
  clearError: () => void;
  refreshSnapshot: () => Promise<RuntimeControlSnapshotDto | null>;
  connectExisting: () => Promise<RuntimeControlSnapshotDto | null>;
  installOneClick: () => Promise<RuntimeControlSnapshotDto | null>;
  pullModel: (modelId: string) => Promise<RuntimeControlSnapshotDto | null>;
  cancelOperation: () => Promise<void>;
  startModel: (modelId: string) => Promise<RuntimeControlSnapshotDto | null>;
  setLocalAiActive: (active: boolean) => Promise<RuntimeControlSnapshotDto | null>;
  setCloudAiActive: (active: boolean) => Promise<RuntimeControlSnapshotDto | null>;
  deleteModel: (modelId: string) => Promise<RuntimeControlSnapshotDto | null>;
}

export const useRuntimeStore = create<RuntimeStoreState>((set) => ({
  snapshot: null,
  progress: null,
  busyAction: "none",
  busyModelId: null,
  error: null,

  clearError: () => {
    // clearError() dismisses the active runtime setup or model control error banner
    // Called from: OllamaSetupGate.tsx and LocalRuntimeControlCard.tsx
    // Connects to: RuntimeStoreState.error
    set({ error: null });
  },

  refreshSnapshot: async () => {
    // refreshSnapshot() polls the backend for current Ollama detection, downloaded models, and global Start/Stop state
    // Called from: App.tsx bootstrap, OllamaSetupGate.tsx, and LocalRuntimeControlCard.tsx
    // Connects to: getRuntimeControlSnapshot() in frontend/src/shared/lib/tauriClient.ts
    try {
      const next = await getRuntimeControlSnapshot();
      set({ snapshot: next });
      return next;
    } catch (err) {
      set({ error: String(err) });
      return null;
    }
  },

  connectExisting: async () => {
    // connectExisting() connects GeneralBot to an already-installed Ollama binary or active 127.0.0.1:11434 daemon
    // Called from: [Connect Ollama] button in OllamaSetupGate.tsx
    // Connects to: connectExistingOllama() in frontend/src/shared/lib/tauriClient.ts
    set({ busyAction: "connecting", error: null });
    try {
      const next = await connectExistingOllama();
      set({ snapshot: next, busyAction: "none" });
      await syncAppShellHealth();
      return next;
    } catch (err) {
      set({ busyAction: "none", error: String(err) });
      return null;
    }
  },

  installOneClick: async () => {
    // installOneClick() downloads, extracts, and starts an app-managed Ollama runtime while updating progress
    // Called from: [1-Click Setup Ollama] button in OllamaSetupGate.tsx
    // Connects to: installOllamaOneClick() in frontend/src/shared/lib/tauriClient.ts
    set({
      busyAction: "installing",
      busyModelId: null,
      error: null,
      progress: {
        stage: "downloading_ollama",
        message: "Starting 1-click Ollama download...",
        completedBytes: 0,
        totalBytes: 0,
        percent: 0,
      },
    });
    try {
      const next = await installOllamaOneClick((ev) => {
        set({ progress: ev });
      });
      set({ snapshot: next, busyAction: "none", progress: null });
      await syncAppShellHealth();
      return next;
    } catch (err) {
      set({ busyAction: "none", progress: null, error: String(err) });
      return null;
    }
  },

  pullModel: async (modelId: string) => {
    // pullModel() downloads a local model via 127.0.0.1 Ollama /api/pull with live layer byte progress
    // Called from: [Download Model] buttons in OllamaSetupGate.tsx and LocalRuntimeControlCard.tsx
    // Connects to: pullLocalModel() in frontend/src/shared/lib/tauriClient.ts
    const trimmed = modelId.trim();
    if (!trimmed) {
      return null;
    }
    set({
      busyAction: "pulling",
      busyModelId: trimmed,
      error: null,
      progress: {
        stage: "pulling_model",
        message: `Preparing download for ${trimmed}...`,
        completedBytes: 0,
        totalBytes: 0,
        percent: 0,
      },
    });
    try {
      const next = await pullLocalModel(trimmed, (ev) => {
        set({ progress: ev });
      });
      set({
        snapshot: next,
        busyAction: "none",
        busyModelId: null,
        progress: null,
      });
      await syncAppShellHealth();
      return next;
    } catch (err) {
      set({
        busyAction: "none",
        busyModelId: null,
        progress: null,
        error: String(err),
      });
      return null;
    }
  },

  cancelOperation: async () => {
    // cancelOperation() cancels an active Ollama binary install or model download cleanly
    // Called from: [Cancel] button on progress bars in OllamaSetupGate.tsx and LocalRuntimeControlCard.tsx
    // Connects to: cancelOllamaOperation() in frontend/src/shared/lib/tauriClient.ts
    try {
      await cancelOllamaOperation();
    } catch (err) {
      set({ error: String(err) });
    } finally {
      set({ busyAction: "none", busyModelId: null, progress: null });
    }
  },

  startModel: async (modelId: string) => {
    // startModel() warm-loads modelId, sets it as the active global local model, and completes the local setup gate
    // Called from: [Start Model] and [Use & Start] buttons in OllamaSetupGate.tsx and LocalRuntimeControlCard.tsx
    // Connects to: startAndActivateLocalModel() in frontend/src/shared/lib/tauriClient.ts
    const trimmed = modelId.trim();
    if (!trimmed) {
      return null;
    }
    set({ busyAction: "starting", busyModelId: trimmed, error: null });
    try {
      const next = await startAndActivateLocalModel(trimmed);
      set({ snapshot: next, busyAction: "none", busyModelId: null });
      await syncAppShellHealth();
      return next;
    } catch (err) {
      set({ busyAction: "none", busyModelId: null, error: String(err) });
      return null;
    }
  },

  setLocalAiActive: async (active: boolean) => {
    // setLocalAiActive() toggles the global persistent Start/Stop state for Local AI across all chats
    // Called from: LocalRuntimeControlCard.tsx global Local Model Start/Stop button
    // Connects to: setGlobalLocalAiActive() in frontend/src/shared/lib/tauriClient.ts
    set({ busyAction: "toggling_local", error: null });
    try {
      const next = await setGlobalLocalAiActive(active);
      set({ snapshot: next, busyAction: "none" });
      await syncAppShellHealth();
      return next;
    } catch (err) {
      set({ busyAction: "none", error: String(err) });
      return null;
    }
  },

  setCloudAiActive: async (active: boolean) => {
    // setCloudAiActive() toggles the global persistent Start/Stop state for Cloud/API models across all chats
    // Called from: LocalRuntimeControlCard.tsx and CloudModelsPanel.tsx Start/Stop buttons
    // Connects to: setGlobalCloudAiActive() in frontend/src/shared/lib/tauriClient.ts
    set({ busyAction: "toggling_cloud", error: null });
    try {
      const next = await setGlobalCloudAiActive(active);
      set({ snapshot: next, busyAction: "none" });
      await syncAppShellHealth();
      return next;
    } catch (err) {
      set({ busyAction: "none", error: String(err) });
      return null;
    }
  },

  deleteModel: async (modelId: string) => {
    // deleteModel() unloads modelId if resident in RAM and deletes its downloaded weights from this device
    // Called from: [Confirm Delete] button in LocalRuntimeControlCard.tsx
    // Connects to: deleteInstalledLocalModel() in frontend/src/shared/lib/tauriClient.ts
    set({ busyAction: "deleting", busyModelId: modelId, error: null });
    try {
      const next = await deleteInstalledLocalModel(modelId);
      set({ snapshot: next, busyAction: "none", busyModelId: null });
      await syncAppShellHealth();
      return next;
    } catch (err) {
      set({ busyAction: "none", busyModelId: null, error: String(err) });
      return null;
    }
  },
}));
