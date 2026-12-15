// ============================================================================
// FILE SUMMARY: Per-Chat Activity & Security Audit Timeline (`AuditLogDrawer.tsx`)
// displaying lane routing, tool invocations, scrub events, and guardrail verdicts.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `activeDrawer === "audit"`.
//   - Calls: getChatAuditLog() in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import { Activity, X } from "lucide-react";
import { useEffect, useState } from "react";
import { getChatAuditLog } from "../../shared/lib/tauriClient";
import type { AuditEvent } from "../../shared/types/ipc";
import { useChatStore } from "../chat/useChatStore";
import { useAppStore } from "../window-shell/useAppStore";

export function AuditLogDrawer() {
  // AuditLogDrawer() renders chronological tool, lane, and guardrail audit events for activeChatId
  // Called from: frontend/src/app/App.tsx
  // Connects to: getChatAuditLog() -> backend/src-tauri/src/commands/memory_audit.rs
  const setDrawer = useAppStore((s) => s.setDrawer);
  const activeChatId = useChatStore((s) => s.activeChatId);
  const [events, setEvents] = useState<AuditEvent[]>([]);

  useEffect(() => {
    if (activeChatId) {
      void getChatAuditLog(activeChatId).then(setEvents);
    }
  }, [activeChatId]);

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto space-y-2.5"
      aria-label="Per-Chat Activity Audit Log"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div className="flex items-center gap-1.5 text-slate-100">
          <Activity className="h-4 w-4 text-emerald-400" />
          <h2 className="text-sm font-semibold">Chat Activity & Audit Log</h2>
        </div>
        <button
          type="button"
          onClick={() => setDrawer("none")}
          aria-label="Close Audit Log"
          className="rounded p-1 text-slate-400 hover:bg-slate-800"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <ul className="space-y-1.5">
        {events.map((ev) => (
          <li
            key={ev.id}
            className="rounded border border-slate-800 bg-slate-950/60 p-2 text-[11px] space-y-0.5"
          >
            <div className="flex items-center justify-between text-slate-300">
              <span className="font-semibold text-emerald-300">
                [{ev.lane}] {ev.eventType}
              </span>
              <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px]">
                {ev.guardrailVerdict}
              </span>
            </div>
            <div className="text-slate-400">{ev.payloadSummary}</div>
            <div className="text-[10px] text-slate-500">Actor: {ev.actor}</div>
          </li>
        ))}
        {events.length === 0 && (
          <p className="text-center text-xs text-slate-500 py-4">
            No audit events recorded for this chat yet.
          </p>
        )}
      </ul>
    </section>
  );
}
