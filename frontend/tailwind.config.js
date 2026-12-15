// ============================================================================
// FILE SUMMARY: Tailwind CSS theme scanning all React feature components under
// frontend/index.html and frontend/src/**/*.{ts,tsx}.
// CONNECTIONS:
//   - Consumed by: frontend/postcss.config.js and frontend/src/shared/styles/globals.css.
// ============================================================================

/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {},
  },
  plugins: [],
};
