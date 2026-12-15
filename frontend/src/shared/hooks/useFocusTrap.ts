// ============================================================================
// FILE SUMMARY: Accessibility keyboard focus-trap and `Escape`-to-close hook
// for modal dialogs and slide-over drawers (§8.4 WCAG 2.2 AA requirements).
// CONNECTIONS:
//   - Imported by: PermissionModal.tsx, QueryPreviewModal.tsx,
//     PrivacyDashboard.tsx, GuardrailsManager.tsx, ModelManager.tsx, and
//     SettingsModal.tsx.
// ============================================================================

import { useEffect, type RefObject } from "react";

export function useFocusTrap(
  containerRef: RefObject<HTMLElement | null>,
  active: boolean,
  onEscape?: () => void
): void {
  // useFocusTrap() traps Tab focus inside an active modal and triggers onEscape when Esc is pressed
  // Called from: modal and drawer components across frontend/src/features/**
  // Connects to: DOM keydown listener and initial focus restoration (§8.4)
  useEffect(() => {
    if (!active) {
      return;
    }
    const previouslyFocused = document.activeElement as HTMLElement | null;
    const container = containerRef.current;
    const focusable = container?.querySelectorAll<HTMLElement>(
      'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
    );
    focusable?.[0]?.focus();

    function handleKeyDown(e: KeyboardEvent): void {
      // handleKeyDown() intercepts Escape and cycles Tab focus between first and last focusable controls
      // Called from: window keydown event inside useFocusTrap
      // Connects to: modal containerRef focusable elements
      if (e.key === "Escape" && onEscape) {
        e.preventDefault();
        onEscape();
        return;
      }
      if (e.key !== "Tab" || !focusable || focusable.length === 0) {
        return;
      }
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }

    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      previouslyFocused?.focus?.();
    };
  }, [active, containerRef, onEscape]);
}
