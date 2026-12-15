// ============================================================================
// FILE SUMMARY: Focus-trapped Outbound Web `QueryPreviewModal` (§6.2.4, §8.3,
// v2.1 Refinement #1) letting the user inspect, edit, or cancel the exact
// <=400-char query string before it leaves the device (used in Strict Mode,
// rewritten queries, advisory PII warnings, and local-tainted pronoun drafts).
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `pendingQueryPreview` exists.
//   - Calls: resolvePermissionPrompt() in tauriClient.ts and useFocusTrap().
// ============================================================================

import { AlertTriangle, Globe } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useFocusTrap } from "../../shared/hooks/useFocusTrap";
import { resolvePermissionPrompt } from "../../shared/lib/tauriClient";
import { useChatStore } from "../chat/useChatStore";

export function QueryPreviewModal() {
  // QueryPreviewModal() lets the user inspect, edit, and explicitly approve/cancel an outgoing Web search query
  // Called from: frontend/src/app/App.tsx
  // Connects to: resolvePermissionPrompt() -> backend/src-tauri/src/commands/permissions.rs
  const { pendingQueryPreview, clearQueryPreviewModal } = useChatStore();
  const [editedText, setEditedText] = useState("");
  const modalRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (pendingQueryPreview) {
      setEditedText(pendingQueryPreview.queryText);
    }
  }, [pendingQueryPreview]);

  async function handleAction(decision: "approve" | "deny"): Promise<void> {
    // handleAction() submits the user-edited query (minting ApprovedPreviewToken in Rust) or cancels Web search
    // Called from: [Send] / [Cancel] buttons in QueryPreviewModal
    // Connects to: resolvePermissionPrompt() in frontend/src/shared/lib/tauriClient.ts
    if (!pendingQueryPreview) {
      return;
    }
    const reqId = pendingQueryPreview.requestId;
    clearQueryPreviewModal();
    await resolvePermissionPrompt(
      reqId,
      decision,
      decision === "approve" ? editedText.trim() : undefined
    );
  }

  useFocusTrap(modalRef, Boolean(pendingQueryPreview), () => {
    void handleAction("deny");
  });

  if (!pendingQueryPreview) {
    return null;
  }

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="query-preview-title"
    >
      <div
        ref={modalRef}
        className="w-full max-w-sm rounded-xl border border-sky-600/60 bg-slate-900 p-3.5 shadow-2xl space-y-2.5"
      >
        <div className="flex items-center gap-2 text-sky-300">
          <Globe className="h-4 w-4 shrink-0" />
          <h3 id="query-preview-title" className="text-xs font-semibold">
            Confirm Outgoing Web Query
          </h3>
        </div>

        <p className="text-[11px] text-slate-300">
          Only the exact words below (max 400 chars) will be sent to{" "}
          <strong className="text-sky-200">{pendingQueryPreview.destination}</strong>:
        </p>

        {pendingQueryPreview.piiWarnings.length > 0 && (
          <div className="flex items-center gap-1.5 rounded border border-amber-700/60 bg-amber-950/60 p-2 text-[11px] text-amber-200">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            <span>
              Heads-up: contains {pendingQueryPreview.piiWarnings.join(", ")}.
            </span>
          </div>
        )}

        <textarea
          rows={3}
          maxLength={400}
          value={editedText}
          onChange={(e) => setEditedText(e.target.value)}
          aria-label="Editable outgoing web search query"
          className="w-full rounded border border-slate-700 bg-slate-950 p-2 font-mono text-xs text-slate-100 focus:border-sky-500 focus:outline-none"
        />

        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={() => void handleAction("deny")}
            className="rounded bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={!editedText.trim()}
            onClick={() => void handleAction("approve")}
            className="rounded bg-sky-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-sky-500 disabled:opacity-40"
          >
            Send Web Query
          </button>
        </div>
      </div>
    </div>
  );
}
