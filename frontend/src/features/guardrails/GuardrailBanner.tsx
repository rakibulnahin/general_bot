// ============================================================================
// FILE SUMMARY: Inline confirmation banner shown whenever `set_path_guardrail`
// adds a rule from natural language in chat, offering 1-click `[Make Global]`
// and `[Undo]` controls (§6.4-F).
// CONNECTIONS:
//   - Rendered by: frontend/src/features/chat/MessageList.tsx.
//   - Calls: promotePathRule() and removePathRule() in tauriClient.ts, plus
//     useChatStore.dismissGuardrailNotice().
// ============================================================================

import { ShieldCheck, Undo2 } from "lucide-react";
import { promotePathRule, removePathRule } from "../../shared/lib/tauriClient";
import { useChatStore, type AddedGuardrailNotice } from "../chat/useChatStore";

interface GuardrailBannerProps {
  notice: AddedGuardrailNotice;
}

export function GuardrailBanner({ notice }: GuardrailBannerProps) {
  // GuardrailBanner() displays confirmation and quick Undo/Promote buttons for chat-triggered path rules
  // Called from: frontend/src/features/chat/MessageList.tsx
  // Connects to: promotePathRule() and removePathRule() -> backend/src-tauri/src/commands/permissions.rs
  const dismiss = useChatStore((s) => s.dismissGuardrailNotice);

  async function handlePromote(): Promise<void> {
    // handlePromote() upgrades a per-chat guardrail rule to Global across all chats and reboots
    // Called from: [Promote to Global] button in GuardrailBanner
    // Connects to: promotePathRule() in frontend/src/shared/lib/tauriClient.ts
    await promotePathRule(notice.ruleId);
    dismiss();
  }

  async function handleUndo(): Promise<void> {
    // handleUndo() removes an unintended natural-language guardrail rule immediately
    // Called from: [Undo] button in GuardrailBanner
    // Connects to: removePathRule() in frontend/src/shared/lib/tauriClient.ts
    await removePathRule(notice.ruleId, true);
    dismiss();
  }

  return (
    <div className="rounded-lg border border-amber-700/60 bg-amber-950/50 p-2 text-xs text-amber-200 space-y-1.5">
      <div className="flex items-center gap-1.5 font-medium">
        <ShieldCheck className="h-3.5 w-3.5 text-amber-400" />
        <span>
          Guardrail active ({notice.scope} • {notice.policy}):{" "}
          <code className="font-mono text-[11px]">{notice.targetPath}</code>
        </span>
      </div>
      <div className="flex items-center gap-2">
        {notice.scope === "chat" && (
          <button
            type="button"
            onClick={() => void handlePromote()}
            className="rounded bg-amber-700/60 px-2 py-0.5 text-[11px] text-white hover:bg-amber-600"
          >
            Promote to Global
          </button>
        )}
        <button
          type="button"
          onClick={() => void handleUndo()}
          className="inline-flex items-center gap-1 rounded bg-slate-800 px-2 py-0.5 text-[11px] text-slate-200 hover:bg-slate-700"
        >
          <Undo2 className="h-3 w-3" /> Undo
        </button>
        <button
          type="button"
          onClick={dismiss}
          className="ml-auto text-[10px] text-slate-400 hover:text-slate-200"
        >
          Dismiss
        </button>
      </div>
    </div>
  );
}
