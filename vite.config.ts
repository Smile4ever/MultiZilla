import { defineConfig, type Plugin } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

/** dist is overwritten, never emptied (Dropbox can lock it): this removes the files of
 * earlier builds from dist/assets afterwards. Tauri puts all of dist into multizilla.exe and
 * compresses it on every build, so leftovers made the program bigger and the build slower. */
function pruneAssets(): Plugin {
  let keep = new Set<string>();
  return {
    name: "multizilla-prune-assets",
    apply: "build",
    writeBundle(_options, bundle) {
      keep = new Set(Object.keys(bundle).map((f) => f.replace(/\\/g, "/")));
    },
    closeBundle() {
      const dir = join("dist", "assets");
      let files: string[] = [];
      try {
        files = readdirSync(dir);
      } catch {
        return;
      }
      for (const f of files) {
        if (keep.has(`assets/${f}`)) continue;
        try {
          rmSync(join(dir, f));
        } catch (e) {
          // locked by the sync tool or the virus scanner: it goes next time
          console.warn(`dist/assets/${f} not removed: ${e}`);
        }
      }
    },
  };
}

// Tauri expects a fixed port; the window loads http://localhost:1420 while developing.
// Vite's cache lives in the temp folder: in a synced folder (Dropbox, OneDrive) the sync
// tool locks it while Vite renames it.
export default defineConfig({
  plugins: [svelte(), pruneAssets()],
  clearScreen: false,
  cacheDir: join(tmpdir(), "multizilla-vite"),
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "es2022", outDir: "dist", emptyOutDir: false /* Dropbox can lock files in dist; overwriting is enough */, chunkSizeWarningLimit: 900 },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
