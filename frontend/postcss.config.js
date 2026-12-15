// ============================================================================
// FILE SUMMARY: PostCSS pipeline running Tailwind CSS and Autoprefixer.
// CONNECTIONS:
//   - Reads: frontend/tailwind.config.js.
//   - Used by: Vite CSS bundler in frontend/vite.config.ts.
// ============================================================================

export default {
  plugins: {
    tailwindcss: {},
    autoprefixer: {},
  },
};
