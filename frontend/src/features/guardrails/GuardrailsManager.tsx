// ============================================================================
// FILE SUMMARY: Dedicated Guardrails Manager Panel allowing users to inspect,
// add (via file/folder picker or path input), toggle (`Deny` <-> `Ask`), promote
// (`Chat` -> `Global`), and remove persisted Global & Per-Chat path rules.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `activeDrawer === "guardrails"`.
//   - Calls: listPathRules, upsertPathRule, promotePathRule, removePathRule,
//     pickDirectoryDialog, and pickFileDialog in tauriClient.ts.
// ============================================================================

import { FolderPlus, FilePlus, Globe, Trash2, X } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import {
  listPathRules,
  pickDirectoryDialog,
  pickFileDialog,
  promotePathRule,
  removePathRule,
  upsertPathRule,
} from "../../shared/lib/tauriClient";
import type { PathRule } from "../../shared/types/ipc";
import { useChatStore } from "../chat/useChatStore";
import { useAppStore } from "../window-shell/useAppStore";

export function GuardrailsManager() {
  // GuardrailsManager() renders persistent Global and Per-Chat path rules with add/edit/remove controls
  // Called from: frontend/src/app/App.tsx
  // Connects to: backend/src-tauri/src/commands/permissions.rs
  const setDrawer = useAppStore((s) => s.setDrawer);
  const activeChatId = useChatStore((s) => s.activeChatId);
  const [rules, setRules] = useState<PathRule[]>([]);
  const [pathInput, setPathInput] = useState("");
  const [scope, setScope] = useState<"global" | "chat">("global");
  const [policy, setPolicy] = useState<"deny" | "ask">("deny");

  async function reloadRules(): Promise<void> {
    // reloadRules() refreshes the Global and active-chat path rules list from app.db
    // Called from: useEffect and mutation handlers in GuardrailsManager
    // Connects to: listPathRules() in frontend/src/shared/lib/tauriClient.ts
    const list = await listPathRules(activeChatId ?? undefined);
    setRules(list);
  }

  useEffect(() => {
    void reloadRules();
  }, [activeChatId]);

  async function handleAddRule(e: FormEvent): Promise<void> {
    // handleAddRule() saves a new Global or Per-Chat rule (triggering retroactive scrub on global deny)
    // Called from: GuardrailsManager form onSubmit
    // Connects to: upsertPathRule() in frontend/src/shared/lib/tauriClient.ts
    e.preventDefault();
    if (!pathInput.trim()) {
      return;
    }
    await upsertPathRule(
      pathInput.trim(),
      scope,
      policy,
      scope === "chat" ? activeChatId ?? undefined : undefined
    );
    setPathInput("");
    await reloadRules();
  }

  async function handlePickFolder(): Promise<void> {
    // handlePickFolder() opens native folder picker to populate pathInput cleanly
    // Called from: [Folder] button in GuardrailsManager
    // Connects to: pickDirectoryDialog() in frontend/src/shared/lib/tauriClient.ts
    const picked = await pickDirectoryDialog();
    if (picked) {
      setPathInput(picked);
    }
  }

  async function handlePickFile(): Promise<void> {
    // handlePickFile() opens native file picker to populate pathInput cleanly
    // Called from: [File] button in GuardrailsManager
    // Connects to: pickFileDialog() in frontend/src/shared/lib/tauriClient.ts
    const picked = await pickFileDialog();
    if (picked) {
      setPathInput(picked);
    }
  }

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto"
      aria-label="Path Guardrails Manager"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div>
          <h2 className="text-sm font-semibold text-slate-100">
            Path Guardrails (Global & Per-Chat)
          </h2>
          <p className="text-[11px] text-slate-400">
            Global Deny rules immediately purge the index and scrub derived memories.
          </p>
        </div>
        <button
          type="button"
          onClick={() => setDrawer("none")}
          aria-label="Close Guardrails Manager"
          className="rounded p-1 text-slate-400 hover:bg-slate-800"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <form onSubmit={(e) => void handleAddRule(e)} className="mt-2.5 space-y-2 rounded-lg border border-slate-800 bg-slate-950/60 p-2.5">
        <div className="flex gap-1.5">
          <input
            type="text"
            value={pathInput}
            onChange={(e) => setPathInput(e.target.value)}
            placeholder="~/private_documents or file path..."
            className="flex-1 rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs text-slate-100 focus:border-amber-500 focus:outline-none"
          />
          <button
            type="button"
            onClick={() => void handlePickFolder()}
            title="Pick Folder"
            className="rounded bg-slate-800 p-1.5 text-slate-200 hover:bg-slate-700"
          >
            <FolderPlus className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => void handlePickFile()}
            title="Pick File"
            className="rounded bg-slate-800 p-1.5 text-slate-200 hover:bg-slate-700"
          >
            <FilePlus className="h-3.5 w-3.5" />
          </button>
        </div>

        <div className="flex items-center justify-between gap-2 text-xs">
          <select
            value={scope}
            onChange={(e) => setScope(e.target.value as "global" | "chat")}
            className="rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs text-slate-200"
          >
            <option value="global">Global (All Chats & Reboots)</option>
            <option value="chat">This Chat Only</option>
          </select>

          <select
            value={policy}
            onChange={(e) => setPolicy(e.target.value as "deny" | "ask")}
            className="rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs text-slate-200"
          >
            <option value="deny">Hard Deny (+ Scrub)</option>
            <option value="ask">Ask Permission First</option>
          </select>

          <button
            type="submit"
            className="rounded bg-amber-600 px-3 py-1 text-xs font-medium text-white hover:bg-amber-500"
          >
            Add Rule
          </button>
        </div>
      </form>

      <ul className="mt-3 space-y-2">
        {rules.map((r) => (
          <li
            key={r.id}
            className="rounded border border-slate-800 bg-slate-950/60 p-2 text-xs space-y-1"
          >
            <div className="flex items-center justify-between gap-2">
              <span
                className={`rounded px-1.5 py-0.5 text-[10px] font-semibold uppercase ${
                  r.scope === "global"
                    ? "bg-amber-900/60 text-amber-200"
                    : "bg-sky-900/60 text-sky-200"
                }`}
              >
                {r.scope} • {r.policy} ({r.targetKind})
              </span>

              <div className="flex items-center gap-1">
                {r.scope === "chat" && (
                  <button
                    type="button"
                    onClick={async () => {
                      await promotePathRule(r.id);
                      await reloadRules();
                    }}
                    title="Promote to Global"
                    className="inline-flex items-center gap-1 rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-slate-200 hover:bg-slate-700"
                  >
                    <Globe className="h-3 w-3" /> Make Global
                  </button>
                )}
                <button
                  type="button"
                  onClick={async () => {
                    await removePathRule(r.id, true);
                    await reloadRules();
                  }}
                  aria-label="Remove guardrail rule"
                  className="rounded p-1 text-slate-400 hover:bg-rose-950 hover:text-rose-300"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
            <div className="font-mono text-[11px] text-slate-300 break-all">
              {r.targetPath}
            </div>
          </li>
        ))}
        {rules.length === 0 && (
          <p className="mt-4 text-center text-xs text-slate-400">
            No path guardrails configured yet.
          </p>
        )}
      </ul>
    </section>
  );
}
