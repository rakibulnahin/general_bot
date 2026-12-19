// ============================================================================
// FILE SUMMARY: Local Device "Find Mode" Panel (`FindModePanel.tsx`, the `Files`
// tab) gating local filesystem search behind `OllamaSetupGate` until the user
// connects or installs Ollama, then providing instant hybrid keyword + semantic
// search across watched folders with zero network egress.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/window-shell/OrbCompanion.tsx when `activeDrawer === "find"`.
//   - Renders: OllamaSetupGate.tsx (when `!snapshot.setupCompleted`) and SourceCardList.tsx.
//   - Reads: frontend/src/features/ollama-setup/useRuntimeStore.ts.
//   - Calls: searchFilesFindMode() in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import { Search, X } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { searchFilesFindMode } from "../../shared/lib/tauriClient";
import type { SourceCard } from "../../shared/types/ipc";
import { OllamaSetupGate } from "../ollama-setup/OllamaSetupGate";
import { useRuntimeStore } from "../ollama-setup/useRuntimeStore";
import { useAppStore } from "../window-shell/useAppStore";
import { SourceCardList } from "./SourceCardList";

export function FindModePanel() {
  // FindModePanel() gates local file search on Ollama setup completion and queries index.db for watched files
  // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
  // Connects to: OllamaSetupGate, useRuntimeStore, and searchFilesFindMode()
  const setDrawer = useAppStore((s) => s.setDrawer);
  const { snapshot, refreshSnapshot } = useRuntimeStore();
  const [query, setQuery] = useState("");
  const [extFilter, setExtFilter] = useState("");
  const [results, setResults] = useState<SourceCard[]>([]);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);

  useEffect(() => {
    if (!snapshot) {
      void refreshSnapshot();
    }
  }, [snapshot, refreshSnapshot]);

  async function handleFind(e: FormEvent): Promise<void> {
    // handleFind() queries index.db directly and populates SourceCard results
    // Called from: FindModePanel search form onSubmit
    // Connects to: searchFilesFindMode() in frontend/src/shared/lib/tauriClient.ts
    e.preventDefault();
    if (!query.trim()) {
      return;
    }
    setSearching(true);
    setSearchError(null);
    try {
      const hits = await searchFilesFindMode(
        query.trim(),
        undefined,
        extFilter.trim() || undefined
      );
      setResults(hits);
    } catch (err) {
      setSearchError(String(err));
    } finally {
      setSearching(false);
    }
  }

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto"
      aria-label="Local File Search"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div>
          <h2 className="text-sm font-semibold text-slate-100">
            Find on Device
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

      {snapshot && !snapshot.setupCompleted ? (
        <div className="mt-3">
          <OllamaSetupGate title="Connect Local AI to Unlock File Search" />
        </div>
      ) : (
        <>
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

          {searchError && (
            <div className="mt-2 rounded bg-rose-950/80 p-2 text-[11px] text-rose-200">
              {searchError}
            </div>
          )}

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
        </>
      )}
    </section>
  );
}
