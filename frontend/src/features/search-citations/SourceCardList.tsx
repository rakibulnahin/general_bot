// ============================================================================
// FILE SUMMARY: Citation `SourceCardList` component (§8.3) rendering real Rust
// file paths/URLs, page/line locators, `✓ Supported` / `⚠ Weak support` badges,
// `⟳ File changed` stale warnings, `[Show quote]` span inspector, and safe
// `[Open]` / `[Reveal]` buttons (forcing Reveal-only on executables!).
// CONNECTIONS:
//   - Used by: frontend/src/features/chat/MessageList.tsx and
//     frontend/src/features/search-citations/FindModePanel.tsx.
//   - Calls: openOrRevealSource(sourceId, mode) in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import {
  AlertTriangle,
  CheckCircle2,
  ExternalLink,
  FileText,
  FolderOpen,
  Globe,
  Quote,
  RefreshCw,
} from "lucide-react";
import { useState } from "react";
import { openOrRevealSource } from "../../shared/lib/tauriClient";
import type { SourceCard } from "../../shared/types/ipc";

interface SourceCardListProps {
  sources: SourceCard[];
}

export function SourceCardList({ sources }: SourceCardListProps) {
  // SourceCardList() renders verified local and web citation cards with honest support badges
  // Called from: MessageList.tsx and FindModePanel.tsx
  // Connects to: openOrRevealSource(source.sourceId) -> backend/src-tauri/src/commands/window.rs
  const [openQuotes, setOpenQuotes] = useState<Record<string, boolean>>({});

  function toggleQuote(sourceId: string): void {
    // toggleQuote() expands or collapses the grounded evidence quoteSpan for a citation card
    // Called from: [Show quote] button inside SourceCardList
    // Connects to: local openQuotes component state
    setOpenQuotes((prev) => ({ ...prev, [sourceId]: !prev[sourceId] }));
  }

  if (sources.length === 0) {
    return null;
  }

  return (
    <div
      className="mt-2 select-text space-y-1.5 rounded-lg border border-slate-700/70 bg-slate-900/75 p-2"
      aria-label="Cited sources"
    >
      <div className="text-[11px] font-medium text-slate-400">
        Sources ({sources.length})
      </div>
      <ul className="space-y-2">
        {sources.map((src) => (
          <li
            key={src.sourceId}
            className="rounded border border-slate-800 bg-slate-950/60 p-2 text-xs"
          >
            <div className="flex items-start justify-between gap-2">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="shrink-0 rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[10px] text-emerald-300">
                  [{src.citationNum}]
                </span>
                {src.sourceType === "local_file" ? (
                  <FileText className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                ) : (
                  <Globe className="h-3.5 w-3.5 shrink-0 text-sky-400" />
                )}
                <span className="truncate font-medium text-slate-100">
                  {src.title}
                </span>
                {src.locatorDetail && (
                  <span className="shrink-0 text-[11px] text-slate-400">
                    • {src.locatorDetail}
                  </span>
                )}
              </div>

              {src.supportLevel === "supported" && (
                <span className="inline-flex shrink-0 items-center gap-1 rounded bg-emerald-950/80 px-1.5 py-0.5 text-[10px] text-emerald-300">
                  <CheckCircle2 className="h-3 w-3" /> Supported
                </span>
              )}
              {src.supportLevel === "weak" && (
                <span className="inline-flex shrink-0 items-center gap-1 rounded bg-amber-950/80 px-1.5 py-0.5 text-[10px] text-amber-300">
                  <AlertTriangle className="h-3 w-3" /> Weak support
                </span>
              )}
            </div>

            <div className="mt-1 truncate font-mono text-[10px] text-slate-400">
              {src.location}
            </div>

            {src.stale && (
              <div className="mt-1 inline-flex items-center gap-1 text-[10px] text-amber-300">
                <RefreshCw className="h-2.5 w-2.5" /> File changed since indexed — page/line may differ
              </div>
            )}
            {src.offline && (
              <div className="mt-1 text-[10px] text-rose-300">
                Drive currently offline
              </div>
            )}

            <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
              {src.openAllowed ? (
                <button
                  type="button"
                  onClick={() => void openOrRevealSource(src.sourceId, "open")}
                  className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[11px] text-slate-200 hover:bg-slate-700"
                >
                  <ExternalLink className="h-3 w-3" />
                  {src.sourceType === "web" ? "Open URL" : "Open File"}
                </button>
              ) : (
                <span className="text-[10px] text-amber-400">
                  Executable / script (Reveal only)
                </span>
              )}

              {src.sourceType === "local_file" && (
                <button
                  type="button"
                  onClick={() => void openOrRevealSource(src.sourceId, "reveal")}
                  className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[11px] text-slate-200 hover:bg-slate-700"
                >
                  <FolderOpen className="h-3 w-3" /> Reveal in Folder
                </button>
              )}

              {(src.quoteSpan || src.snippet) && (
                <button
                  type="button"
                  onClick={() => toggleQuote(src.sourceId)}
                  className="inline-flex items-center gap-1 rounded bg-slate-800/70 px-2 py-0.5 text-[11px] text-slate-300 hover:bg-slate-700"
                >
                  <Quote className="h-3 w-3" />
                  {openQuotes[src.sourceId] ? "Hide quote" : "Show quote"}
                </button>
              )}
            </div>

            {openQuotes[src.sourceId] && (
              <blockquote className="mt-1.5 border-l-2 border-emerald-500/60 pl-2 text-[11px] text-slate-300 italic">
                {src.quoteSpan ?? src.snippet}
              </blockquote>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
