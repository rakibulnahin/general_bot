// ============================================================================
// FILE SUMMARY: Comprehensive Settings Panel (`SettingsModal.tsx`) managing:
//   - Watched device folders + live indexing progress + pause/resume/reindex
//   - Web search provider & OS Keychain keys (Brave / SearxNG / Tavily / Gemini)
//   - Web-lane Summarizer (`Local` vs. `Gemini (Web-lane only)` + terms notice)
//   - Web-lane MCP Servers (with explicit `stdio` Trust acknowledgement)
//   - Accessibility Solid Window Chrome, Autostart on Login, Encrypted Backup,
//     and Delete All Data (§8.2, §8.3, §9.4).
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `activeDrawer === "settings"`.
//   - Calls: manageWatchedFolders, getIndexStats, setIndexingPaused,
//     setWebProvider, setWebSummarizer, manageMcpServers, setSolidWindowChrome,
//     exportEncryptedBackup, deleteAllAppData, pickDirectoryDialog in tauriClient.ts.
// ============================================================================

import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import { FolderPlus, Pause, Play, RefreshCw, Trash2, X } from "lucide-react";
import { useEffect, useState } from "react";
import {
  deleteAllAppData,
  exportEncryptedBackup,
  getIndexStats,
  manageMcpServers,
  manageWatchedFolders,
  pickDirectoryDialog,
  setIndexingPaused,
  setSolidWindowChrome,
  setWebProvider,
  setWebSummarizer,
} from "../../shared/lib/tauriClient";
import type {
  IndexProgressSnapshot,
  McpServerRow,
  WatchedFolderStatus,
  WebSummarizerMode,
} from "../../shared/types/ipc";
import { useAppStore } from "../window-shell/useAppStore";

export function SettingsModal() {
  // SettingsModal() provides unified controls for watched folders, Web providers, MCP, autostart, and backups
  // Called from: frontend/src/app/App.tsx
  // Connects to: backend/src-tauri/src/commands/{indexer,settings,window,backup}.rs
  const { setDrawer, webSummarizer, setWebSummarizerLocalState } = useAppStore();

  const [folders, setFolders] = useState<WatchedFolderStatus[]>([]);
  const [idxStats, setIdxStats] = useState<IndexProgressSnapshot | null>(null);
  const [provider, setProvider] = useState("auto");
  const [providerKeyOrUrl, setProviderKeyOrUrl] = useState("");
  const [geminiKey, setGeminiKey] = useState("");
  const [mcpList, setMcpList] = useState<McpServerRow[]>([]);
  const [mcpName, setMcpName] = useState("");
  const [mcpTransport, setMcpTransport] = useState<"http" | "stdio">("http");
  const [mcpTarget, setMcpTarget] = useState("");
  const [mcpTrustAck, setMcpTrustAck] = useState(false);
  const [autostartOn, setAutostartOn] = useState(false);
  const [solidWindow, setSolidWindow] = useState(false);
  const [statusNote, setStatusNote] = useState<string | null>(null);

  async function refreshSettings(): Promise<void> {
    // refreshSettings() loads watched folders, index stats, Web-lane MCP servers, and OS autostart state
    // Called from: useEffect and folder/MCP mutation handlers in SettingsModal
    // Connects to: manageWatchedFolders, getIndexStats, manageMcpServers, and plugin-autostart
    const [wf, st, mcps] = await Promise.all([
      manageWatchedFolders("list"),
      getIndexStats(),
      manageMcpServers("list"),
    ]);
    setFolders(wf);
    setIdxStats(st);
    setMcpList(mcps);
    try {
      setAutostartOn(await isEnabled());
    } catch {
      setAutostartOn(false);
    }
  }

  useEffect(() => {
    void refreshSettings();
  }, []);

  async function handleAddWatchedFolder(): Promise<void> {
    // handleAddWatchedFolder() opens native folder picker and starts background hybrid indexing
    // Called from: [Add Folder] button in SettingsModal
    // Connects to: pickDirectoryDialog() and manageWatchedFolders("add")
    const dir = await pickDirectoryDialog();
    if (dir) {
      setFolders(await manageWatchedFolders("add", dir));
      setIdxStats(await getIndexStats());
    }
  }

  async function handleSaveWebConfig(): Promise<void> {
    // handleSaveWebConfig() stores Web provider credentials in OS Keychain without exposing raw keys
    // Called from: [Save Web Provider] button in SettingsModal
    // Connects to: setWebProvider() -> backend/src-tauri/src/commands/settings.rs
    await setWebProvider(provider, providerKeyOrUrl.trim() || undefined);
    setProviderKeyOrUrl("");
    setStatusNote("Saved Web search provider configuration to OS Keychain.");
  }

  async function handleSummarizerSwitch(mode: WebSummarizerMode): Promise<void> {
    // handleSummarizerSwitch() switches Web-lane summarization between Local LLM and Web-only Gemini
    // Called from: Local / Gemini buttons in SettingsModal
    // Connects to: setWebSummarizer() -> backend/src-tauri/src/commands/settings.rs
    await setWebSummarizer(mode, geminiKey.trim() || undefined);
    setGeminiKey("");
    setWebSummarizerLocalState(mode);
    setStatusNote(
      mode === "gemini"
        ? "Gemini enabled for Web lane ONLY (local files & chat history never sent)."
        : "Switched Web summarizer to 100% Local model."
    );
  }

  async function handleAddMcp(): Promise<void> {
    // handleAddMcp() registers a Web-lane-only MCP server after requiring explicit trust ack on stdio
    // Called from: [Add MCP] button in SettingsModal
    // Connects to: manageMcpServers("upsert") -> backend/src-tauri/src/commands/settings.rs
    if (!mcpName.trim() || !mcpTarget.trim()) {
      return;
    }
    const next = await manageMcpServers("upsert", {
      name: mcpName.trim(),
      transport: mcpTransport,
      commandOrUrl: mcpTarget.trim(),
      args: [],
      trustAcknowledged: mcpTransport === "http" ? true : mcpTrustAck,
      enabled: true,
    });
    setMcpList(next);
    setMcpName("");
    setMcpTarget("");
    setMcpTrustAck(false);
  }

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto space-y-3"
      aria-label="Application Settings"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <h2 className="text-sm font-semibold text-slate-100">Settings</h2>
        <button
          type="button"
          onClick={() => setDrawer("none")}
          aria-label="Close Settings"
          className="rounded p-1 text-slate-400 hover:bg-slate-800"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      {/* 1. Watched Folders & Indexer */}
      <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-2">
        <div className="flex items-center justify-between">
          <span className="font-semibold text-slate-200">
            Watched Device Folders ({idxStats?.totalChunks ?? 0} chunks)
          </span>
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={async () => {
                if (idxStats) {
                  setIdxStats(await setIndexingPaused(!idxStats.paused));
                }
              }}
              className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[10px] text-slate-200"
            >
              {idxStats?.paused ? <Play className="h-3 w-3" /> : <Pause className="h-3 w-3" />}
              {idxStats?.paused ? "Resume" : "Pause"}
            </button>
            <button
              type="button"
              onClick={async () => {
                await manageWatchedFolders("reindex");
                setIdxStats(await getIndexStats());
              }}
              title="Reconcile & Re-index"
              className="rounded bg-slate-800 p-1 text-slate-200"
            >
              <RefreshCw className="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={() => void handleAddWatchedFolder()}
              className="inline-flex items-center gap-1 rounded bg-emerald-600 px-2 py-0.5 text-[10px] text-white"
            >
              <FolderPlus className="h-3 w-3" /> Add
            </button>
          </div>
        </div>

        <ul className="space-y-1">
          {folders.map((f) => (
            <li
              key={f.id}
              className="flex items-center justify-between gap-2 rounded bg-slate-900 px-2 py-1 text-[11px]"
            >
              <span className="truncate font-mono text-slate-300">
                {f.path} ({f.indexedFileCount} files • {f.availability})
              </span>
              <button
                type="button"
                onClick={async () => {
                  setFolders(await manageWatchedFolders("remove", f.path));
                }}
                aria-label="Remove watched folder"
                className="text-slate-400 hover:text-rose-300"
              >
                <Trash2 className="h-3 w-3" />
              </button>
            </li>
          ))}
        </ul>
      </div>

      {/* 2. Web Lane Search & Summarizer */}
      <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-2">
        <div className="font-semibold text-slate-200">Web Lane Search Provider</div>
        <div className="flex gap-1.5">
          <select
            value={provider}
            onChange={(e) => setProvider(e.target.value)}
            className="rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs text-slate-200"
          >
            <option value="auto">Auto (Keychain / Wikipedia)</option>
            <option value="brave">Brave Search API</option>
            <option value="searxng">Self-Hosted SearxNG URL</option>
            <option value="tavily">Tavily API</option>
            <option value="gemini_grounding">Gemini Google Grounding</option>
          </select>
          <input
            type="password"
            value={providerKeyOrUrl}
            onChange={(e) => setProviderKeyOrUrl(e.target.value)}
            placeholder={provider === "searxng" ? "https://searx.example" : "API key (Keychain)"}
            className="flex-1 rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs text-slate-100"
          />
          <button
            type="button"
            onClick={() => void handleSaveWebConfig()}
            className="rounded bg-sky-600 px-2.5 py-1 text-xs text-white"
          >
            Save
          </button>
        </div>

        <div className="pt-1 border-t border-slate-800 space-y-1.5">
          <div className="font-semibold text-slate-200">
            Web Lane Summarizer (Local Files Never Sent)
          </div>
          <input
            type="password"
            value={geminiKey}
            onChange={(e) => setGeminiKey(e.target.value)}
            placeholder="Optional GEMINI_KEY to save in OS Keychain (dev uses .env fallback)"
            className="w-full rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs text-slate-100"
          />
          <div className="flex gap-2">
            <button
              type="button"
              onClick={() => void handleSummarizerSwitch("local")}
              className={`rounded px-2.5 py-1 text-xs ${
                webSummarizer === "local"
                  ? "bg-emerald-600 text-white"
                  : "bg-slate-800 text-slate-300"
              }`}
            >
              🔒 Local Model (Default)
            </button>
            <button
              type="button"
              onClick={() => void handleSummarizerSwitch("gemini")}
              className={`rounded px-2.5 py-1 text-xs ${
                webSummarizer === "gemini"
                  ? "bg-sky-600 text-white"
                  : "bg-slate-800 text-slate-300"
              }`}
            >
              ☁️ Gemini (Web Lane Only)
            </button>
          </div>
          <p className="text-[10px] text-slate-400">
            Disclosure: When Gemini Web Summarizer is active, only your typed Web question and public web excerpts are sent to Google under your API key tier&apos;s terms—never your files, paths, or chat history.
          </p>
        </div>
      </div>

      {/* 3. Web-Lane MCP Servers */}
      <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-2">
        <div className="font-semibold text-slate-200">
          Web-Lane MCP Servers (Never Receive Local Files)
        </div>
        <div className="flex gap-1.5">
          <input
            type="text"
            value={mcpName}
            onChange={(e) => setMcpName(e.target.value)}
            placeholder="Name"
            className="w-20 rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs"
          />
          <select
            value={mcpTransport}
            onChange={(e) => setMcpTransport(e.target.value as "http" | "stdio")}
            className="rounded border border-slate-700 bg-slate-900 px-1.5 py-1 text-xs"
          >
            <option value="http">HTTP</option>
            <option value="stdio">stdio</option>
          </select>
          <input
            type="text"
            value={mcpTarget}
            onChange={(e) => setMcpTarget(e.target.value)}
            placeholder={mcpTransport === "http" ? "https://mcp..." : "npx server"}
            className="flex-1 rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs"
          />
          <button
            type="button"
            disabled={mcpTransport === "stdio" && !mcpTrustAck}
            onClick={() => void handleAddMcp()}
            className="rounded bg-slate-800 px-2.5 py-1 text-xs text-slate-100 hover:bg-slate-700 disabled:opacity-40"
          >
            Add
          </button>
        </div>
        {mcpTransport === "stdio" && (
          <label className="flex items-start gap-1.5 text-[10px] text-amber-300">
            <input
              type="checkbox"
              checked={mcpTrustAck}
              onChange={(e) => setMcpTrustAck(e.target.checked)}
            />
            <span>
              I trust this command: stdio processes run with my OS user account permissions (GeneralBot never sends local-lane data to it).
            </span>
          </label>
        )}
        {mcpList.map((m) => (
          <div key={m.id} className="flex items-center justify-between text-[11px] text-slate-300">
            <span>
              {m.name} ({m.transport}: {m.commandOrUrl})
            </span>
            <button
              type="button"
              onClick={async () => {
                setMcpList(await manageMcpServers("remove", undefined, m.id));
              }}
              className="text-slate-400 hover:text-rose-300"
            >
              <Trash2 className="h-3 w-3" />
            </button>
          </div>
        ))}
      </div>

      {/* 4. Window, Autostart & Data Ownership */}
      <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-2">
        <label className="flex items-center justify-between">
          <span className="text-slate-200">Launch automatically on computer login</span>
          <input
            type="checkbox"
            checked={autostartOn}
            onChange={async (e) => {
              const next = e.target.checked;
              setAutostartOn(next);
              if (next) {
                await enable();
              } else {
                await disable();
              }
            }}
          />
        </label>

        <label className="flex items-center justify-between">
          <span className="text-slate-200">Solid native window titlebar (Accessibility)</span>
          <input
            type="checkbox"
            checked={solidWindow}
            onChange={async (e) => {
              const next = e.target.checked;
              setSolidWindow(next);
              await setSolidWindowChrome(next);
            }}
          />
        </label>

        <div className="flex gap-2 pt-1">
          <button
            type="button"
            onClick={async () => {
              const p = await exportEncryptedBackup();
              setStatusNote(`Encrypted backup saved: ${p}`);
            }}
            className="flex-1 rounded bg-slate-800 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
          >
            Export Encrypted Backup
          </button>
          <button
            type="button"
            onClick={async () => {
              await deleteAllAppData();
              setStatusNote("All chats, memories, rules, and index data wiped.");
              await refreshSettings();
            }}
            className="rounded bg-rose-900/70 px-3 py-1.5 text-xs text-rose-100 hover:bg-rose-800"
          >
            Delete All Data
          </button>
        </div>
      </div>

      {statusNote && (
        <div className="rounded bg-emerald-950/70 p-2 text-[11px] text-emerald-200 break-all">
          {statusNote}
        </div>
      )}
    </section>
  );
}
