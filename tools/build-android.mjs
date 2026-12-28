// Builds MultiZilla for Android: one APK per processor type (arm64-v8a for phones and
// tablets, x86_64 for the emulator and Chromebooks) in %LOCALAPPDATA%\MultiZilla-android-build\apk
// on Windows, in build/android elsewhere (CI takes them from there).
//
//   node tools/build-android.mjs                    both processor types
//   node tools/build-android.mjs --target aarch64   only one (aarch64 or x86_64)
//
// Needs the Android SDK with an NDK (Android Studio › SDK Manager › SDK Tools › NDK) and Java
// (Android Studio's own, jbr, is found by itself); and the Rust targets
// (rustup target add aarch64-linux-android x86_64-linux-android).
//
// What happens:
// 1. The plugin programs (every folder in plugins/ with a Cargo.toml) are built for Android with
//    the NDK's compilers and put in the APK as native libraries, lib<program>.so: the only files
//    Android lets an app run (plugins.rs finds them next to libmultizilla_lib.so).
// 2. Tauri builds MultiZilla itself (src-tauri) as libmultizilla_lib.so and the APK
//    (src-tauri/gen/android, a Gradle project). Tauri wants a cdylib, which the desktops don't:
//    src-tauri/Cargo.toml says so only while this script runs (it is put back afterwards), so
//    the quick build on Windows doesn't link a DLL it never uses.
// 3. The APKs are signed: with MultiZilla's release key when MZ_ANDROID_KEYSTORE (a .jks file),
//    MZ_ANDROID_KEYSTORE_PASSWORD, MZ_ANDROID_KEY_ALIAS and MZ_ANDROID_KEY_PASSWORD are set (CI),
//    otherwise with Android's debug key (~/.android/debug.keystore), good for your own phone.
//    An APK signed with the debug key can't be updated by one signed with the release key:
//    uninstall it first.
//
// The Rust build folder: %LOCALAPPDATA%\MultiZilla-android-build (~/.cache/multizilla-android-build),
// never the quick build's: Android's compiler settings would make that one rebuild everything.
// Gradle's output (gradle, gradle-cache) and the plugin programs (plugin-libs) go there too: the
// project can be in Dropbox. Only Tauri insists on a place in it, for libmultizilla_lib.so:
// app/src/main/jniLibs, which Dropbox is told to skip and which is emptied after the build.
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve, sep } from "node:path";
import { needsProtoc, ownPlugins, protocEnv, workspaces } from "./own-plugins.mjs";

const root = resolve(import.meta.dirname, "..");
const win = process.platform === "win32";

const TARGETS = {
  aarch64: { triple: "aarch64-linux-android", abi: "arm64-v8a", clang: "aarch64-linux-android", flavor: "arm64" },
  x86_64: { triple: "x86_64-linux-android", abi: "x86_64", clang: "x86_64-linux-android", flavor: "x86_64" },
};
// Tauri's Android projects start at Android 7 (API 24)
const API = 24;

const args = process.argv.slice(2);
const chosen = args.flatMap((a, i) => (a === "--target" ? [args[i + 1]] : []));
const targets = chosen.length ? chosen : Object.keys(TARGETS);
for (const t of targets) if (!TARGETS[t]) fail(`--target ${t}: use ${Object.keys(TARGETS).join(" or ")}`);

function fail(text) {
  console.error(`build-android: ${text}`);
  process.exit(1);
}

// ---------------------------------------------------------------- the tools

const sdk = [
  process.env.ANDROID_HOME,
  process.env.ANDROID_SDK_ROOT,
  process.env.LOCALAPPDATA && join(process.env.LOCALAPPDATA, "Android", "Sdk"),
  join(homedir(), "Library", "Android", "sdk"),
  join(homedir(), "Android", "Sdk"),
].find((d) => d && existsSync(d));
if (!sdk) fail("no Android SDK: install Android Studio and open it once (it downloads the SDK), or set ANDROID_HOME");
// NDK r28: r30's static libc.a brings a Rust standard library of its own, which clashes with ours
const NDK = "28.2.13676358";
const ndk = [process.env.NDK_HOME, process.env.ANDROID_NDK_HOME, process.env.ANDROID_NDK_ROOT, join(sdk, "ndk", NDK)].find((d) => d && existsSync(d));
if (!ndk) fail(`no NDK ${NDK} in ${join(sdk, "ndk")}: Android Studio › Tools › SDK Manager › SDK Tools › NDK (Side by side), "Show Package Details", ${NDK}; or sdkmanager "ndk;${NDK}"`);
const java = [
  process.env.JAVA_HOME,
  win && "C:\\Program Files\\Android\\Android Studio\\jbr",
  "/Applications/Android Studio.app/Contents/jbr/Contents/Home",
  "/opt/android-studio/jbr",
].find((d) => d && existsSync(d));
if (!java) fail("no Java: set JAVA_HOME (Android Studio brings one in its jbr folder)");

const host = { win32: "windows-x86_64", linux: "linux-x86_64", darwin: "darwin-x86_64" }[process.platform];
const bin = join(ndk, "toolchains", "llvm", "prebuilt", host, "bin");
if (!existsSync(bin)) fail(`${bin} is missing: is ${ndk} a complete NDK?`);

const target =
  process.env.MZ_ANDROID_TARGET_DIR ||
  (process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "MultiZilla-android-build") : join(homedir(), ".cache", "multizilla-android-build"));

const env = {
  ...process.env, ANDROID_HOME: sdk, NDK_HOME: ndk, JAVA_HOME: java, CARGO_TARGET_DIR: target,
  // read by the build.gradle.kts files
  MZ_ANDROID_TARGET_DIR: target,
  GRADLE_OPTS: `${process.env.GRADLE_OPTS ?? ""} "-Dorg.gradle.projectcachedir=${join(target, "gradle-cache")}"`.trim(),
};

// Telegram's API key, built into the plugin (see docs/development.md): on Windows also from the
// user variables in the registry, as tools\build.bat does, for a console opened before setx
if (win) {
  for (const name of ["MZ_TELEGRAM_API_ID", "MZ_TELEGRAM_API_HASH"]) {
    if (env[name]) continue;
    try {
      const out = execFileSync("reg", ["query", "HKCU\\Environment", "/v", name], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
      const value = out.match(new RegExp(`${name}\\s+REG_\\w+\\s+(.+)`))?.[1]?.trim();
      if (value) env[name] = value;
    } catch {
      // not set: the login asks for a key of its own
    }
  }
}
if (!env.MZ_TELEGRAM_API_ID || !env.MZ_TELEGRAM_API_HASH) console.warn("build-android: no MZ_TELEGRAM_API_ID/MZ_TELEGRAM_API_HASH: Telegram's login will ask for an API key first");
env.PATH = `${join(java, "bin")}${win ? ";" : ":"}${env.PATH ?? env.Path ?? ""}`;
if (win) delete env.Path;
console.log(`build-android: SDK ${sdk}\n  NDK ${ndk}\n  Java ${java}\n  Rust build folder ${target}\n  for ${targets.join(", ")}`);

const gen = join(root, "src-tauri", "gen", "android");
if (!existsSync(join(gen, "app", "build.gradle.kts"))) fail(`${gen} is missing: it is part of the repository (made once with npx tauri android init)`);

// ---------------------------------------------------------------- 1. the plugin programs

// every plugin folder of the repository (tools/own-plugins.mjs), each workspace built once
const own = ownPlugins();
const plugins = own.map((p) => p.bin);
const pluginLibs = join(target, "plugin-libs");
const tauriLibs = join(gen, "app", "src", "main", "jniLibs");
const emptyTauriLibs = () => {
  for (const f of existsSync(tauriLibs) ? readdirSync(tauriLibs) : []) rmSync(join(tauriLibs, f), { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
};
if (win) {
  mkdirSync(tauriLibs, { recursive: true });
  try {
    writeFileSync(`${tauriLibs}:com.dropbox.ignored`, "1");
  } catch {
    // not NTFS: then it isn't a Dropbox folder that can be told so either
  }
}
emptyTauriLibs();

for (const t of targets) {
  const { triple, abi, clang } = TARGETS[t];
  const ext = win ? ".cmd" : "";
  const up = triple.toUpperCase().replaceAll("-", "_");
  const low = triple.replaceAll("-", "_");
  // TDLib, linked in, needs the NDK's C++ library; only those two files, in a folder of their
  // own: the NDK's library folder also has a static libc.a that the linker would take instead
  // of Android's libc.so
  const cxx = join(target, "android-cxx", triple);
  mkdirSync(cxx, { recursive: true });
  for (const f of ["libc++_static.a", "libc++abi.a"]) copyFileSync(join(bin, "..", "sysroot", "usr", "lib", triple, f), join(cxx, f));
  // ARM64 Android refuses to start a program whose TLS segment is aligned to less than 64
  // bytes ("executable's TLS segment is underaligned"; TDLib's thread_locals give the
  // Telegram plugin one aligned to 8). The NDK's crtbegin only adds an empty .tdata aligned
  // to 64 from API 29 on; for API 24 this object does the same, with one byte and kept
  // ("R") so that --gc-sections doesn't throw it away.
  let tlsAlign = "";
  if (t === "aarch64") {
    const src = join(cxx, "tls-align.s");
    tlsAlign = join(cxx, "tls-align.o");
    writeFileSync(
      src,
      ['\t.section .tdata.mz_tls_align,"awTR",@progbits', "\t.p2align 6", "\t.globl __mz_tls_align", "\t.type __mz_tls_align,@object",
        "__mz_tls_align:", "\t.byte 0", "\t.size __mz_tls_align, 1", ""].join("\n"),
    );
    execFileSync(join(bin, `clang${win ? ".exe" : ""}`), [`--target=${triple}${API}`, "-c", src, "-o", tlsAlign], { stdio: "inherit", env });
  }
  const tenv = {
    ...env,
    [`CARGO_TARGET_${up}_LINKER`]: join(bin, `${clang}${API}-clang${ext}`),
    [`CC_${low}`]: join(bin, `${clang}${API}-clang${ext}`),
    [`CXX_${low}`]: join(bin, `${clang}${API}-clang++${ext}`),
    [`AR_${low}`]: join(bin, `llvm-ar${win ? ".exe" : ""}`),
    [`RANLIB_${low}`]: join(bin, `llvm-ranlib${win ? ".exe" : ""}`),
    // only for this target, so nothing else in the build folder is compiled again
    // (tdlib-rs names libc++_static, which needs libc++abi: added for the final link only)
    [`CARGO_TARGET_${up}_RUSTFLAGS`]: `-L native=${cxx} -C link-arg=-lc++abi${tlsAlign ? ` -C link-arg=${tlsAlign}` : ""}`,
  };
  console.log(`build-android: plugin programs for ${triple}`);
  for (const manifest of workspaces(own)) {
    const wenv = needsProtoc(manifest) ? await protocEnv(target, tenv) : tenv;
    execFileSync("cargo", ["build", "--release", "--target", triple, "--manifest-path", manifest], { stdio: "inherit", env: wenv });
  }
  const out = join(pluginLibs, abi);
  mkdirSync(out, { recursive: true });
  for (const p of plugins) {
    const built = join(target, triple, "release", p);
    if (!existsSync(built)) fail(`${built} is missing after the build`);
    copyFileSync(built, join(out, `lib${p.replaceAll("-", "_")}.so`));
  }
}
// processor types not built this time: their old programs must not end up in the APK
for (const t of Object.keys(TARGETS)) if (!targets.includes(t)) rmSync(join(pluginLibs, TARGETS[t].abi), { recursive: true, force: true });

// ---------------------------------------------------------------- 2. MultiZilla and the APK

const cargoToml = join(root, "src-tauri", "Cargo.toml");
const original = readFileSync(cargoToml, "utf8");
const rlibOnly = /crate-type = \["rlib"\]/;
if (!rlibOnly.test(original)) fail(`${cargoToml}: crate-type = ["rlib"] not found`);
const restore = () => writeFileSync(cargoToml, original);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(sig, () => {
    restore();
    process.exit(130);
  });
}
writeFileSync(cargoToml, original.replace(rlibOnly, 'crate-type = ["staticlib", "cdylib", "rlib"]'));
try {
  const tauri = ["tauri", "android", "build", "--apk", "--split-per-abi", "--ci", ...targets.flatMap((t) => ["--target", t])];
  console.log(`build-android: npx ${tauri.join(" ")}`);
  execFileSync("npx", tauri, { stdio: "inherit", env, cwd: root, shell: win });
} finally {
  restore();
  emptyTauriLibs();
}

// ---------------------------------------------------------------- 3. the APKs

const version = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8")).version;
const outputs = join(target, "gradle", "app", "outputs", "apk");
const dest = win ? join(target, "apk") : join(root, "build", "android");
mkdirSync(dest, { recursive: true });
const found = [];
const walk = (dir) => {
  for (const e of existsSync(dir) ? readdirSync(dir, { withFileTypes: true }) : []) {
    const p = join(dir, e.name);
    if (e.isDirectory()) walk(p);
    else if (e.name.endsWith(".apk") && e.name.includes("release")) found.push(p);
  }
};
walk(outputs);
for (const t of targets) {
  // Tauri's Gradle project has a flavor per processor type: outputs/apk/<flavor>/release/
  const { abi, flavor } = TARGETS[t];
  const apk = found.filter((p) => p.includes(`${sep}${flavor}${sep}`)).sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
  if (!apk) fail(`no APK for ${abi} under ${outputs}`);
  const to = join(dest, `MultiZilla-${version}-android-${abi}.apk`);
  copyFileSync(apk, to);
  console.log(`build-android: ${to}`);
}
console.log("build-android: DONE");
