// ============================================================================
// FILE SUMMARY: Global Zustand store managing the fixed-canvas Orb hit-region
// mode (`orb` | `ring` | `history` | `expanded` | `modal`), active tool drawer,
// search scope, interactive prompt prefill, and live local model health.
// CONNECTIONS:
//   - Used by: frontend/src/app/App.tsx, OrbCompanion.tsx, MessageList.tsx,
//     Composer.tsx, and feature drawers.
//   - Calls: setWindowModeIpc, getModelStatus and listLlmProviders in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import { create } from "zustand";
import { getModelStatus, listLlmProviders, setWindowModeIpc } from "../../shared/lib/tauriClient";
import type { SearchScope, WindowMode } from "../../shared/types/ipc";

export type ActiveDrawer =
  | "none"
  | "chats"
  | "find"
  | "privacy"
  | "guardrails"
  | "models"
  | "memories"
  | "audit"
  | "settings";

export type OrbVisualMode = "orb" | "ring" | "history" | "expanded" | "modal";

interface AppStoreState {
  windowVisualMode: OrbVisualMode | null;
  activeDrawer: ActiveDrawer;
  scope: SearchScope;
  composerPrefill: string;
  activeLocalModel: string;
  localRuntimeOnline: boolean;
  activeSummarizerLabel: string;
  setDrawer: (drawer: ActiveDrawer) => void;
  setScope: (scope: SearchScope) => void;
  setComposerPrefill: (prefill: string) => void;
  syncWindowMode: (mode: OrbVisualMode) => Promise<void>;
  quitApplication: () => Promise<void>;
  refreshModelHealth: () => Promise<void>;
  refreshSummarizerLabel: () => Promise<void>;
}

export const useAppStore = create<AppStoreState>((set, get) => ({
  windowVisualMode: null,
  activeDrawer: "none",
  scope: "auto",
  composerPrefill: "",
  activeLocalModel: "qwen2.5:7b",
  localRuntimeOnline: false,
  activeSummarizerLabel: "Local",

  setDrawer: (drawer: ActiveDrawer) => {
    // setDrawer() opens or toggles a tool panel (Find, Privacy, Guardrails, Models, Memory, Audit, Settings)
    // Called from: OrbCompanion.tsx, MessageList.tsx, and drawer close buttons across frontend/src/features/**
    // Connects to: OrbCompanion.tsx frosted glass drawer surface
    set((s) => ({
      activeDrawer: drawer === "none" ? "none" : s.activeDrawer === drawer ? "none" : drawer,
    }));
  },

  setScope: (scope: SearchScope) => {
    // setScope() updates the search routing toggle ('auto' | 'device' | 'web')
    // Called from: frontend/src/features/chat/Composer.tsx and MessageList.tsx starter cards
    // Connects to: send_message IPC parameter in frontend/src/features/chat/useChatStore.ts
    set({ scope });
  },

  setComposerPrefill: (prefill: string) => {
    // setComposerPrefill() populates and focuses the chat input box from interactive quick-action cards
    // Called from: frontend/src/features/chat/MessageList.tsx and Composer.tsx
    // Connects to: Composer.tsx textarea state
    set({ composerPrefill: prefill });
  },

  syncWindowMode: async (mode: OrbVisualMode) => {
    // syncWindowMode() updates the Rust click-through hit region whenever the visible Orb state changes
    // Called from: OrbCompanion.tsx and App.tsx
    // Connects to: setWindowModeIpc() -> backend/src-tauri/src/commands/window.rs
    if (get().windowVisualMode === mode) {
      return;
    }
    set({ windowVisualMode: mode });
    await setWindowModeIpc(mode as WindowMode);
  },

  quitApplication: async () => {
    // quitApplication() triggers full graceful termination (flushing WAL & unloading local LLM)
    // Called from: OrbCompanion.tsx hover red '×' button
    // Connects to: setWindowModeIpc("quit") -> backend/src-tauri/src/lib.rs CleanQuit
    await setWindowModeIpc("quit");
  },

  refreshModelHealth: async () => {
    // refreshModelHealth() polls 127.0.0.1 LLM reachability and active local model name
    // Called from: frontend/src/app/App.tsx and ModelManager.tsx
    // Connects to: getModelStatus() -> backend/src-tauri/src/commands/models.rs
    try {
      const status = await getModelStatus();
      set({
        activeLocalModel: status.activeLocalModel,
        localRuntimeOnline: status.runtimeOnline,
      });
    } catch {
      set({ localRuntimeOnline: false });
    }
  },

  refreshSummarizerLabel: async () => {
    // refreshSummarizerLabel() recomputes the Web-answer model badge ('Local' or '<name> (<modelId>)')
    // Called from: frontend/src/app/App.tsx and CloudModelsPanel.tsx after provider changes
    // Connects to: listLlmProviders() -> backend/src-tauri/src/commands/settings.rs
    try {
      const active = (await listLlmProviders()).find((p) => p.isActive && p.enabled);
      set({
        activeSummarizerLabel: active ? `${active.name} (${active.modelId})` : "Local",
      });
    } catch {
      set({ activeSummarizerLabel: "Local" });
    }
  },
}));
