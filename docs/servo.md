# Servo instead of the system WebView (experimental)

MultiZilla's interface normally runs in the system WebView: WebView2 on Windows, WebKitGTK on Linux, WKWebView on macOS.
On Windows it can run in [Servo](https://servo.org) instead, a web engine written in Rust that comes as the `servo` crate.
That is experimental: use it to try Servo, not for your daily MultiZilla.

## Choosing it

Every Windows build has both engines. *Preferences › General › Web engine* chooses one (`"engine": "servo"` or `"webview"` in `config.json`); *Restart now* starts MultiZilla again with it.
The engine is read once, at the start (`run()` in `src-tauri/src/lib.rs` builds Tauri with `tauri::Wry` or with the Servo runtime), so MultiZilla's code is generic over the runtime: commands that take an `AppHandle` or a window have a type parameter `RT: Runtime`, and the plugins reach Tauri through the `Host` trait (`plugins.rs`), so `Plugins` and `App` have none.
The restart goes through the crash guard: MultiZilla ends with exit code 75 (`crash::RESTART`) and the guard starts it again.

## Building

Nothing of its own: `tools\build.bat` (and `tools\build.bat release`) build Servo into MultiZilla on Windows, as a target dependency in `src-tauri/Cargo.toml`. Other systems build without it.
The first build compiles Servo (about 600 extra crates, a good half hour). SpiderMonkey, Servo's JavaScript engine, comes prebuilt (`mozjs_sys` downloads it), so MozillaBuild and LLVM are not needed.

## What works and what doesn't

The runtime is the crate `crates/tauri-runtime-servo`: an implementation of Tauri's runtime interface (`tauri-runtime`) on winit and the `servo` crate, used in place of `tauri-runtime-wry`.

What works:

- the main window and the notification popup, each with its own webview;
- Tauri's schemes (`tauri:`, `asset:`, `ipc:`) and the commands (`invoke`), events and plugins that build on them;
- mouse, wheel, keyboard, input methods (IME) and touch; cursors; resizing, scale factors and themes;
- the tray icon, menus and dialogs, which Tauri draws itself;
- Discord: discord.com runs in a hidden Servo window, and the agent finds its chats. It needs three things from the runtime (see *Web pages in Servo* below). The page's console messages go to `multizilla.log`. The WebView2 memory hint for hidden windows doesn't apply.

What doesn't, for now:

- Discord has only been tried briefly: login, voice and video haven't been tried. Telegram, IRC and Matrix are plugin programs without a window and work as usual.
- Video and sound: Servo plays them only with its `media-gstreamer` feature, which needs GStreamer installed (and shipped). Without it, `canPlayType` answers "" for everything, and MultiZilla opens videos, GIFs and voice messages in the system's player instead (`enginePlaysMedia` in `src/lib/media.ts`).
- `<select>` outside Windows: Servo leaves the picker to the embedder, and only Windows has one (a native popup menu, `popup.rs`); elsewhere the choice changes with the arrow keys only.
- Several webviews in one window, cookies, printing, devtools, dragging files into the page.
- Linux and macOS haven't been tried. On Linux, Tauri's tray icon and menus need GTK, which this runtime doesn't start.
- Android: the runtime is written for it (see below), but MultiZilla itself isn't built for Android yet.

## How it fits together

- **Threads.** Servo, winit's windows and the webviews live on the event loop's thread. The dispatchers Tauri hands out may be used from any thread; they send their work to that thread through the event loop proxy, and wait for the answer when there is one.
- **Pages and files.** Tauri loads the interface from `http://tauri.localhost` on Windows and Android and from `tauri://localhost` elsewhere. The first kind reaches the runtime through Servo's `load_web_resource` (without the request body), the second through a Servo protocol handler per scheme (with the body).
- **IPC.** Tauri posts its commands with a body, so they must go through a protocol handler. An initialization script (`crates/tauri-runtime-servo/src/init.js`) rewrites `http://ipc.localhost/…` to `ipc://localhost/…`, and gives the page `window.ipc.postMessage`, which WebView-based runtimes provide themselves and Tauri uses on Android. That one posts to `servo-ipc://localhost`, or, when a site's Content-Security-Policy blocks that, writes the message to the page console with a marker the runtime picks out.
- **Web pages in Servo.** Three things make discord.com run:
  - Servo's experimental web features are on (IndexedDB, IntersectionObserver, Web Animations, WebGL2 and others; `preferences()` in `context.rs`), as servoshell's `--enable-experimental-web-platform-features` does.
  - Servo has no Cache API yet (only a stub behind its service worker setting, which stays off). `init.js` gives pages an empty `caches` with real `Cache` and `CacheStorage` classes: Discord's WebAssembly checks `instanceof Cache`.
  - Scripts, style sheets and fonts over https are downloaded by the runtime itself (`fetcher.rs`, with reqwest), a few at a time per host, and tried again when a download breaks off. Servo 0.9 opens connections to a host without a limit, which Cloudflare answers by closing them, and it takes a body that breaks off for the whole file. Discord's 13 MB main script then arrived cut off at a different place every start. Requests with credentials, and everything else, still go through Servo.
- **Servo's script crate** is a patched copy (`crates/servo-script`, see its `MULTIZILLA.md`): an empty text field painted its placeholder as selected text, without a caret, and a select ignored the choice made with the click that also focused it. Drop it when a Servo release fixes both.
- **Android.** Windows come from winit, which runs on Android through `android-activity`. When the app goes to the background its surface goes away; the runtime lets go of it (`take_window`) and paints into the new one when the app returns (`set_window`). The app hands its `AndroidApp` to `tauri_runtime_servo::set_android_app` before building Tauri. Tauri's Android plugins (Kotlin, `run_on_android_context`) need its own activity and don't work with this runtime.

## Testing the runtime on its own

```
$env:CARGO_TARGET_DIR="$env:LOCALAPPDATA\MultiZilla-build"
cd crates\tauri-runtime-servo
cargo run --profile quick --example servo_window -- https://servo.org
```

The example opens one Servo window without Tauri.
