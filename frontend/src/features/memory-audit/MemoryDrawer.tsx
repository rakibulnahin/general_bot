// ============================================================================
// FILE SUMMARY: Per-Chat Memory Inspector (`MemoryDrawer.tsx`) displaying split
// `summaryPublic` vs. `summaryLocal` summaries and origin-tagged facts (`user`,
// `web`, `local`) with 1-click deletion (§6.2.6, §6.8-B).
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `activeDrawer === "memories"`.
//   - Calls: getChatMemories() and deleteChatMemory() in tauriClient.ts.
// ============================================================================

import { Brain, Trash2, X } from "lucide-react";
import { useEffect, useState } from "react";
import { deleteChatMemory, getChatMemories } from "../../shared/lib/tauriClient";
import type { ChatMemoriesDto } from "../../shared/types/ipc";
import { useChatStore } from "../chat/useChatStore";
import { useAppStore } from "../window-shell/useAppStore";

export function MemoryDrawer() {
  // MemoryDrawer() renders split public/local summaries and deletable memory facts for the active chat
  // Called from: frontend/src/app/App.tsx
  // Connects to: backend/src-tauri/src/commands/memory_audit.rs
  const setDrawer = useAppStore((s) => s.setDrawer);
  const activeChatId = useChatStore((s) => s.activeChatId);
  const [data, setData] = useState<ChatMemoriesDto | null>(null);

  async function reloadMemories(): Promise<void> {
    // reloadMemories() fetches stored split summaries and facts for activeChatId
    // Called from: useEffect and fact delete handler in MemoryDrawer
    // Connects to: getChatMemories() in frontend/src/shared/lib/tauriClient.ts
    if (!activeChatId) {
      return;
    }
    setData(await getChatMemories(activeChatId));
  }

  useEffect(() => {
    void reloadMemories();
  }, [activeChatId]);

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto space-y-3"
      aria-label="Per-Chat Memory Inspector"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div className="flex items-center gap-1.5 text-slate-100">
          <Brain className="h-4 w-4 text-emerald-400" />
          <h2 className="text-sm font-semibold">This Chat&apos;s Saved Memories</h2>
        </div>
        <button
          type="button"
          onClick={() => setDrawer("none")}
          aria-label="Close Memory Drawer"
          className="rounded p-1 text-slate-400 hover:bg-slate-800"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      {data && (
        <>
          <div className="rounded border border-slate-800 bg-slate-950/60 p-2 text-xs space-y-1">
            <div className="font-semibold text-sky-300">Public Summary (User/Web only)</div>
            <p className="text-slate-300">
              {data.summaryPublic || "No public rolling summary generated yet."}
            </p>
          </div>

          <div className="rounded border border-slate-800 bg-slate-950/60 p-2 text-xs space-y-1">
            <div className="font-semibold text-emerald-300">
              🔒 Local Summary (Stays in Lane L forever)
            </div>
            <p className="text-slate-300">
              {data.summaryLocal || "No local rolling summary generated yet."}
            </p>
          </div>

          <div className="space-y-1.5">
            <div className="text-xs font-semibold text-slate-200">
              Remembered Facts ({data.facts.length})
            </div>
            {data.facts.map((f) => (
              <div
                key={f.id}
                className="flex items-center justify-between gap-2 rounded border border-slate-800 bg-slate-950/60 p-2 text-xs"
              >
                <div>
                  <span className="mr-1.5 rounded bg-slate-800 px-1.5 py-0.5 text-[10px] uppercase text-emerald-300">
                    {f.origin}
                  </span>
                  <span className="text-slate-200">{f.fact}</span>
                </div>
                <button
                  type="button"
                  onClick={async () => {
                    await deleteChatMemory(f.id);
                    await reloadMemories();
                  }}
                  aria-label="Delete memory fact"
                  className="rounded p-1 text-slate-400 hover:bg-rose-950 hover:text-rose-300"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
            {data.facts.length === 0 && (
              <p className="text-xs text-slate-500">
                Say &ldquo;Remember that I prefer concise summaries&rdquo; in chat to save facts scoped to this chat.
              </p>
            )}
          </div>
        </>
      )}
    </section>
  );
}
