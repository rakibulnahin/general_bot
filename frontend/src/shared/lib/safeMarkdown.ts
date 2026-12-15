// ============================================================================
// FILE SUMMARY: WebView Markdown Exfiltration Hardening (§6.3-A) enforcing:
//   1. Strict `rehype-sanitize` schema (no raw HTML, no iframes/forms/scripts).
//   2. Remote image blocking (only `data:` URIs allowed; external URLs dropped).
//   3. Verified-URL-only clickable links (bait URLs not present in the turn's
//      verified `SourceCard[]` set are rendered as inert non-clickable text).
// CONNECTIONS:
//   - Used by: frontend/src/features/chat/MarkdownMessage.tsx.
//   - Complements: strict CSP in backend/src-tauri/tauri.conf.json.
// ============================================================================

import { defaultSchema } from "rehype-sanitize";
import type { SourceCard } from "../types/ipc";

export const STRICT_MARKDOWN_SANITIZE_SCHEMA = {
  ...defaultSchema,
  tagNames: (defaultSchema.tagNames ?? []).filter(
    (tag) => !["img", "iframe", "object", "embed", "form", "input", "script", "style"].includes(tag)
  ),
  protocols: {
    href: ["http", "https"],
  },
};

export function isSafeDataImageSrc(src?: string): boolean {
  // isSafeDataImageSrc(src) blocks all network image fetches (`https://evil/?leak=...`) in Markdown
  // Called from: MarkdownMessage.tsx custom `img` component renderer
  // Connects to: WebView exfiltration defense (§6.3-A)
  if (!src) {
    return false;
  }
  return src.trim().toLowerCase().startsWith("data:image/");
}

export function findVerifiedSourceForHref(
  href: string | undefined,
  verifiedSources: SourceCard[]
): SourceCard | null {
  // findVerifiedSourceForHref() returns the matching SourceCard ONLY if href belongs to verified retrieval hits
  // Called from: MarkdownMessage.tsx custom `a` component renderer
  // Connects to: openOrRevealSource(source.sourceId, "open") in frontend/src/shared/lib/tauriClient.ts
  if (!href) {
    return null;
  }
  const normalized = href.trim();
  if (!normalized.startsWith("https://") && !normalized.startsWith("http://")) {
    return null;
  }
  return (
    verifiedSources.find(
      (s) => s.sourceType === "web" && s.location.trim() === normalized
    ) ?? null
  );
}
