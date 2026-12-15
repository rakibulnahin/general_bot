// ============================================================================
// FILE SUMMARY: Global Zustand store managing the Orb window state (`orb` |
// `ring` | `history` | `expanded`), initial boot window synchronization, active
// tool drawer, search scope, interactive prompt prefill, and live model status.
// CONNECTIONS:
//   - Used by: frontend/src/app/App.tsx, OrbCompanion.tsx, MessageList.tsx,
//     Composer.tsx, and feature drawers.
//   - Calls: setWindowModeIpc and getModelStatus in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import { create } from "zustand";
import { getModelStatus, setWindowModeIpc } from "../../shared/lib/tauriClient";
import type { SearchScope, WebSummarizerMode, WindowMode } from "../../shared/types/ipc";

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

export type OrbVisualMode = "orb" | "ring" | "history" | "expanded";

interface AppStoreState {
  windowVisualMode: OrbVisualMode;
  hasSyncedWindowOnce: boolean;
  activeDrawer: ActiveDrawer;
  scope: SearchScope;
  composerPrefill: string;
  activeLocalModel: string;
  localRuntimeOnline: boolean;
  webSummarizer: WebSummarizerMode;
  setDrawer: (drawer: ActiveDrawer) => void;
  setScope: (scope: SearchScope) => void;
  setComposerPrefill: (prefill: string) => void;
  setWebSummarizerLocalState: (mode: WebSummarizerMode) => void;
  syncWindowMode: (mode: OrbVisualMode) => Promise<void>;
  quitApplication: () => Promise<void>;
  refreshModelHealth: () => Promise<void>;
}

export const useAppStore = create<AppStoreState>((set, get) => ({
  windowVisualMode: "expanded",
  hasSyncedWindowOnce: false,
  activeDrawer: "none",
  scope: "auto",
  composerPrefill: "",
  activeLocalModel: "qwen2.5:7b",
  localRuntimeOnline: false,
  webSummarizer: "local",

  setDrawer: (drawer: ActiveDrawer) => {
    // setDrawer() opens or toggles a tool panel (Find, Privacy, Guardrails, Models, Memory, Audit, Settings)
    // Called from: OrbCompanion.tsx, MessageList.tsx, and drawer close buttons across frontend/src/features/**
    // Connects to: OrbCompanion.tsx glass drawer surface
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

  setWebSummarizerLocalState: (mode: WebSummarizerMode) => {
    // setWebSummarizerLocalState() syncs the Web summarizer badge ('local' | 'gemini')
    // Called from: SettingsModal.tsx and App.tsx initialization
    // Connects to: OrbCompanion.tsx chat header indicator
    set({ webSummarizer: mode });
  },

  syncWindowMode: async (mode: OrbVisualMode) => {
    // syncWindowMode() resizes the transparent Tauri window anchored on the bottom-right Orb and always enforces size on boot
    // Called from: OrbCompanion.tsx and App.tsx
    // Connects to: setWindowModeIpc() -> backend/src-tauri/src/commands/window.rs
    const state = get();
    if (state.hasSyncedWindowOnce && state.windowVisualMode === mode) {
      return;
    }
    set({ windowVisualMode: mode, hasSyncedWindowOnce: true });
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
}));
