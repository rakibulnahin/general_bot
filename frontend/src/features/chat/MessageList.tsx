// ============================================================================
// FILE SUMMARY: Accessible streaming `MessageList` (`aria-live="polite"`) with
// interactive empty-state starter cards, Orb-themed user/assistant bubbles,
// lane badges, guardrail confirmation banners, verified source cards, and
// thumbs up/down feedback bars.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/window-shell/OrbCompanion.tsx.
//   - Reads: frontend/src/features/chat/useChatStore.ts, useAppStore.ts, and
//     frontend/src/features/ollama-setup/useRuntimeStore.ts.
//   - Renders: OllamaSetupGate.tsx, LaneBadge.tsx, MarkdownMessage.tsx,
//     ProvenanceBar.tsx, SourceCardList.tsx, FeedbackBar.tsx, and GuardrailBanner.tsx.
// ============================================================================

import { FolderSearch, Globe, HardDrive, ShieldAlert, Sparkles } from "lucide-react";
import { useEffect, useRef } from "react";
import type { StoredMessage } from "../../shared/types/ipc";
import { GuardrailBanner } from "../guardrails/GuardrailBanner";
import { OllamaSetupGate } from "../ollama-setup/OllamaSetupGate";
import { useRuntimeStore } from "../ollama-setup/useRuntimeStore";
import { SourceCardList } from "../search-citations/SourceCardList";
import { useAppStore } from "../window-shell/useAppStore";
import { FeedbackBar } from "./FeedbackBar";
import { LaneBadge } from "./LaneBadge";
import { MarkdownMessage } from "./MarkdownMessage";
import { ProvenanceBar } from "./ProvenanceBar";
import { useChatStore } from "./useChatStore";

function findPrecedingUserPrompt(
  messages: StoredMessage[],
  assistantIndex: number
): string | null {
  // findPrecedingUserPrompt() locates the user prompt immediately preceding assistantIndex
  // Called from: MessageList() when rendering the interactive 'Search the web for this' button
  // Connects to: useChatStore.sendUserPrompt(prevUserPrompt, "web")
  for (let i = assistantIndex - 1; i >= 0; i -= 1) {
    if (messages[i].role === "user" && messages[i].content.trim()) {
      return messages[i].content;
    }
  }
  return null;
}

export function MessageList() {
  // MessageList() displays persisted turns, live streaming output, and interactive empty-state quick actions
  // Called from: frontend/src/features/window-shell/OrbCompanion.tsx
  // Connects to: useChatStore, useAppStore, and child citation/markdown/feedback components
  const {
    activeChatId,
    activeChatTaint,
    messages,
    isStreaming,
    streamingText,
    streamingPlan,
    streamingSources,
    activityLine,
    errorBanner,
    recentGuardrailNotice,
    sendUserPrompt,
  } = useChatStore();

  const { scope, setDrawer, setScope, setComposerPrefill, localRuntimeOnline } =
    useAppStore();
  const snapshot = useRuntimeStore((s) => s.snapshot);

  const bottomRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages.length, streamingText]);

  return (
    <main
      className="flex-1 select-text overflow-y-auto px-3.5 py-3 space-y-3"
      aria-live="polite"
      aria-label="Conversation messages"
    >
      {activeChatTaint === "local_touched" && (
        <div className="flex items-center gap-1.5 rounded-xl border border-emerald-500/30 bg-emerald-950/40 px-2.5 py-1.5 text-[10px] text-emerald-200">
          <span>🔒</span>
          <span>
            Local-touched chat: file contents stay on your device and never reach cloud APIs.
          </span>
        </div>
      )}

      {recentGuardrailNotice && <GuardrailBanner notice={recentGuardrailNotice} />}

      {scope === "device" && snapshot && !snapshot.setupCompleted && (
        <OllamaSetupGate
          compact
          title="🔒 Complete 1-Click Ollama Setup to use My Files"
        />
      )}

      {messages.length === 0 && !isStreaming && (
        <div className="py-3 space-y-3">
          <div className="text-center space-y-1 px-2">
            <div className="mx-auto mb-1.5 flex h-9 w-9 items-center justify-center rounded-full bg-amber-400/15 text-amber-300 ring-1 ring-amber-300/30">
              <Sparkles className="h-4 w-4" />
            </div>
            <h2 className="text-sm font-semibold text-slate-100">
              Hi! What would you like to find?
            </h2>
            <p className="text-[11px] leading-relaxed text-slate-400">
              Search local files &amp; web privately. Local file contents never leave your Mac.
            </p>
          </div>

          <div className="grid grid-cols-2 gap-2">
            <button
              type="button"
              onClick={() => setDrawer("find")}
              style={{ animationDelay: "40ms" }}
              className="orb-starter-card group flex flex-col items-start gap-1 rounded-2xl border border-indigo-300/15 bg-white/[0.04] p-2.5 text-left transition hover:-translate-y-0.5 hover:border-amber-300/50 hover:bg-amber-400/10"
            >
              <div className="flex items-center gap-1.5 text-xs font-semibold text-amber-300">
                <FolderSearch className="h-3.5 w-3.5" />
                <span>Instant File Find</span>
              </div>
              <span className="text-[10.5px] leading-snug text-slate-400 group-hover:text-slate-200">
                Search indexed folders offline — no AI needed
              </span>
            </button>

            <button
              type="button"
              onClick={() => {
                setScope("device");
                setComposerPrefill("Find files in my watched folders about ");
              }}
              style={{ animationDelay: "90ms" }}
              className="orb-starter-card group flex flex-col items-start gap-1 rounded-2xl border border-indigo-300/15 bg-white/[0.04] p-2.5 text-left transition hover:-translate-y-0.5 hover:border-emerald-400/50 hover:bg-emerald-500/10"
            >
              <div className="flex items-center gap-1.5 text-xs font-semibold text-emerald-300">
                <HardDrive className="h-3.5 w-3.5" />
                <span>Ask My Files</span>
              </div>
              <span className="text-[10.5px] leading-snug text-slate-400 group-hover:text-slate-200">
                100% local Q&amp;A with exact file &amp; line citations
              </span>
            </button>

            <button
              type="button"
              onClick={() => {
                setScope("web");
                setComposerPrefill("Search the web and summarize ");
              }}
              style={{ animationDelay: "140ms" }}
              className="orb-starter-card group flex flex-col items-start gap-1 rounded-2xl border border-indigo-300/15 bg-white/[0.04] p-2.5 text-left transition hover:-translate-y-0.5 hover:border-sky-400/50 hover:bg-sky-500/10"
            >
              <div className="flex items-center gap-1.5 text-xs font-semibold text-sky-300">
                <Globe className="h-3.5 w-3.5" />
                <span>Web Research</span>
              </div>
              <span className="text-[10.5px] leading-snug text-slate-400 group-hover:text-slate-200">
                Air-gapped web search &amp; grounded summaries
              </span>
            </button>

            <button
              type="button"
              onClick={() => {
                setScope("auto");
                setComposerPrefill("never enter ~/private_documents");
              }}
              style={{ animationDelay: "190ms" }}
              className="orb-starter-card group flex flex-col items-start gap-1 rounded-2xl border border-indigo-300/15 bg-white/[0.04] p-2.5 text-left transition hover:-translate-y-0.5 hover:border-indigo-400/50 hover:bg-indigo-500/10"
            >
              <div className="flex items-center gap-1.5 text-xs font-semibold text-indigo-300">
                <ShieldAlert className="h-3.5 w-3.5" />
                <span>Set a Guardrail</span>
              </div>
              <span className="text-[10.5px] leading-snug text-slate-400 group-hover:text-slate-200">
                Block sensitive paths globally or per chat
              </span>
            </button>
          </div>

          {snapshot && !snapshot.setupCompleted && scope !== "device" ? (
            <button
              type="button"
              onClick={() => setDrawer("models")}
              className="w-full rounded-xl border border-amber-400/25 bg-amber-500/10 px-3 py-2 text-left text-[10.5px] text-amber-200 transition hover:bg-amber-500/15"
            >
              🔒 <strong>Complete 1-Click Ollama Setup to use My Files</strong> — connect existing Ollama or install in 1 click →
            </button>
          ) : snapshot && !snapshot.globalLocalAiActive ? (
            <button
              type="button"
              onClick={() => setDrawer("models")}
              className="w-full rounded-xl border border-amber-400/25 bg-amber-500/10 px-3 py-2 text-left text-[10.5px] text-amber-200 transition hover:bg-amber-500/15"
            >
              ⏸ <strong>Local Model is Stopped</strong> — open the <strong>AI</strong> tab to Start Local AI anytime.
            </button>
          ) : !localRuntimeOnline ? (
            <button
              type="button"
              onClick={() => setDrawer("models")}
              className="w-full rounded-xl border border-amber-400/25 bg-amber-500/10 px-3 py-2 text-left text-[10.5px] text-amber-200 transition hover:bg-amber-500/15"
            >
              💡 <strong>Tip:</strong> Open the <strong>AI</strong> tab to inspect Local &amp; Cloud runtime controls, or add folders in <strong>Setup</strong>.
            </button>
          ) : null}
        </div>
      )}

      {messages.map((msg, idx) => {
        const prevUserPrompt =
          msg.role === "assistant" && msg.provenance?.offerWeb && !isStreaming
            ? findPrecedingUserPrompt(messages, idx)
            : null;

        return (
          <article
            key={msg.id}
            className={
              msg.role === "user"
                ? "orb-msg-enter ml-10 rounded-2xl rounded-br-md bg-indigo-500/90 px-3.5 py-2.5 text-white shadow-sm"
                : "orb-msg-enter mr-2 rounded-2xl rounded-bl-md border border-indigo-300/15 bg-white/[0.05] p-3 text-slate-100 shadow-sm"
            }
          >
            {msg.role === "assistant" && (
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <span className="text-[10px] font-semibold uppercase tracking-wider text-amber-300/90">
                  GeneralBot
                </span>
                <LaneBadge lane={msg.lane} />
              </div>
            )}

            {msg.role === "user" ? (
              <p className="text-xs leading-relaxed whitespace-pre-wrap">{msg.content}</p>
            ) : (
              <>
                <MarkdownMessage
                  content={msg.content}
                  verifiedSources={msg.sources}
                />
                {msg.status === "interrupted" && (
                  <p className="mt-1.5 text-[10px] text-amber-300">
                    ⚠ Generation was interrupted by app shutdown or power loss.
                  </p>
                )}

                {prevUserPrompt && (
                  <div className="mt-2">
                    <button
                      type="button"
                      onClick={() => void sendUserPrompt(prevUserPrompt, "web")}
                      className="inline-flex items-center gap-1.5 rounded-full border border-sky-400/50 bg-sky-500/20 px-3 py-1 text-[11px] font-medium text-sky-200 shadow-sm transition hover:border-sky-300 hover:bg-sky-500/35 hover:text-white"
                    >
                      <span>🌐 Yes — Search the web for this</span>
                    </button>
                  </div>
                )}

                <ProvenanceBar provenance={msg.provenance} />
                <SourceCardList sources={msg.sources} />
                {activeChatId && (
                  <FeedbackBar chatId={activeChatId} messageId={msg.id} />
                )}
              </>
            )}
          </article>
        );
      })}

      {isStreaming && (
        <article className="mr-2 rounded-2xl rounded-bl-md border border-indigo-400/40 bg-indigo-950/40 p-3">
          <div className="mb-1.5 flex items-center justify-between">
            <span className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-amber-300">
              <span className="inline-block h-1.5 w-1.5 animate-ping rounded-full bg-amber-300" />
              GeneralBot
            </span>
            {streamingPlan && <LaneBadge lane={streamingPlan} />}
          </div>
          {streamingText ? (
            <MarkdownMessage
              content={streamingText}
              verifiedSources={streamingSources}
            />
          ) : (
            <div className="orb-dots py-1" aria-label="Thinking">
              <span />
              <span />
              <span />
            </div>
          )}
          {activityLine && (
            <div className="mt-1.5 text-[10px] text-indigo-200/70">{activityLine}</div>
          )}
        </article>
      )}

      {errorBanner && (
        <div className="rounded-xl border border-rose-500/40 bg-rose-950/70 p-2.5 text-xs text-rose-200">
          {errorBanner}
        </div>
      )}

      <div ref={bottomRef} />
    </main>
  );
}
