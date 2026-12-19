// ============================================================================
// FILE SUMMARY: Root Desktop Application Component (`App.tsx`) verifying IPC
// `apiVersion`, routing between First-Run Onboarding and the always-on-top
// floating `OrbCompanion`, and mounting focus-trapped security modals
// (`PermissionModal` & `QueryPreviewModal`).
// CONNECTIONS:
//   - Mounted by: frontend/src/app/main.tsx.
//   - Hydrates: useRuntimeStore, useChatStore, and useAppStore on boot.
//   - Renders: OrbCompanion.tsx, OnboardingWizard.tsx, PermissionModal.tsx,
//     and QueryPreviewModal.tsx.
// ============================================================================

import { useEffect, useState } from "react";
import { useChatStore } from "../features/chat/useChatStore";
import { PermissionModal } from "../features/guardrails/PermissionModal";
import { useRuntimeStore } from "../features/ollama-setup/useRuntimeStore";
import { OnboardingWizard } from "../features/onboarding/OnboardingWizard";
import { QueryPreviewModal } from "../features/privacy/QueryPreviewModal";
import { OrbCompanion } from "../features/window-shell/OrbCompanion";
import { useAppStore } from "../features/window-shell/useAppStore";
import {
  EXPECTED_IPC_API_VERSION,
  fetchAppInfo,
  getOnboardingState,
} from "../shared/lib/tauriClient";

export function App() {
  // App() bootstraps IPC version checks, onboarding state, saved chats, and mounts the floating Orb UI
  // Called from: React root render in frontend/src/app/main.tsx
  // Connects to: OrbCompanion, OnboardingWizard, PermissionModal, and QueryPreviewModal
  const { refreshModelHealth, refreshSummarizerLabel, syncWindowMode } =
    useAppStore();
  const initializeChats = useChatStore((s) => s.initializeChats);

  const [bootError, setBootError] = useState<string | null>(null);
  const [recoveryNotice, setRecoveryNotice] = useState<string | null>(null);
  const [showOnboarding, setShowOnboarding] = useState(false);
  const [suggestedDenies, setSuggestedDenies] = useState<string[]>([]);

  useEffect(() => {
    async function bootstrapDesktop(): Promise<void> {
      // bootstrapDesktop() validates backend apiVersion and restores persisted chats/settings across reboots
      // Called from: App() initial mount useEffect
      // Connects to: fetchAppInfo(), getOnboardingState(), initializeChats(), and refreshModelHealth()
      try {
        const info = await fetchAppInfo();
        if (info.apiVersion !== EXPECTED_IPC_API_VERSION) {
          setBootError(
            `IPC version mismatch: UI expects v${EXPECTED_IPC_API_VERSION}, backend is v${info.apiVersion}.`
          );
          return;
        }
        if (info.recoveredFromBackup) {
          setRecoveryNotice(`Restored app.db from backup: ${info.recoveredFromBackup}`);
        } else if (info.indexWasRebuilt) {
          setRecoveryNotice("Rebuilt local search index cleanly after previous interruption.");
        }

        const onboarding = await getOnboardingState();
        if (!onboarding.completed) {
          setSuggestedDenies(onboarding.suggestedDenies);
          setShowOnboarding(true);
          await syncWindowMode("modal");
        }

        await Promise.all([
          initializeChats(),
          useRuntimeStore.getState().refreshSnapshot(),
          refreshModelHealth(),
          refreshSummarizerLabel(),
        ]);
      } catch (err) {
        setBootError(`Waiting for Tauri desktop backend: ${String(err)}`);
      }
    }

    void bootstrapDesktop();
  }, [initializeChats, refreshModelHealth, refreshSummarizerLabel, syncWindowMode]);

  if (bootError) {
    return (
      <div className="flex h-full items-center justify-center rounded-2xl border border-rose-700 bg-slate-950/95 p-4 text-xs text-rose-200">
        {bootError}
      </div>
    );
  }

  if (showOnboarding) {
    return (
      <div className="flex h-full w-full items-center justify-center p-3.5">
        <div className="orb-glass-chat is-open flex h-full max-h-[540px] w-full max-w-[460px] flex-col overflow-hidden">
          <OnboardingWizard
            suggestedDenies={suggestedDenies}
            onFinished={() => setShowOnboarding(false)}
          />
        </div>
      </div>
    );
  }

  return (
    <div className="relative h-full w-full bg-transparent">
      {recoveryNotice && (
        <div className="absolute left-3 top-3 z-50 flex items-center gap-2 rounded-full border border-amber-600/60 bg-amber-950/90 px-3 py-1 text-[10px] text-amber-200 shadow-lg">
          <span>{recoveryNotice}</span>
          <button
            type="button"
            onClick={() => setRecoveryNotice(null)}
            className="underline"
          >
            Dismiss
          </button>
        </div>
      )}

      <OrbCompanion />
      <PermissionModal />
      <QueryPreviewModal />
    </div>
  );
}
