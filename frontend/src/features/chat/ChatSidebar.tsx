// ============================================================================
// FILE SUMMARY: Saved Chats Drawer (`ChatSidebar.tsx`) supporting FTS5 chat
// history search, reopening past sessions across reboots, pinning/saving
// important chats, starting new chats, and secure cascading chat deletion.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `activeDrawer === "chats"`.
//   - Calls: useChatStore (`selectChat`, `startNewChat`, `refreshChatList`),
//     togglePinChat(), and deleteChat() in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import { Pin, Plus, Trash2, X } from "lucide-react";
import { useState } from "react";
import { deleteChat, togglePinChat } from "../../shared/lib/tauriClient";
import { useAppStore } from "../window-shell/useAppStore";
import { useChatStore } from "./useChatStore";

export function ChatSidebar() {
  // ChatSidebar() renders pinned and recent persisted chats with search, pin, and secure delete controls
  // Called from: frontend/src/app/App.tsx
  // Connects to: useChatStore and backend/src-tauri/src/commands/chat.rs
  const [filter, setFilter] = useState("");
  const setDrawer = useAppStore((s) => s.setDrawer);
  const { chats, activeChatId, selectChat, startNewChat, refreshChatList } =
    useChatStore();

  async function handleFilterChange(val: string): Promise<void> {
    // handleFilterChange() filters saved chats via messages_fts as the user types
    // Called from: ChatSidebar search input onChange
    // Connects to: useChatStore.refreshChatList()
    setFilter(val);
    await refreshChatList(val.trim() || undefined);
  }

  async function handleDelete(chatId: string): Promise<void> {
    // handleDelete() securely deletes a chat (cascading memories, citations, per-chat rules, and logs)
    // Called from: Trash button on a chat row in ChatSidebar
    // Connects to: deleteChat() -> backend/src-tauri/src/commands/chat.rs
    await deleteChat(chatId);
    const nextList = await useChatStore.getState().chats.filter((c) => c.id !== chatId);
    await refreshChatList(filter.trim() || undefined);
    if (activeChatId === chatId) {
      if (nextList.length > 0) {
        await selectChat(nextList[0].id);
      } else {
        await startNewChat();
      }
    }
  }

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto"
      aria-label="Saved Chats"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <h2 className="text-sm font-semibold text-slate-100">Saved Chats</h2>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={async () => {
              await startNewChat();
              setDrawer("none");
            }}
            className="inline-flex items-center gap-1 rounded bg-emerald-600 px-2 py-1 text-xs font-medium text-white hover:bg-emerald-500"
          >
            <Plus className="h-3.5 w-3.5" /> New
          </button>
          <button
            type="button"
            onClick={() => setDrawer("none")}
            aria-label="Close chats list"
            className="rounded p-1 text-slate-400 hover:bg-slate-800"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      <input
        type="text"
        value={filter}
        onChange={(e) => void handleFilterChange(e.target.value)}
        placeholder="Search past chats..."
        aria-label="Search past chats"
        className="mt-2 rounded border border-slate-700 bg-slate-950 px-2.5 py-1.5 text-xs text-slate-100 focus:border-emerald-500 focus:outline-none"
      />

      <ul className="mt-2.5 space-y-1.5 flex-1">
        {chats.map((c) => (
          <li
            key={c.id}
            className={`flex items-center justify-between gap-2 rounded border p-2 text-xs ${
              c.id === activeChatId
                ? "border-emerald-600/60 bg-emerald-950/30"
                : "border-slate-800 bg-slate-950/60 hover:border-slate-700"
            }`}
          >
            <button
              type="button"
              onClick={async () => {
                await selectChat(c.id);
                setDrawer("none");
              }}
              className="flex-1 truncate text-left"
            >
              <div className="truncate font-medium text-slate-100">{c.title}</div>
              <div className="text-[10px] text-slate-400">
                {c.laneTaint === "local_touched" ? "🔒 Local-touched" : "Clean"} •{" "}
                {c.isPinned ? "Pinned" : "Saved"}
              </div>
            </button>

            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={async () => {
                  await togglePinChat(c.id, !c.isPinned);
                  await refreshChatList(filter.trim() || undefined);
                }}
                aria-label={c.isPinned ? "Unpin chat" : "Pin chat"}
                className={`rounded p-1 hover:bg-slate-800 ${
                  c.isPinned ? "text-amber-400" : "text-slate-400"
                }`}
              >
                <Pin className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => void handleDelete(c.id)}
                aria-label="Securely delete chat and memories"
                className="rounded p-1 text-slate-400 hover:bg-rose-950 hover:text-rose-300"
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
