// ============================================================================
// FILE SUMMARY: Per-message `👍 / 👎` Feedback Bar + quick reason tags +
// shortcuts to open the per-chat Memory and Audit Log drawers (§8.3).
// CONNECTIONS:
//   - Rendered by: frontend/src/features/chat/MessageList.tsx.
//   - Calls: submitFeedback() in frontend/src/shared/lib/tauriClient.ts and
//     useAppStore.setDrawer("audit" | "memories").
// ============================================================================

import { Activity, Brain, ThumbsDown, ThumbsUp } from "lucide-react";
import { useState } from "react";
import { submitFeedback } from "../../shared/lib/tauriClient";
import { useAppStore } from "../window-shell/useAppStore";

interface FeedbackBarProps {
  chatId: string;
  messageId: string;
}

export function FeedbackBar({ chatId, messageId }: FeedbackBarProps) {
  // FeedbackBar() lets users upvote/downvote answers to adapt Bayesian source_scores and inspect logs
  // Called from: frontend/src/features/chat/MessageList.tsx
  // Connects to: submitFeedback() -> backend/src-tauri/src/commands/feedback.rs
  const [selectedRating, setSelectedRating] = useState<1 | -1 | null>(null);
  const setDrawer = useAppStore((s) => s.setDrawer);

  async function handleRate(rating: 1 | -1, reasonTag?: string): Promise<void> {
    // handleRate() submits +1 or -1 feedback for messageId to app.db
    // Called from: ThumbsUp / ThumbsDown / reason buttons in FeedbackBar
    // Connects to: submitFeedback() in frontend/src/shared/lib/tauriClient.ts
    setSelectedRating(rating);
    await submitFeedback(chatId, messageId, rating, reasonTag);
  }

  return (
    <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2 text-[11px] text-slate-400">
      <div className="flex items-center gap-1">
        <button
          type="button"
          onClick={() => void handleRate(1, "helpful")}
          aria-label="Mark answer helpful"
          className={`rounded p-1 hover:bg-slate-800 ${
            selectedRating === 1 ? "text-emerald-400" : ""
          }`}
        >
          <ThumbsUp className="h-3 w-3" />
        </button>
        <button
          type="button"
          onClick={() => void handleRate(-1, "wrong_source")}
          aria-label="Mark answer unhelpful"
          className={`rounded p-1 hover:bg-slate-800 ${
            selectedRating === -1 ? "text-rose-400" : ""
          }`}
        >
          <ThumbsDown className="h-3 w-3" />
        </button>
        {selectedRating === -1 && (
          <div className="flex gap-1">
            <button
              type="button"
              onClick={() => void handleRate(-1, "wrong_source")}
              className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] hover:bg-slate-700"
            >
              Wrong source
            </button>
            <button
              type="button"
              onClick={() => void handleRate(-1, "outdated")}
              className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] hover:bg-slate-700"
            >
              Outdated
            </button>
          </div>
        )}
      </div>

      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={() => setDrawer("memories")}
          className="inline-flex items-center gap-1 hover:text-slate-200"
        >
          <Brain className="h-3 w-3" /> Memory
        </button>
        <button
          type="button"
          onClick={() => setDrawer("audit")}
          className="inline-flex items-center gap-1 hover:text-slate-200"
        >
          <Activity className="h-3 w-3" /> Activity
        </button>
      </div>
    </div>
  );
}
