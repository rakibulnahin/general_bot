// ============================================================================
// FILE SUMMARY: Frontend browser/WebView entry point mounting `<App />` inside
// `<StrictMode>` with global styles loaded.
// CONNECTIONS:
//   - Loaded by: frontend/index.html.
//   - Renders: frontend/src/app/App.tsx and imports shared/styles/globals.css.
// ============================================================================

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "../shared/styles/globals.css";
import { App } from "./App";

function mountApplication(): void {
  // mountApplication() attaches the React 19 UI tree to #root inside the Tauri WebView
  // Called from: module top-level execution in frontend/src/app/main.tsx
  // Connects to: App() in frontend/src/app/App.tsx
  const rootEl = document.getElementById("root");
  if (!rootEl) {
    throw new Error("Missing #root mount element in index.html");
  }
  createRoot(rootEl).render(
    <StrictMode>
      <App />
    </StrictMode>
  );
}

mountApplication();
