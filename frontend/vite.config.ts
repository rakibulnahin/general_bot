// ============================================================================
// FILE SUMMARY: Vite dev/build configuration bound to port 1420 for Tauri v2.
// CONNECTIONS:
//   - Matched by: backend/src-tauri/tauri.conf.json (`devUrl` & `frontendDist`).
//   - Bundles: frontend/src/app/main.tsx into frontend/dist/.
// ============================================================================

import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
  },
  build: {
    target: ["es2022", "chrome105", "safari15"],
    outDir: "dist",
  },
});
