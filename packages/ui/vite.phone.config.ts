import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

/** The app for phones. It has its own entry and folder, so the desktop's bundle does not change with it. */
export default defineConfig({
  root: "phone",
  plugins: [react()],
  build: {
    outDir: "dist",
    target: "safari17",
    // The server serves files by exact name, so there are no folders.
    assetsDir: "",
    // The content security policy allows no inline script and no data: URLs.
    modulePreload: { polyfill: false },
    assetsInlineLimit: 0,
  },
});
