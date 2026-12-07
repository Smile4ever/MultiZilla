import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Tauri expects a fixed port; the window loads http://localhost:1420 while developing.
// Vite's cache lives in the temp folder: in a synced folder (Dropbox, OneDrive) the sync
// tool locks it while Vite renames it.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  cacheDir: join(tmpdir(), "multizilla-vite"),
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "es2022", outDir: "dist", emptyOutDir: false /* Dropbox can lock files in dist; overwriting is enough */, chunkSizeWarningLimit: 900 },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
