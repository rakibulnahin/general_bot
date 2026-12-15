// ============================================================================
// FILE SUMMARY: Visual Lane Badge (`🔒 Local lane` / `🌐 Web lane` / `🔀 Hybrid
// (merged locally)`) communicating data provenance per assistant turn (§8.3).
// CONNECTIONS:
//   - Rendered by: frontend/src/features/chat/MessageList.tsx.
// ============================================================================

import { GitMerge, Globe, Lock } from "lucide-react";

interface LaneBadgeProps {
  lane: "none" | "local" | "web" | "hybrid";
}

export function LaneBadge({ lane }: LaneBadgeProps) {
  // LaneBadge() renders an accessible text + icon indicator of which privacy lane produced an answer
  // Called from: frontend/src/features/chat/MessageList.tsx
  // Connects to: StoredMessage.lane and streamingPlan
  if (lane === "none") {
    return null;
  }
  if (lane === "local") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full border border-emerald-700/60 bg-emerald-950/70 px-2 py-0.5 text-[10px] text-emerald-300">
        <Lock className="h-2.5 w-2.5" /> Local lane
      </span>
    );
  }
  if (lane === "web") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full border border-sky-700/60 bg-sky-950/70 px-2 py-0.5 text-[10px] text-sky-300">
        <Globe className="h-2.5 w-2.5" /> Web lane
      </span>
    );
  }
  return (
    <span className="inline-flex items-center gap-1 rounded-full border border-purple-700/60 bg-purple-950/70 px-2 py-0.5 text-[10px] text-purple-300">
      <GitMerge className="h-2.5 w-2.5" /> Hybrid (merged on device)
    </span>
  );
}
