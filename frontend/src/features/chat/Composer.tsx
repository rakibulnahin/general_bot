// ============================================================================
// FILE SUMMARY: Frosted-glass Pill Chat Composer with interactive Scope
// selector (`✨ Auto | 🔒 My Files | 🌐 Web`), starter-prompt prefill sync,
// `Enter`-to-send (`Shift+Enter` newline), and active generation `Stop` button.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/window-shell/OrbCompanion.tsx.
//   - Reads: frontend/src/features/ollama-setup/useRuntimeStore.ts.
//   - Calls: useAppStore (`scope`, `setScope`, `setDrawer`, `composerPrefill`,
//     `setComposerPrefill`), useChatStore (`sendUserPrompt`), and
//     cancelActiveTurn() in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import { ArrowUp, Globe, HardDrive, Lock, Sparkles, Square } from "lucide-react";
import {
  useEffect,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
} from "react";
import { cancelActiveTurn } from "../../shared/lib/tauriClient";
import type { SearchScope } from "../../shared/types/ipc";
import { useRuntimeStore } from "../ollama-setup/useRuntimeStore";
import { useAppStore } from "../window-shell/useAppStore";
import { useChatStore } from "./useChatStore";

const SCOPE_OPTIONS: Array<{
  value: SearchScope;
  label: string;
  hint: string;
}> = [
  { value: "auto", label: "Auto", hint: "Smart Two-Lane" },
  { value: "device", label: "My Files", hint: "100% On-Device" },
  { value: "web", label: "Web", hint: "No Local Data" },
];

export function Composer() {
  // Composer() renders the frosted pill scope selector and rounded message input bar at the bottom of the Orb Chat Box
  // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
  // Connects to: useChatStore.sendUserPrompt(), useAppStore.composerPrefill, and cancelActiveTurn()
  const [text, setText] = useState("");
  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const { scope, setScope, setDrawer, composerPrefill, setComposerPrefill } =
    useAppStore();
  const snapshot = useRuntimeStore((s) => s.snapshot);
  const { activeChatId, isStreaming, sendUserPrompt } = useChatStore();

  useEffect(() => {
    if (!composerPrefill) {
      return;
    }
    setText(composerPrefill);
    setComposerPrefill("");
    window.setTimeout(() => {
      const el = inputRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(el.value.length, el.value.length);
      }
    }, 30);
  }, [composerPrefill, setComposerPrefill]);

  async function handleSubmit(e?: FormEvent): Promise<void> {
    // handleSubmit() dispatches the user's message with the selected search scope
    // Called from: Composer form submit and Enter key handler
    // Connects to: useChatStore.sendUserPrompt()
    e?.preventDefault();
    const trimmed = text.trim();
    if (!trimmed || isStreaming) {
      return;
    }
    setText("");
    await sendUserPrompt(trimmed, scope);
  }

  function handleKeyDown(e: KeyboardEvent<HTMLTextAreaElement>): void {
    // handleKeyDown() sends on Enter while preserving Shift+Enter for multi-line prompts
    // Called from: Composer textarea onKeyDown
    // Connects to: handleSubmit() in Composer.tsx
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void handleSubmit();
    }
  }

  const activeScopeMeta =
    SCOPE_OPTIONS.find((o) => o.value === scope) ?? SCOPE_OPTIONS[0];

  return (
    <footer className="border-t border-indigo-300/10 bg-black/20 px-3 pt-2 pb-2.5">
      <div className="mb-2 flex items-center justify-between gap-2">
        <div
          role="group"
          aria-label="Search lane scope"
          className="inline-flex items-center gap-0.5 rounded-full border border-indigo-300/15 bg-slate-950/60 p-0.5"
        >
          {SCOPE_OPTIONS.map((opt) => {
            const active = scope === opt.value;
            return (
              <button
                key={opt.value}
                type="button"
                onClick={() => setScope(opt.value)}
                className={`flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-medium transition ${
                  active
                    ? "bg-indigo-500 text-white shadow-sm"
                    : "text-slate-300 hover:bg-indigo-500/15 hover:text-white"
                }`}
              >
                {opt.value === "auto" && <Sparkles className="h-3 w-3 text-amber-300" />}
                {opt.value === "device" && <HardDrive className="h-3 w-3 text-emerald-300" />}
                {opt.value === "web" && <Globe className="h-3 w-3 text-sky-300" />}
                <span>{opt.label}</span>
              </button>
            );
          })}
        </div>

        <span className="truncate text-[10px] font-medium text-indigo-200/65">
          {scope === "device" ? "🔒 " : scope === "web" ? "🌐 " : "✨ "}
          {activeScopeMeta.hint}
        </span>
      </div>

      {scope === "device" && snapshot && !snapshot.setupCompleted && (
        <button
          type="button"
          onClick={() => setDrawer("models")}
          className="mb-2 flex w-full items-center justify-between gap-2 rounded-xl border border-amber-400/35 bg-amber-950/65 px-3 py-1.5 text-left text-[11px] font-medium text-amber-200 transition hover:border-amber-300/60 hover:bg-amber-900/60"
        >
          <span className="inline-flex items-center gap-1.5 truncate">
            <Lock className="h-3 w-3 shrink-0 text-amber-300" />
            <span className="truncate">
              🔒 Complete 1-Click Ollama Setup to use My Files
            </span>
          </span>
          <span className="shrink-0 text-[10px] font-semibold text-amber-300 underline">
            Open Setup →
          </span>
        </button>
      )}

      <form
        onSubmit={(e) => void handleSubmit(e)}
        className="flex items-end gap-2 rounded-2xl border border-indigo-300/20 bg-slate-950/65 px-3 py-1.5 transition focus-within:border-indigo-400/70 focus-within:ring-2 focus-within:ring-indigo-500/20"
      >
        <textarea
          ref={inputRef}
          rows={1}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={handleKeyDown}
          placeholder={
            scope === "device"
              ? "Ask about your local files & folders..."
              : scope === "web"
              ? "Search the web privately..."
              : "Message GeneralBot or search files & web..."
          }
          aria-label="Chat message input"
          className="max-h-24 min-h-[26px] flex-1 resize-none bg-transparent py-1 text-xs leading-relaxed text-slate-100 placeholder-slate-400 focus:outline-none"
        />

        {isStreaming && activeChatId ? (
          <button
            type="button"
            onClick={() => void cancelActiveTurn(activeChatId)}
            aria-label="Stop active response"
            title="Stop generating"
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-rose-500 text-white shadow transition hover:bg-rose-400"
          >
            <Square className="h-3 w-3 fill-current" />
          </button>
        ) : (
          <button
            type="submit"
            disabled={!text.trim()}
            aria-label="Send message"
            title="Send (Enter)"
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-gradient-to-tr from-indigo-500 to-amber-400 text-slate-950 shadow transition hover:brightness-110 disabled:opacity-30 disabled:grayscale"
          >
            <ArrowUp className="h-3.5 w-3.5 stroke-[2.5]" />
          </button>
        )}
      </form>
    </footer>
  );
}
