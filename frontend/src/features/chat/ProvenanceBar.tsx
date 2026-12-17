// ============================================================================
// FILE SUMMARY: Compact Per-Answer Provenance Bar (`ProvenanceBar.tsx`) showing
// exact model attribution (`🔒 Local LLM`, `☁️ Cloud Provider + Keychain/.env`,
// or `⚡ Direct Search`), Web search provider + hit count / error chip, local
// device file count, and routing / fallback notes on every assistant turn.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/chat/MessageList.tsx for `msg.provenance`.
//   - Consumes: `ProvenanceDto` from frontend/src/shared/types/ipc.ts.
// ============================================================================

import type { ProvenanceDto } from "../../shared/types/ipc";

interface ProvenanceBarProps {
  provenance: ProvenanceDto | null;
}

function formatKeyOriginLabel(keySource: string | null): string | null {
  // formatKeyOriginLabel() renders a crystal-clear key provenance chip ('🔑 .env key' or '🔑 Keychain key')
  // Called from: ProvenanceBar() when answeredBy.kind === "cloud_model"
  // Connects to: AnsweredByDto.keySource in frontend/src/shared/types/ipc.ts
  if (!keySource) {
    return null;
  }
  if (keySource === "dev_env" || keySource === ".env") {
    return "🔑 .env key";
  }
  if (keySource === "keychain") {
    return "🔑 Keychain key";
  }
  return `🔑 ${keySource}`;
}

export function ProvenanceBar({ provenance }: ProvenanceBarProps) {
  // ProvenanceBar() renders model, web-search, local-file, and routing provenance chips for an assistant message
  // Called from: frontend/src/features/chat/MessageList.tsx
  // Connects to: StoredMessage.provenance (ProvenanceDto)
  if (!provenance) {
    return null;
  }

  const { answeredBy, web, deviceFiles, routing, notes } = provenance;
  const keyBadge = formatKeyOriginLabel(answeredBy.keySource);

  return (
    <div
      className="mt-2 space-y-1 border-t border-indigo-300/10 pt-2"
      aria-label="Answer provenance"
    >
      <div className="flex flex-wrap items-center gap-1.5 text-[10px]">
        {/* 1. Model Badge */}
        {answeredBy.kind === "local_model" && (
          <span className="inline-flex items-center gap-1 rounded-full border border-emerald-600/50 bg-emerald-950/60 px-2 py-0.5 font-medium text-emerald-200">
            🔒 Local LLM · {answeredBy.model || answeredBy.name}
          </span>
        )}

        {answeredBy.kind === "cloud_model" && (
          <>
            <span className="inline-flex items-center gap-1 rounded-full border border-sky-500/50 bg-sky-950/60 px-2 py-0.5 font-medium text-sky-200">
              ☁️ {answeredBy.name} · {answeredBy.model}
            </span>
            {keyBadge && (
              <span className="inline-flex items-center rounded-full border border-indigo-500/40 bg-indigo-950/60 px-1.5 py-0.5 text-indigo-200">
                {keyBadge}
              </span>
            )}
          </>
        )}

        {answeredBy.kind === "none" && (
          <span className="inline-flex items-center gap-1 rounded-full border border-slate-700 bg-slate-900/80 px-2 py-0.5 font-medium text-slate-300">
            ⚡ Direct Search (No LLM)
          </span>
        )}

        {/* 2. Web Search Badge */}
        {web && !web.error && (
          <span className="inline-flex items-center gap-1 rounded-full border border-sky-700/50 bg-sky-950/45 px-2 py-0.5 text-sky-200">
            🌐 {web.provider} · {web.hits} {web.hits === 1 ? "hit" : "hits"}
          </span>
        )}

        {web && web.error && (
          <span
            className="inline-flex max-w-full items-center gap-1 rounded-full border border-amber-500/50 bg-amber-950/60 px-2 py-0.5 text-amber-200"
            title={web.error}
          >
            <span className="truncate">
              🌐 {web.provider} · {web.hits} hits · ⚠ {web.error}
            </span>
          </span>
        )}

        {/* 3. Device Files Badge */}
        {deviceFiles > 0 && (
          <span className="inline-flex items-center gap-1 rounded-full border border-emerald-700/50 bg-emerald-950/45 px-2 py-0.5 text-emerald-200">
            🗂 {deviceFiles} local {deviceFiles === 1 ? "file" : "files"}
          </span>
        )}
      </div>

      {/* 4. Routing & Fallback Notes */}
      {(routing || notes.length > 0) && (
        <div className="text-[10px] leading-snug text-slate-400">
          {routing}
          {notes.length > 0 && (
            <span className="text-indigo-200/75">
              {routing ? " · " : ""}
              {notes.join(" · ")}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
