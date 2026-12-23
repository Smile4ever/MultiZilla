// MultiZilla's own plugins, as the repository has them: every folder in plugins/ with a
// plugin.json and a Cargo.toml. Nothing lists them by name: a new folder there is built
// (tools/build-plugins.mjs, tools/build-android.mjs), translated (tools/i18n.mjs) and shipped
// (src-tauri/build.rs for Android) like the others. plugins/echo has no Cargo.toml: it is an
// example for the settings folder, not part of an installation.
//
// A plugin is either a member of the shared workspace (plugins/Cargo.toml: one Cargo.lock
// for Telegram, Discord, IRC and Matrix) or a workspace of its own, when its Cargo.toml has a
// [workspace] section (Signal: presage and libsignal from git, with [patch] entries and
// versions that must not move the libraries of the others).
import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

export const root = resolve(import.meta.dirname, "..");

/** Files of a plugin folder that are its sources, not part of the installed plugin. */
const SOURCE = /^(Cargo\.toml|Cargo\.lock|build\.rs|.*\.md|\..*)$/i;

/**
 * @returns {{ name: string, dir: string, id: string, bin: string, files: string[],
 *   manifest: string, ownWorkspace: boolean, tdlib: boolean }[]}
 *   name: the folder's name; dir: its absolute path; bin: the program (the first word of
 *   "command"); files: what goes next to the program (plugin.json, agent.js, …); manifest:
 *   the Cargo.toml to build it with.
 */
export function ownPlugins() {
  const base = join(root, "plugins");
  const shared = join(base, "Cargo.toml");
  const members = /members\s*=\s*\[([^\]]*)\]/s.exec(readFileSync(shared, "utf8"))?.[1] ?? "";
  const out = [];
  for (const name of readdirSync(base).sort()) {
    const dir = join(base, name);
    if (!statSync(dir).isDirectory() || !existsSync(join(dir, "plugin.json")) || !existsSync(join(dir, "Cargo.toml"))) continue;
    const json = JSON.parse(readFileSync(join(dir, "plugin.json"), "utf8"));
    const cargo = readFileSync(join(dir, "Cargo.toml"), "utf8");
    const ownWorkspace = /^\[workspace\]/m.test(cargo);
    if (!ownWorkspace && !members.includes(`"${name}"`)) {
      throw new Error(`plugins/${name}: not in the members of plugins/Cargo.toml, and no [workspace] of its own`);
    }
    const command = Array.isArray(json.command) ? json.command : [json.command];
    const bin = String(command[0] ?? "");
    if (!new RegExp(`\\[\\[bin\\]\\][^[]*name\\s*=\\s*"${bin}"`, "s").test(cargo)) {
      throw new Error(`plugins/${name}: plugin.json runs "${bin}", which plugins/${name}/Cargo.toml has no [[bin]] for`);
    }
    const files = readdirSync(dir).filter((f) => statSync(join(dir, f)).isFile() && !SOURCE.test(f)).sort();
    out.push({
      name, dir, id: json.id, bin, files,
      manifest: ownWorkspace ? join(dir, "Cargo.toml") : shared,
      ownWorkspace,
      // TDLib comes as a DLL next to the program in the quick build (tools/build-plugins.mjs)
      tdlib: /\btdlib-rs\b/.test(cargo),
    });
  }
  return out;
}

/** The cargo manifests to build: the shared workspace first, then each one of its own. */
export function workspaces(plugins = ownPlugins()) {
  return [...new Set(plugins.map((p) => p.manifest))].sort((a, b) => Number(a !== join(root, "plugins", "Cargo.toml")) - Number(b !== join(root, "plugins", "Cargo.toml")));
}

// ------------------------------------------------------------------------------ RingRTC

/** Whether a workspace links RingRTC (calls: Signal's call library with its prebuilt WebRTC). */
export function needsWebrtc(manifest) {
  const lock = join(manifest, "..", "Cargo.lock");
  return existsSync(lock) && /name = "ringrtc"/.test(readFileSync(lock, "utf8"));
}

/**
 * The build folder of a workspace. On Windows the prebuilt WebRTC is linked with the static
 * C runtime, as Signal Desktop is, so such a plugin is built with +crt-static (its
 * .cargo/config.toml, and CARGO_TARGET_..._RUSTFLAGS here): in a folder of its own, so that
 * the other plugins' libraries, built without it, are never overwritten (cargo keeps one
 * copy of a library per folder, whatever the flags).
 */
export function targetFor(manifest, buildDir) {
  return process.platform === "win32" && needsWebrtc(manifest) ? join(buildDir, "static-crt") : buildDir;
}

/**
 * The environment for a workspace with RingRTC: its WebRTC download in the build folder
 * (OUTPUT_DIR), the static C runtime on Windows, and CMake for cubeb (the sound devices):
 * the one on the PATH, or the one that comes with Visual Studio's C++ tools.
 */
export function webrtcEnv(buildDir, env = process.env) {
  const out = { ...env, OUTPUT_DIR: env.OUTPUT_DIR || join(buildDir, "webrtc") };
  if (process.platform !== "win32") return out;
  out.CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static";
  const onPath = (env.PATH ?? env.Path ?? "").split(";").some((d) => d && existsSync(join(d, "cmake.exe")));
  if (!env.CMAKE && !onPath) {
    const vswhere = join(env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Microsoft Visual Studio", "Installer", "vswhere.exe");
    if (existsSync(vswhere)) {
      const found = execFileSync(vswhere, ["-latest", "-products", "*", "-find", "Common7\\IDE\\CommonExtensions\\Microsoft\\CMake\\CMake\\bin\\cmake.exe"], { encoding: "utf8" })
        .split(/\r?\n/)
        .find((l) => l.trim());
      if (found) out.CMAKE = found.trim();
    }
    if (!out.CMAKE) throw new Error("RingRTC needs CMake: install it, or Visual Studio's C++ CMake tools, or set CMAKE");
  }
  return out;
}

// ------------------------------------------------------------------------------ protoc

/** The protobuf compiler that prost-build looks for (libsignal, for the Signal plugin). */
const PROTOC_VERSION = "37.0";
const PROTOC_ASSET = {
  "win32-x64": "win64",
  "linux-x64": "linux-x86_64",
  "linux-arm64": "linux-aarch_64",
  "darwin-x64": "osx-universal_binary",
  "darwin-arm64": "osx-universal_binary",
};

/** Whether a workspace's libraries need protoc (prost-build in its Cargo.lock). */
export function needsProtoc(manifest) {
  const lock = join(manifest, "..", "Cargo.lock");
  return existsSync(lock) && /name = "prost-build"/.test(readFileSync(lock, "utf8"));
}

/**
 * The environment for cargo with PROTOC set: the one given (PROTOC, or protoc on the PATH),
 * otherwise Google's release, downloaded once into `buildDir`/protoc-<version>, as tdlib-rs
 * downloads TDLib. Nothing to install by hand, on Windows, Linux, macOS or in CI.
 */
export async function protocEnv(buildDir, env = process.env) {
  if (env.PROTOC) return env;
  const exe = process.platform === "win32" ? "protoc.exe" : "protoc";
  const onPath = (env.PATH ?? env.Path ?? "").split(process.platform === "win32" ? ";" : ":").some((d) => d && existsSync(join(d, exe)));
  if (onPath) return env;
  const asset = PROTOC_ASSET[`${process.platform}-${process.arch}`];
  if (!asset) throw new Error(`no protoc download for ${process.platform}-${process.arch}: install protoc, or set PROTOC`);
  const dir = join(buildDir, `protoc-${PROTOC_VERSION}`);
  const bin = join(dir, "bin", exe);
  if (!existsSync(bin)) {
    const url = `https://github.com/protocolbuffers/protobuf/releases/download/v${PROTOC_VERSION}/protoc-${PROTOC_VERSION}-${asset}.zip`;
    console.log(`plugins: downloading protoc ${PROTOC_VERSION} (${url})`);
    const res = await fetch(url);
    if (!res.ok) throw new Error(`${url}: ${res.status} ${res.statusText}`);
    mkdirSync(dir, { recursive: true });
    const zip = join(dir, "protoc.zip");
    writeFileSync(zip, Buffer.from(await res.arrayBuffer()));
    // Windows 10+ and macOS have a tar that reads zip files; Linux has unzip
    if (process.platform === "linux") execFileSync("unzip", ["-o", "-q", zip, "-d", dir], { stdio: "inherit" });
    // (on Windows its own bsdtar by name: Git's GNU tar may come first on the PATH)
    else execFileSync(process.platform === "win32" ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar", ["-xf", zip, "-C", dir], { stdio: "inherit" });
    rmSync(zip, { force: true });
    if (!existsSync(bin)) throw new Error(`${bin} is missing after unpacking ${url}`);
    if (process.platform !== "win32") chmodSync(bin, 0o755);
  }
  // prost-build reads PROTOC; rust-protobuf (libsignal-account-keys) only looks on the PATH
  const sep = process.platform === "win32" ? ";" : ":";
  const out = { ...env, PROTOC: bin, PATH: `${join(dir, "bin")}${sep}${env.PATH ?? env.Path ?? ""}` };
  delete out.Path;
  return out;
}
