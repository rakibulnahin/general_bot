// ============================================================================
// FILE SUMMARY: Privacy Dashboard & Egress Log Inspector (§8.3) surfacing
// Guarantees G1–G4, OS Disk Encryption status (FileVault/BitLocker), Standard vs.
// Strict mode toggle, registered Tool Manifest capabilities, live Egress Log
// export/clear, and user-initiated redacted diagnostic bundle export.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `activeDrawer === "privacy"`.
//   - Calls: getPrivacyStatus, setPrivacyMode, getEgressLog, clearEgressLog,
//     exportEgressLog, and generateDiagnosticsBundle in tauriClient.ts.
// ============================================================================

import { Download, Lock, Shield, Trash2, X } from "lucide-react";
import { useEffect, useState } from "react";
import {
  clearEgressLog,
  exportEgressLog,
  generateDiagnosticsBundle,
  getEgressLog,
  getPrivacyStatus,
  setPrivacyMode,
} from "../../shared/lib/tauriClient";
import type { EgressEntry, PrivacyMode, PrivacyStatusDto } from "../../shared/types/ipc";
import { useAppStore } from "../window-shell/useAppStore";

export function PrivacyDashboard() {
  // PrivacyDashboard() renders live Two-Lane privacy guarantees, tool capability manifests, and the Egress Log
  // Called from: frontend/src/app/App.tsx
  // Connects to: backend/src-tauri/src/commands/{privacy,backup}.rs
  const setDrawer = useAppStore((s) => s.setDrawer);
  const [status, setStatus] = useState<PrivacyStatusDto | null>(null);
  const [egress, setEgress] = useState<EgressEntry[]>([]);
  const [notice, setNotice] = useState<string | null>(null);

  async function refreshAll(): Promise<void> {
    // refreshAll() fetches current PrivacyStatusDto and recent EgressEntry rows from app.db
    // Called from: useEffect and action handlers in PrivacyDashboard
    // Connects to: getPrivacyStatus() and getEgressLog() in tauriClient.ts
    const [st, eg] = await Promise.all([getPrivacyStatus(), getEgressLog()]);
    setStatus(st);
    setEgress(eg);
  }

  useEffect(() => {
    void refreshAll();
  }, []);

  async function handleModeChange(mode: PrivacyMode): Promise<void> {
    // handleModeChange() switches between Standard and Strict (preview every web query)
    // Called from: Standard / Strict radio buttons in PrivacyDashboard
    // Connects to: setPrivacyMode() -> backend/src-tauri/src/commands/privacy.rs
    await setPrivacyMode(mode);
    await refreshAll();
  }

  return (
    <section
      className="flex h-full flex-col bg-slate-900/98 p-3 overflow-y-auto space-y-3"
      aria-label="Privacy Dashboard"
    >
      <div className="flex items-center justify-between border-b border-slate-800 pb-2">
        <div className="flex items-center gap-1.5 text-emerald-300">
          <Shield className="h-4 w-4" />
          <h2 className="text-sm font-semibold">Privacy & Egress Dashboard</h2>
        </div>
        <button
          type="button"
          onClick={() => setDrawer("none")}
          aria-label="Close Privacy Dashboard"
          className="rounded p-1 text-slate-400 hover:bg-slate-800"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      {status && (
        <div className="rounded-lg border border-emerald-800/60 bg-emerald-950/30 p-2.5 text-xs space-y-1.5">
          <div className="flex items-center gap-1.5 font-semibold text-emerald-300">
            <Lock className="h-3.5 w-3.5" />
            <span>Your files never leave this device (Two-Lane Airgap Active)</span>
          </div>
          <div className="text-[11px] text-slate-300">
            • Local Lane: <strong>{status.localModel}</strong> (127.0.0.1 only,{" "}
            {status.localLlmOnline ? "online" : "offline — Find Mode active"})
          </div>
          <div className="text-[11px] text-slate-300">
            • Web Lane: <strong>{status.webProvider}</strong> • Web Responder:{" "}
            <strong>{status.webSummarizerLabel}</strong> ({status.configuredCloudProviders} cloud{" "}
            {status.configuredCloudProviders === 1 ? "provider" : "providers"} configured)
          </div>
          {(status.braveKey.hasKey || status.tavilyKey.hasKey) && (
            <div className="text-[11px] text-slate-300">
              • Search API Keys:{" "}
              {status.braveKey.hasKey && (
                <span className="mr-2 font-mono text-[10.5px] text-sky-300">
                  Brave: {status.braveKey.masked ?? "configured"} ({status.braveKey.source})
                </span>
              )}
              {status.tavilyKey.hasKey && (
                <span className="font-mono text-[10.5px] text-sky-300">
                  Tavily: {status.tavilyKey.masked ?? "configured"} ({status.tavilyKey.source})
                </span>
              )}
            </div>
          )}
          <div className="text-[11px] text-slate-300">
            • Storage Protection: <strong>{status.osDiskEncryption}</strong>
          </div>
          <div className="text-[11px] text-slate-400">
            • Telemetry: <strong>None</strong> • Automatic crash upload: <strong>Never</strong>
          </div>

          <div className="pt-1 flex items-center gap-2">
            <span className="text-[11px] text-slate-300">Web Query Mode:</span>
            {(["standard", "strict"] as PrivacyMode[]).map((m) => (
              <button
                key={m}
                type="button"
                onClick={() => void handleModeChange(m)}
                className={`rounded px-2 py-0.5 text-[11px] capitalize ${
                  status.privacyMode === m
                    ? "bg-emerald-600 text-white"
                    : "bg-slate-800 text-slate-300"
                }`}
              >
                {m === "strict" ? "Strict (Preview Every Query)" : "Standard"}
              </button>
            ))}
          </div>
        </div>
      )}

      {status && (
        <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-1.5">
          <div className="font-semibold text-slate-200">
            Tool Capability Manifests (reads_local XOR network)
          </div>
          <ul className="space-y-1 text-[11px]">
            {status.toolManifests.map((tm) => (
              <li key={tm.id} className="flex items-center justify-between text-slate-300">
                <span className="font-mono">{tm.id}</span>
                <span className="text-[10px] text-slate-400">
                  lane={tm.lane} | local={String(tm.reads_local)} | net={String(tm.network)}
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}

      <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-2">
        <div className="flex items-center justify-between">
          <span className="font-semibold text-slate-200">
            Outbound Network Egress Log ({egress.length})
          </span>
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={async () => {
                const path = await exportEgressLog();
                setNotice(`Exported egress log to ${path}`);
              }}
              className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[10px] text-slate-200 hover:bg-slate-700"
            >
              <Download className="h-3 w-3" /> Export
            </button>
            <button
              type="button"
              onClick={async () => {
                await clearEgressLog();
                await refreshAll();
              }}
              className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[10px] text-slate-300 hover:bg-rose-950 hover:text-rose-200"
            >
              <Trash2 className="h-3 w-3" /> Clear
            </button>
          </div>
        </div>

        <ul className="max-h-48 overflow-y-auto space-y-1.5">
          {egress.map((e) => (
            <li key={e.id} className="rounded border border-slate-800/90 bg-slate-900 p-1.5 text-[10px]">
              <div className="flex justify-between text-slate-300">
                <span className="font-semibold text-sky-300">{e.purpose}</span>
                <span>
                  {e.host} • {(e.bytesOut / 1024).toFixed(1)} KB out
                </span>
              </div>
              {e.queryText && (
                <div className="mt-0.5 font-mono text-slate-400 truncate">
                  &ldquo;{e.queryText}&rdquo;
                </div>
              )}
            </li>
          ))}
          {egress.length === 0 && (
            <li className="text-center text-[11px] text-slate-500 py-2">
              Zero outbound network requests recorded.
            </li>
          )}
        </ul>
      </div>

      <button
        type="button"
        onClick={async () => {
          const p = await generateDiagnosticsBundle();
          setNotice(`Saved path-redacted diagnostic bundle: ${p}`);
        }}
        className="rounded border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
      >
        Generate Redacted Support Diagnostic Bundle
      </button>

      {notice && (
        <div className="rounded bg-emerald-950/70 p-2 text-[11px] text-emerald-200 break-all">
          {notice}
        </div>
      )}
    </section>
  );
}
