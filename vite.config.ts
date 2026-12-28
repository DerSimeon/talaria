import { svelte } from "@sveltejs/vite-plugin-svelte";
import { cpSync } from "node:fs";
import { defineConfig } from "vite";

/** Fonts and picture decoders that pdf.js loads when a file needs them. */
const pdfParts = {
  name: "pdf-parts",
  apply: "build" as const,
  // quickjs would run scripts inside PDF files. It is not even shipped.
  writeBundle: () => ["cmaps", "standard_fonts", "iccs", "wasm"].forEach((d) => cpSync(`node_modules/pdfjs-dist/${d}`, `dist/pdf/${d}`, { recursive: true, filter: (f) => !/quickjs/i.test(f) })),
};

export default defineConfig({
  plugins: [svelte(), pdfParts],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1", watch: { ignored: ["**/src-tauri/**"] } },
  // WebView2 is evergreen Chromium; the Safari target keeps macOS and Linux webviews working later.
  // Nothing is inlined, because the security policy does not allow fonts from data: addresses.
  build: { target: ["chrome125", "safari17.5"], assetsInlineLimit: 0 },
});
