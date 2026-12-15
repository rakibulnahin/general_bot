// ============================================================================
// FILE SUMMARY: Focus-trapped `PermissionModal` (§8.3) handling strictly local
// `protected_path` ("Let the local model read this protected file? Nothing leaves
// your device.") and `mcp_trust` prompts. Intentionally contains NO option to
// send local file data to any cloud model.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `pendingPermission` is present.
//   - Calls: resolvePermissionPrompt() in frontend/src/shared/lib/tauriClient.ts,
//     useFocusTrap() in frontend/src/shared/hooks/useFocusTrap.ts, and
//     useChatStore.clearPermissionModal().
// ============================================================================

import { Lock, ShieldAlert } from "lucide-react";
import { useRef } from "react";
import { useFocusTrap } from "../../shared/hooks/useFocusTrap";
import { resolvePermissionPrompt } from "../../shared/lib/tauriClient";
import { useChatStore } from "../chat/useChatStore";

export function PermissionModal() {
  // PermissionModal() renders a focus-trapped confirmation dialog for Ask-guarded local paths or MCP trust
  // Called from: frontend/src/app/App.tsx
  // Connects to: resolvePermissionPrompt() -> backend/src-tauri/src/commands/permissions.rs
  const { pendingPermission, clearPermissionModal } = useChatStore();
  const modalRef = useRef<HTMLDivElement | null>(null);

  async function handleRespond(decision: "approve" | "deny"): Promise<void> {
    // handleRespond() sends the user's approve/deny decision to Rust's oneshot ApprovalGate
    // Called from: Approve / Deny buttons and Escape handler in PermissionModal
    // Connects to: resolvePermissionPrompt() in frontend/src/shared/lib/tauriClient.ts
    if (!pendingPermission) {
      return;
    }
    const reqId = pendingPermission.requestId;
    clearPermissionModal();
    await resolvePermissionPrompt(reqId, decision);
  }

  useFocusTrap(modalRef, Boolean(pendingPermission), () => {
    void handleRespond("deny");
  });

  if (!pendingPermission) {
    return null;
  }

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="perm-modal-title"
    >
      <div
        ref={modalRef}
        className="w-full max-w-sm rounded-xl border border-amber-600/60 bg-slate-900 p-3.5 shadow-2xl space-y-2.5"
      >
        <div className="flex items-center gap-2 text-amber-300">
          <ShieldAlert className="h-4 w-4 shrink-0" />
          <h3 id="perm-modal-title" className="text-xs font-semibold">
            {pendingPermission.kind === "protected_path"
              ? "Protected Local Path (Stays on Device)"
              : "Untrusted External MCP Server"}
          </h3>
        </div>

        <p className="text-xs text-slate-300">{pendingPermission.reason}</p>

        <div className="rounded border border-slate-700 bg-slate-950 p-2 font-mono text-[11px] text-slate-200 break-all">
          {pendingPermission.preview}
        </div>

        <div className="flex items-center gap-1.5 text-[11px] text-emerald-300">
          <Lock className="h-3 w-3" />
          <span>Destination: {pendingPermission.destination}</span>
        </div>

        <div className="flex justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={() => void handleRespond("deny")}
            className="rounded bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
          >
            Deny
          </button>
          <button
            type="button"
            onClick={() => void handleRespond("approve")}
            className="rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
          >
            Approve
          </button>
        </div>
      </div>
    </div>
  );
}
