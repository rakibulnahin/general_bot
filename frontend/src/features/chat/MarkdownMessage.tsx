// ============================================================================
// FILE SUMMARY: Sanitized, Exfiltration-Proof Markdown Renderer (§6.3-A) using
// `react-markdown`, `remark-gfm`, and `rehype-sanitize` — dropping remote images
// and turning any link not in `verifiedSources` into inert non-clickable text.
// CONNECTIONS:
//   - Rendered by: frontend/src/features/chat/MessageList.tsx.
//   - Calls: frontend/src/shared/lib/safeMarkdown.ts and openOrRevealSource()
//     in frontend/src/shared/lib/tauriClient.ts.
// ============================================================================

import ReactMarkdown from "react-markdown";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import {
  findVerifiedSourceForHref,
  isSafeDataImageSrc,
  STRICT_MARKDOWN_SANITIZE_SCHEMA,
} from "../../shared/lib/safeMarkdown";
import { openOrRevealSource } from "../../shared/lib/tauriClient";
import type { SourceCard } from "../../shared/types/ipc";

interface MarkdownMessageProps {
  content: string;
  verifiedSources: SourceCard[];
}

export function MarkdownMessage({
  content,
  verifiedSources,
}: MarkdownMessageProps) {
  // MarkdownMessage() renders assistant Markdown while blocking remote image beacons and unverified bait links
  // Called from: frontend/src/features/chat/MessageList.tsx
  // Connects to: STRICT_MARKDOWN_SANITIZE_SCHEMA and openOrRevealSource(sourceId)
  return (
    <div className="prose prose-invert max-w-none text-xs leading-relaxed break-words">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        rehypePlugins={[[rehypeSanitize, STRICT_MARKDOWN_SANITIZE_SCHEMA]]}
        components={{
          img: ({ src, alt }) => {
            // img() drops any non-data: image source so Markdown cannot trigger outbound HTTP requests
            // Called from: ReactMarkdown AST renderer
            // Connects to: isSafeDataImageSrc() in frontend/src/shared/lib/safeMarkdown.ts
            if (!isSafeDataImageSrc(src)) {
              return null;
            }
            return <img src={src} alt={alt ?? ""} className="max-w-full rounded" />;
          },
          a: ({ href, children }) => {
            // a() only allows clicking URLs present in verifiedSources, routing via Rust open_source(sourceId)
            // Called from: ReactMarkdown AST renderer
            // Connects to: findVerifiedSourceForHref() and openOrRevealSource()
            const matched = findVerifiedSourceForHref(href, verifiedSources);
            if (!matched) {
              return (
                <span
                  title="Unverified link rendered as inert text for privacy"
                  className="text-slate-400 underline decoration-dotted"
                >
                  {children}
                </span>
              );
            }
            return (
              <button
                type="button"
                onClick={() => void openOrRevealSource(matched.sourceId, "open")}
                className="text-sky-300 underline hover:text-sky-200"
              >
                {children}
              </button>
            );
          },
          code: ({ children }) => {
            // code() styles inline and fenced code snippets safely as inert text
            // Called from: ReactMarkdown AST renderer
            // Connects to: Tailwind typography code styling
            return (
              <code className="rounded bg-slate-800 px-1 py-0.5 font-mono text-[11px] text-emerald-200">
                {children}
              </code>
            );
          },
        }}
      >
        {content}
      </ReactMarkdown>
    </div>
  );
}
