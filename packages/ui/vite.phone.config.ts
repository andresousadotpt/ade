import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

/** Makes the service worker, which knows every file of this build. Another build is another version. */
function serviceWorker(): Plugin {
  const here = join(import.meta.dirname, "phone");
  return {
    name: "ade-service-worker",
    apply: "build",
    generateBundle: {
      order: "post",
      handler(_, bundle) {
        const files = new Map<string, string | Uint8Array>();
        for (const file of Object.values(bundle)) files.set(`/${file.fileName}`, file.type === "chunk" ? file.code : file.source);
        for (const name of readdirSync(join(here, "public"))) files.set(`/${name}`, readFileSync(join(here, "public", name)));
        const names = [...files.keys()].sort();
        const hash = createHash("sha256");
        const source = readFileSync(join(here, "sw.js"), "utf8");
        for (const text of [source, ...names.flatMap((name) => [name, files.get(name)!])]) hash.update(text).update("\0");
        const text = source.replace("__VERSION__", hash.digest("hex").slice(0, 16)).replace('"__FILES__"', JSON.stringify(JSON.stringify(names)));
        this.emitFile({ type: "asset", fileName: "sw.js", source: text });
      },
    },
  };
}

/** The app for phones. It has its own entry and folder, so the desktop's bundle does not change with it. */
export default defineConfig({
  root: "phone",
  plugins: [react(), serviceWorker()],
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
