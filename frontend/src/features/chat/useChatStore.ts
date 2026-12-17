// ============================================================================
// FILE SUMMARY: Zustand store driving chat sessions, streaming Two-Lane turn
// events, pending permission/query-preview modals, and inline guardrail banners.
// CONNECTIONS:
//   - Used by: OrbCompanion.tsx, MessageList.tsx, Composer.tsx,
//     PermissionModal.tsx, QueryPreviewModal.tsx, and GuardrailBanner.tsx.
//   - Calls: createChat, getChat, listChats, streamChatTurn in tauriClient.ts.
// ============================================================================

import { create } from "zustand";
import {
  createChat,
  getChat,
  listChats,
  streamChatTurn,
} from "../../shared/lib/tauriClient";
import type {
  ChatStreamEvent,
  ChatSummary,
  LanePlan,
  SearchScope,
  SourceCard,
  StoredMessage,
} from "../../shared/types/ipc";

export interface PendingPermissionPrompt {
  requestId: string;
  kind: "protected_path" | "mcp_trust";
  destination: string;
  reason: string;
  preview: string;
}

export interface PendingQueryPreview {
  requestId: string;
  queryText: string;
  destination: string;
  rewritten: boolean;
  strict: boolean;
  piiWarnings: string[];
}

export interface AddedGuardrailNotice {
  ruleId: string;
  scope: "global" | "chat";
  targetPath: string;
  policy: "deny" | "ask";
}

interface ChatStoreState {
  chats: ChatSummary[];
  activeChatId: string | null;
  activeChatTaint: "clean" | "local_touched";
  messages: StoredMessage[];
  isStreaming: boolean;
  streamingText: string;
  streamingPlan: LanePlan | null;
  streamingSources: SourceCard[];
  activityLine: string | null;
  pendingPermission: PendingPermissionPrompt | null;
  pendingQueryPreview: PendingQueryPreview | null;
  recentGuardrailNotice: AddedGuardrailNotice | null;
  errorBanner: string | null;

  initializeChats: () => Promise<void>;
  selectChat: (chatId: string) => Promise<void>;
  startNewChat: () => Promise<string>;
  refreshChatList: (searchQuery?: string) => Promise<void>;
  sendUserPrompt: (prompt: string, scope: SearchScope) => Promise<void>;
  clearPermissionModal: () => void;
  clearQueryPreviewModal: () => void;
  dismissGuardrailNotice: () => void;
}

export const useChatStore = create<ChatStoreState>((set, get) => ({
  chats: [],
  activeChatId: null,
  activeChatTaint: "clean",
  messages: [],
  isStreaming: false,
  streamingText: "",
  streamingPlan: null,
  streamingSources: [],
  activityLine: null,
  pendingPermission: null,
  pendingQueryPreview: null,
  recentGuardrailNotice: null,
  errorBanner: null,

  initializeChats: async () => {
    // initializeChats() loads saved chats on app launch or creates the initial chat if none exist
    // Called from: frontend/src/app/App.tsx
    // Connects to: listChats() / createChat() in frontend/src/shared/lib/tauriClient.ts
    const existing = await listChats();
    if (existing.length > 0) {
      set({ chats: existing });
      await get().selectChat(existing[0].id);
    } else {
      await get().startNewChat();
    }
  },

  selectChat: async (chatId: string) => {
    // selectChat() loads persisted messages, verified citations, and sticky laneTaint for chatId
    // Called from: OrbCompanion.tsx and initializeChats()
    // Connects to: getChat(chatId) -> backend/src-tauri/src/commands/chat.rs
    const detail = await getChat(chatId);
    set({
      activeChatId: detail.chat.id,
      activeChatTaint: detail.chat.laneTaint,
      messages: detail.messages,
      errorBanner: null,
      recentGuardrailNotice: null,
    });
  },

  startNewChat: async () => {
    // startNewChat() creates a new untainted chat session and activates it
    // Called from: OrbCompanion.tsx and sendUserPrompt()
    // Connects to: createChat() -> backend/src-tauri/src/commands/chat.rs
    const detail = await createChat();
    const updatedList = await listChats();
    set({
      chats: updatedList,
      activeChatId: detail.chat.id,
      activeChatTaint: detail.chat.laneTaint,
      messages: detail.messages,
      errorBanner: null,
    });
    return detail.chat.id;
  },

  refreshChatList: async (searchQuery?: string) => {
    // refreshChatList() reloads pinned/recent chats (with optional FTS5 chat history filter)
    // Called from: OrbCompanion.tsx
    // Connects to: listChats() -> backend/src-tauri/src/commands/chat.rs
    const list = await listChats(searchQuery);
    set({ chats: list });
  },

  sendUserPrompt: async (prompt: string, scope: SearchScope) => {
    // sendUserPrompt() streams a Two-Lane turn over a Tauri Channel and reloads persisted state on finish
    // Called from: Composer.tsx and MessageList.tsx ('Search the web for this' button)
    // Connects to: streamChatTurn() -> backend/src-tauri/src/commands/chat.rs (send_message)
    let chatId = get().activeChatId;
    if (!chatId) {
      chatId = await get().startNewChat();
    }

    const optimisticUserMsg: StoredMessage = {
      seq: Date.now(),
      id: `temp-${Date.now()}`,
      chatId,
      role: "user",
      content: prompt,
      originTag: "user_prompt",
      lane: "none",
      status: "complete",
      scrubbed: false,
      tokenCount: 0,
      createdAt: Math.floor(Date.now() / 1000),
      sources: [],
      provenance: null,
    };

    set((s) => ({
      messages: [...s.messages, optimisticUserMsg],
      isStreaming: true,
      streamingText: "",
      streamingPlan: null,
      streamingSources: [],
      activityLine: "Routing turn...",
      errorBanner: null,
    }));

    function handleStreamEvent(ev: ChatStreamEvent): void {
      // handleStreamEvent() processes incremental tokens, tool progress, modals, and verified sources
      // Called from: Tauri Channel.onmessage inside streamChatTurn
      // Connects to: MessageList.tsx, PermissionModal.tsx, QueryPreviewModal.tsx, GuardrailBanner.tsx
      switch (ev.event) {
        case "turnStarted":
          set({ streamingPlan: ev.data.plan });
          break;
        case "toolStarted":
          set({
            activityLine: `${ev.data.lane.toUpperCase()}: ${ev.data.toolName} (${ev.data.querySummary})`,
          });
          break;
        case "toolCompleted":
          set({
            activityLine: `${ev.data.toolName}: ${ev.data.hitCount} hits (${ev.data.latencyMs} ms)`,
          });
          break;
        case "queryPreview":
          set({ pendingQueryPreview: ev.data });
          break;
        case "permissionRequired":
          set({ pendingPermission: ev.data });
          break;
        case "guardrailRuleAdded":
          set({ recentGuardrailNotice: ev.data });
          break;
        case "token":
          set((s) => ({ streamingText: s.streamingText + ev.data.delta }));
          break;
        case "sourcesChecked":
          set({ streamingSources: ev.data.sources });
          break;
        case "turnCompleted":
          set({
            activityLine: `Completed in ${ev.data.totalLatencyMs} ms`,
          });
          break;
        case "turnError":
          set({ errorBanner: ev.data.message, isStreaming: false });
          break;
      }
    }

    try {
      await streamChatTurn(chatId, prompt, scope, handleStreamEvent);
      const refreshed = await getChat(chatId);
      const updatedList = await listChats();
      set({
        chats: updatedList,
        activeChatTaint: refreshed.chat.laneTaint,
        messages: refreshed.messages,
        isStreaming: false,
        streamingText: "",
      });
    } catch (err) {
      set({
        isStreaming: false,
        errorBanner: String(err),
      });
    }
  },

  clearPermissionModal: () => {
    // clearPermissionModal() dismisses the active protected-path / MCP trust modal state
    // Called from: PermissionModal.tsx after resolvePermissionPrompt()
    // Connects to: useChatStore.pendingPermission
    set({ pendingPermission: null });
  },

  clearQueryPreviewModal: () => {
    // clearQueryPreviewModal() dismisses the outbound web QueryPreview modal state
    // Called from: QueryPreviewModal.tsx after resolvePermissionPrompt()
    // Connects to: useChatStore.pendingQueryPreview
    set({ pendingQueryPreview: null });
  },

  dismissGuardrailNotice: () => {
    // dismissGuardrailNotice() hides the inline guardrail confirmation pill
    // Called from: GuardrailBanner.tsx
    // Connects to: useChatStore.recentGuardrailNotice
    set({ recentGuardrailNotice: null });
  },
}));
