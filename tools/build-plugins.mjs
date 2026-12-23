// Builds MultiZilla's own plugin programs (every folder in plugins/ with a plugin.json and a
// Cargo.toml, tools/own-plugins.mjs: the shared workspace plugins/Cargo.toml, and those with a
// workspace of their own) and puts each plugin's folder, ready to use, in
// build/plugins/<name>: plugin.json, its files and the program. Tauri takes build/plugins
// along into the packages (bundle.resources), tools\build.bat copies it next to the
// installed multizilla.exe. Runs before every build (tauri.conf.json).
//
// The Rust build folder stays outside the project (Dropbox locks files in it):
// CARGO_TARGET_DIR, or else %LOCALAPPDATA%\MultiZilla-build (~/.cache/multizilla-build).
//
// tools\build.bat's quick build sets MZ_PLUGIN_PROFILE=quick (cargo profile "quick": the
// plugins unoptimised and incremental) and MZ_TDLIB=dll (TDLib as tdjson.dll next to the
// Telegram plugin instead of linked in). Without them: profile release, TDLib static, as the
// installers want it. MZ_TDLIB=local: TDLib from LOCAL_TDLIB_PATH (behind a proxy).
//
// --vite: builds the interface (npm run build) at the same time, as tauri.conf.json's
// beforeBuildCommand asks: Vite needs no cargo, so it costs no time next to the plugins.
//
// Android (Tauri sets TAURI_ENV_PLATFORM): only the interface. tools/build-android.mjs builds
// the plugin programs for Android itself, before it starts Tauri.
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { needsProtoc, needsWebrtc, ownPlugins, protocEnv, root, targetFor, webrtcEnv, workspaces } from "./own-plugins.mjs";

const target =
  process.env.CARGO_TARGET_DIR ||
  (process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "MultiZilla-build") : join(homedir(), ".cache", "multizilla-build"));
const exe = process.platform === "win32" ? ".exe" : "";
const profile = process.env.MZ_PLUGIN_PROFILE || "release";
const tdlib = process.env.MZ_TDLIB || "static";

// every plugin folder in the repository, with its program (the [[bin]] of its Cargo.toml)
const plugins = ownPlugins();
const shared = join(root, "plugins", "Cargo.toml");

const features = {
  static: [],
  dll: ["--no-default-features", "--features", "multizilla-telegram/tdlib-download"],
  local: ["--no-default-features", "--features", "multizilla-telegram/tdlib-local,multizilla-telegram/tdlib-static"],
}[tdlib];
if (!features) throw new Error(`MZ_TDLIB=${tdlib}: use static, dll or local`);

// the interface alongside; its result is awaited at the end
const vite = process.argv.includes("--vite")
  ? new Promise((done, fail) => {
      const p = spawn("npm", ["run", "build"], { cwd: root, stdio: "inherit", shell: true });
      p.on("error", fail);
      p.on("exit", (code) => (code === 0 ? done() : fail(new Error(`npm run build: exit code ${code}`))));
    })
  : Promise.resolve();
vite.catch(() => {}); // reported below, after cargo

if (["android", "ios"].includes(process.env.TAURI_ENV_PLATFORM ?? "")) {
  console.log("plugins: built by tools/build-android.mjs for Android; only the interface here");
  await vite;
  process.exit(0);
}

console.log(`plugins: building ${plugins.map((p) => p.bin).join(", ")} (profile ${profile}, TDLib ${tdlib})`);
// the shared workspace with TDLib's features; a workspace of its own as it is
// (protoc only for a workspace whose libraries need it, downloaded once into the build folder)
for (const manifest of workspaces(plugins)) {
  let env = needsProtoc(manifest) ? await protocEnv(target) : process.env;
  // (RingRTC: WebRTC, CMake and on Windows the static C runtime, in a build folder of its own)
  if (needsWebrtc(manifest)) env = webrtcEnv(target, env);
  execFileSync("cargo", ["build", "--profile", profile, ...(manifest === shared ? features : []), "--manifest-path", manifest], {
    stdio: "inherit",
    env: { ...env, CARGO_TARGET_DIR: targetFor(manifest, target) },
  });
}

// Only files that changed are written: tauri-build watches build/plugins (bundle.resources),
// and a rewritten file, even an identical one, makes every build start over from its build
// script.
function update(from, to) {
  const data = readFileSync(from);
  if (existsSync(to) && readFileSync(to).equals(data)) return false;
  copyFileSync(from, to);
  return true;
}

// The version of MultiZilla's own plugins: that of their workspace (plugins/Cargo.toml),
// written into the plugin.json next to the program, so Preferences and MultiZilla's tab show
// the version that was built, never an old number from the source plugin.json.
const pluginVersion = /\[workspace\.package\][^[]*?\bversion\s*=\s*"([^"]+)"/s.exec(readFileSync(join(root, "plugins", "Cargo.toml"), "utf8"))?.[1];
if (!pluginVersion) throw new Error("no [workspace.package] version in plugins/Cargo.toml");

/** plugin.json with the built version in it; written only when it changed. */
function stamp(from, to) {
  const data = Buffer.from(`${JSON.stringify({ ...JSON.parse(readFileSync(from, "utf8")), version: pluginVersion }, null, 2)}\n`);
  if (existsSync(to) && readFileSync(to).equals(data)) return false;
  writeFileSync(to, data);
  return true;
}

// tdjson.dll with OpenSSL and zlib, as the Telegram plugin's build.rs unpacked them: the
// newest copy under the build folder of multizilla-telegram (older builds keep their own).
function tdlibDlls() {
  if (tdlib !== "dll" || process.platform !== "win32") return [];
  const build = join(target, profile, "build");
  let best = null;
  const walk = (dir, depth) => {
    if (depth > 5 || !existsSync(dir)) return;
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      if (!e.isDirectory()) continue;
      const d = join(dir, e.name);
      const dll = join(d, "tdjson.dll");
      if (e.name === "bin" && existsSync(dll)) {
        const t = statSync(dll).mtimeMs;
        if (!best || t > best.t) best = { dir: d, t };
      } else walk(d, depth + 1);
    }
  };
  for (const e of existsSync(build) ? readdirSync(build) : []) if (e.startsWith("multizilla-telegram")) walk(join(build, e), 0);
  if (!best) throw new Error(`no tdjson.dll under ${build}\\multizilla-telegram*`);
  return readdirSync(best.dir).filter((f) => f.toLowerCase().endsWith(".dll")).map((f) => join(best.dir, f));
}

for (const p of plugins) {
  const src = p.dir;
  const out = join(root, "build", "plugins", p.name);
  mkdirSync(out, { recursive: true });
  const built = join(targetFor(p.manifest, target), profile, p.bin + exe);
  if (!existsSync(built)) throw new Error(`${built} is missing after the build`);
  const files = [...p.files.map((f) => [join(src, f), f]), [built, p.bin + exe]];
  if (p.tdlib) files.push(...tdlibDlls().map((f) => [f, basename(f)]));
  // files of an older version that are no longer part of the plugin (the DLLs after a
  // release build, which links TDLib in)
  for (const f of readdirSync(out)) if (!files.some(([, name]) => name === f)) rmSync(join(out, f), { recursive: true, force: true });
  const changed = files.filter(([from, name]) => (name === "plugin.json" ? stamp(from, join(out, name)) : update(from, join(out, name)))).map(([, name]) => name);
  console.log(`plugin ${p.id}: ${changed.length ? `updated ${changed.join(", ")}` : "unchanged"} in ${out}`);
}

await vite;
