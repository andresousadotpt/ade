import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  build: {
    // Only Electron's own Chromium runs this.
    target: "chrome146",
    // The content security policy allows no inline script and no data: URLs.
    modulePreload: { polyfill: false },
    assetsInlineLimit: 0,
  },
  test: { setupFiles: ["test/set-up.ts"] },
});
