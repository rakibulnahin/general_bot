// ============================================================================
// FILE SUMMARY: First-Run Onboarding Wizard (§8.3) presenting the Two-Lane
// Privacy Promise (G1–G4), opt-in watched folder selection, pre-filled sensitive
// default deny rules (`~/.ssh`, `~/.aws`, `~/.gnupg`), and optional Web search.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx when `onboardingCompleted === false`.
//   - Calls: pickDirectoryDialog, manageWatchedFolders, setWebProvider, and
//     completeOnboarding in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import { FolderPlus, Lock, ShieldCheck } from "lucide-react";
import { useState } from "react";
import {
  completeOnboarding,
  manageWatchedFolders,
  pickDirectoryDialog,
  setWebProvider,
} from "../../shared/lib/tauriClient";

interface OnboardingWizardProps {
  suggestedDenies: string[];
  onFinished: () => void;
}

export function OnboardingWizard({
  suggestedDenies,
  onFinished,
}: OnboardingWizardProps) {
  // OnboardingWizard() guides first-run setup of watched folders and default sensitive deny guardrails
  // Called from: frontend/src/app/App.tsx
  // Connects to: completeOnboarding() -> backend/src-tauri/src/commands/settings.rs
  const [selectedDenies, setSelectedDenies] = useState<string[]>(suggestedDenies);
  const [addedFolders, setAddedFolders] = useState<string[]>([]);
  const [braveKey, setBraveKey] = useState("");

  async function handleAddFolder(): Promise<void> {
    // handleAddFolder() picks an opt-in user folder and registers it for local hybrid indexing
    // Called from: [Add Watched Folder] button in OnboardingWizard
    // Connects to: pickDirectoryDialog() and manageWatchedFolders("add") in tauriClient.ts
    const dir = await pickDirectoryDialog();
    if (dir) {
      await manageWatchedFolders("add", dir);
      setAddedFolders((prev) => (prev.includes(dir) ? prev : [...prev, dir]));
    }
  }

  function toggleDeny(path: string): void {
    // toggleDeny() toggles a pre-filled sensitive credential folder in the default global deny list
    // Called from: sensitive deny checkboxes in OnboardingWizard
    // Connects to: selectedDenies state passed to completeOnboarding()
    setSelectedDenies((prev) =>
      prev.includes(path) ? prev.filter((p) => p !== path) : [...prev, path]
    );
  }

  async function handleFinish(): Promise<void> {
    // handleFinish() saves selected default global denies, optional Brave key, and opens the assistant
    // Called from: [Start Using GeneralBot] button in OnboardingWizard
    // Connects to: setWebProvider() and completeOnboarding() in tauriClient.ts
    if (braveKey.trim()) {
      await setWebProvider("brave", braveKey.trim());
    }
    await completeOnboarding(selectedDenies);
    onFinished();
  }

  return (
    <div className="flex h-full flex-col justify-between bg-slate-900 p-4 overflow-y-auto space-y-3">
      <div className="space-y-3">
        <div className="flex items-center gap-2 text-emerald-400">
          <ShieldCheck className="h-5 w-5" />
          <h1 className="text-sm font-bold text-slate-100">
            Welcome to GeneralBot (Two-Lane Private Desktop Assistant)
          </h1>
        </div>

        <div className="rounded-lg border border-emerald-800/60 bg-emerald-950/30 p-2.5 text-xs text-slate-200 space-y-1">
          <div className="flex items-center gap-1 font-semibold text-emerald-300">
            <Lock className="h-3.5 w-3.5" /> Our Structural Privacy Promise
          </div>
          <p className="text-[11px] text-slate-300">
            • Your local files, paths, and local memories stay 100% on this device and have no code path to network modules.
          </p>
          <p className="text-[11px] text-slate-300">
            • Instant local file search works offline even with zero AI models installed.
          </p>
        </div>

        <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-2">
          <div className="font-semibold text-slate-200">
            1. Choose Folders to Search (Opt-in Only)
          </div>
          <button
            type="button"
            onClick={() => void handleAddFolder()}
            className="inline-flex items-center gap-1.5 rounded bg-slate-800 px-2.5 py-1.5 text-xs text-slate-100 hover:bg-slate-700"
          >
            <FolderPlus className="h-3.5 w-3.5 text-emerald-400" /> Add Folder (Documents, Notes, Projects)
          </button>
          {addedFolders.map((f) => (
            <div key={f} className="font-mono text-[10px] text-emerald-300 truncate">
              ✓ {f}
            </div>
          ))}
        </div>

        <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-1.5">
          <div className="font-semibold text-slate-200">
            2. Protect Sensitive Credential Folders (Global Deny)
          </div>
          {suggestedDenies.map((p) => (
            <label key={p} className="flex items-center gap-2 text-[11px] text-slate-300">
              <input
                type="checkbox"
                checked={selectedDenies.includes(p)}
                onChange={() => toggleDeny(p)}
              />
              <code className="font-mono">{p}</code>
            </label>
          ))}
        </div>

        <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-2.5 text-xs space-y-1.5">
          <div className="font-semibold text-slate-200">
            3. Optional Brave Search API Key (Stored in OS Keychain)
          </div>
          <input
            type="password"
            value={braveKey}
            onChange={(e) => setBraveKey(e.target.value)}
            placeholder="Skip to use keyless Wikipedia fallback or configure later"
            className="w-full rounded border border-slate-700 bg-slate-900 px-2 py-1 text-xs text-slate-100"
          />
        </div>
      </div>

      <button
        type="button"
        onClick={() => void handleFinish()}
        className="w-full rounded-lg bg-emerald-600 py-2 text-xs font-semibold text-white hover:bg-emerald-500"
      >
        Start Using GeneralBot
      </button>
    </div>
  );
}
