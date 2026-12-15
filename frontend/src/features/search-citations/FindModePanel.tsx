// ============================================================================
// FILE SUMMARY: Standalone No-LLM "Find Mode" Panel (§1.1 Job 1, §6.6) enabling
// instant hybrid keyword + semantic search across watched folders with zero AI
// runtime installed and zero network calls.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `activeDrawer === "find"`.
//   - Calls: searchFilesFindMode() in frontend/src/shared/lib/tauriClient.ts and
//     renders SourceCardList.tsx.
// ============================================================================

import { Search, X } from "lucide-react";
import { useState, type FormEvent } from "react";
import { searchFilesFindMode } from "../../shared/lib/tauriClient";
import type { SourceCard } from "../../shared/types/ipc";
import { useAppStore } from "../window-shell/useAppStore";
import { SourceCardList } from "./SourceCardList";

export function FindModePanel() {
  // FindModePanel() provides instant hybrid file & folder search without requiring an LLM
  // Called from: frontend/src/app/App.tsx
  // Connects to: searchFilesFindMode() -> backend/src-tauri/src/commands/indexer.rs
  const setDrawer = useAppStore((s) => s.setDrawer);
  const [query, setQuery] = useState("");
  const [extFilter, setExtFilter] = useState("");
  const [results, setResults] = useState<SourceCard[]>([]);
  const [searching, setSearching] = useState(false);

  async function handleFind(e: FormEvent): Promise<void> {
    // handleFind() queries index.db directly and populates SourceCard results
    // Called from: FindModePanel search form onSubmit
    // Connects to: searchFilesFindMode() in frontend/src/shared/lib/tauriClient.ts
    e.preventDefault();
    if (!query.trim()) {
      return;
    }
    setSearching(true);
    try {
      const hits = await searchFilesFindMode(
        query.trim(),
        undefined,
        extFilter.trim() || undefined
      );
      setResults(hits);
    } finally {
      setSearching(false);
    }
  }

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto"
      aria-label="Instant Local File Search"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div>
          <h2 className="text-sm font-semibold text-slate-100">
            Find on Device (No AI Required)
          </h2>
          <p className="text-[11px] text-slate-400">
            100% offline hybrid keyword + meaning search over your watched folders.
          </p>
        </div>
        <button
          type="button"
          onClick={() => setDrawer("none")}
          aria-label="Close Find Mode"
          className="rounded p-1 text-slate-400 hover:bg-slate-800"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <form onSubmit={(e) => void handleFind(e)} className="mt-2.5 flex gap-1.5">
        <input
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search filename, words, or concept..."
          className="flex-1 rounded border border-slate-700 bg-slate-950 px-2.5 py-1.5 text-xs text-slate-100 focus:border-emerald-500 focus:outline-none"
        />
        <input
          type="text"
          value={extFilter}
          onChange={(e) => setExtFilter(e.target.value)}
          placeholder="ext (pdf)"
          className="w-16 rounded border border-slate-700 bg-slate-950 px-2 py-1.5 text-xs text-slate-100 focus:border-emerald-500 focus:outline-none"
        />
        <button
          type="submit"
          disabled={searching}
          className="inline-flex items-center gap-1 rounded bg-emerald-600 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
        >
          <Search className="h-3.5 w-3.5" />
          Find
        </button>
      </form>

      <div className="mt-3 flex-1">
        {results.length > 0 ? (
          <SourceCardList sources={results} />
        ) : (
          <p className="mt-6 text-center text-xs text-slate-400">
            {searching
              ? "Searching local index..."
              : "Enter a query above to locate files, pages, and line numbers."}
          </p>
        )}
      </div>
    </section>
  );
}
