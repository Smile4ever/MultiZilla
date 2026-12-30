# Developing MultiZilla

For people working on MultiZilla itself: building, tests, translations and the layout of the code.
Installing and using it is covered in the [README](../README.md); what it can do is in [features.md](features.md).
A change users will notice also goes in the [changelog](../CHANGELOG.md), under the version that isn't released yet.

MultiZilla is a [Tauri 2](https://tauri.app) app: a Rust backend (`src-tauri/`) and a Svelte 5 interface (`src/`) in the system WebView.

## What you need

- **Rust** (stable) via <https://rustup.rs>.
- **Node.js** 20 or newer, with npm.
- **Windows:** the *Visual Studio Build Tools* with "Desktop development with C++" (MSVC and the Windows SDK). WebView2 comes with Windows 10 and 11.
- **macOS:** the Xcode command line tools (`xcode-select --install`).
- **Linux (Debian/Ubuntu)** — the tray icon needs `libayatana-appindicator3-1` at run time; without it MultiZilla runs without one:
  ```
  sudo apt install build-essential curl file libssl-dev libwebkit2gtk-4.1-dev libxdo-dev libayatana-appindicator3-dev librsvg2-dev libc++-dev libc++abi-dev
  ```

TDLib, Telegram's library, belongs to the Telegram plugin (`plugins/telegram`, the program `multizilla-telegram`), not to MultiZilla itself.
It is downloaded as a prebuilt static library while building (`tdlib-rs`, feature `tdlib-download`) and linked into the plugin.
The Signal plugin (`plugins/signal`) uses presage and libsignal, whose build scripts need Google's protobuf compiler `protoc`. Nothing to install: `tools/build-plugins.mjs` uses `protoc` from the PATH or `PROTOC` when there is one, and otherwise downloads the release once into the Rust build folder (`protoc-<version>`), as tdlib-rs does with TDLib. Its SQLite is built in (not SQLCipher, which would need OpenSSL); the store is in the plugin's data folder.
Without internet access during the build, download the matching TDLib build from the [tdlib-rs releases](https://github.com/FedericoBruzzone/tdlib-rs/releases) yourself, unpack it and build the plugins with:

```
LOCAL_TDLIB_PATH=/path/to/tdlib MZ_TDLIB=local npm run plugins
```

## Running from source

```
npm install --legacy-peer-deps
npm run tauri dev        # starts Vite and the app; changes in src/ reload at once
```

`--legacy-peer-deps` works around a peer-dependency bug in npm; the `.npmrc` in this folder sets it for good.
On Windows, use the quick build of `tools\build.bat` instead (see *Building*): `tauri dev` compiles a debug profile of its own (about 30 GB in the build folder, 15 minutes the first time), and a quick build takes only half a minute.
The first build takes a while (TDLib's bindings, the plugins and the Tauri crates); after that a change in Rust rebuilds in seconds.

Working in a Dropbox folder? Then Dropbox should skip `node_modules`, `dist` and `src-tauri\target` (gigabytes, and it locks files while the build writes them). `tools\build.bat` creates them (and `plugins\target`) and marks them as ignored, so a cargo run without `CARGO_TARGET_DIR` is never synced; by hand: `Set-Content -Path src-tauri\target -Stream com.dropbox.ignored -Value 1` in PowerShell. Vite keeps its cache in the temp folder for the same reason, and on Windows `tools\build.bat` puts the Rust build folder in `%LOCALAPPDATA%\MultiZilla-build` (the installers end up in its `release\bundle`): even ignored, files in Dropbox got locked mid-build. Vite overwrites `dist` instead of emptying it, for the same reason, and removes the files of earlier builds from `dist/assets` afterwards: Tauri puts all of `dist` into the program.

The app uses the real settings folder (see the README). To try things without touching your own accounts, use another user or point `HOME`/`APPDATA` elsewhere.

## Building

```
npm run tauri build
```

On Windows, `tools\build.bat` has two ways:

- `tools\build.bat` (nothing after it): a quick build of your own copy, to test a change. No installer; profile `quick` (libraries optimised once, MultiZilla and the plugin programs unoptimised and incremental, no LTO), TDLib as `tdjson.dll` next to the Telegram plugin instead of linked in (`MZ_PLUGIN_PROFILE=quick`, `MZ_TDLIB=dll` for `tools/build-plugins.mjs`), and Rust's own linker `rust-lld`, set for every cargo run in the repository in `.cargo/config.toml` (Microsoft's `link.exe` only when `rust-lld` is missing or itself fails to link; switching linkers rebuilds every library, so a compile error never triggers it, and a `cargo test` in the same build folder uses the same linker and reuses the libraries). It replaces `%LOCALAPPDATA%\MultiZilla\multizilla.exe` and the `plugins` folder next to it, closes the running MultiZilla and starts the new one. The first run compiles the libraries (about 15 minutes); after that a change takes about half a minute. Log: `tools\build.log`.
- `tools\build.bat release`: runs the checks, tests and translation check, then makes the installers (TDLib linked into the Telegram plugin, thin LTO).
- Telegram API key: with `MZ_TELEGRAM_API_ID` and `MZ_TELEGRAM_API_HASH` set while building, the Telegram plugin has MultiZilla's key built in and users go straight to the QR code; without them the login asks for a key of their own first. On Windows, set them once as user variables (`setx MZ_TELEGRAM_API_ID …`); `tools\build.bat` also reads them from the registry, so a console opened earlier picks them up. In CI they are repository secrets of the same names. Never put them in the repository. At run time the same variables go before the built-in key: MultiZilla reads them (on Windows also from the registry, `tgkeys.rs`) and passes them on to the plugin. The key is never in the settings: `api_id` and `api_hash` from an older `config.json` move to the user variables (Windows) at the first start, and are removed.
- On Windows every build includes the Servo engine; *Preferences › General › Web engine* chooses it instead of WebView2 (experimental, see [servo.md](servo.md)).

The packages end up in `src-tauri/target/release/bundle/` (with `tools\build.bat release` on Windows: `%LOCALAPPDATA%\MultiZilla-build\release\bundle\`):

- Windows: `nsis/` (a per-user setup without admin rights; there is no MSI);
- macOS: `macos/MultiZilla.app` and `dmg/`;
- Linux: `appimage/`, `deb/` and `rpm/`.

**Flatpak (Linux).** `tools/flatpak.sh` builds the `.deb`, puts it with the C++ library TDLib needs (libc++, which the GNOME runtime lacks) in `build/flatpak/`, and makes the Flatpak from `packaging/flatpak/org.itsafeature.MultiZilla.yml`:

```
flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50
tools/flatpak.sh            # builds and installs it: flatpak run org.itsafeature.MultiZilla
tools/flatpak.sh bundle     # MultiZilla.flatpak, a single file to pass on
```

The tray icon needs libayatana-appindicator, which the runtime doesn't have; the manifest builds it (with its dependencies) from the recipe of [flathub/shared-modules](https://github.com/flathub/shared-modules), copied into `packaging/flatpak/shared-modules/`. That makes the first build take a few minutes longer. Flathub wants a build from source without network (cargo and npm sources vendored); that is not done yet.

**Android.** `node tools/build-android.mjs` makes one APK per processor type in `%LOCALAPPDATA%\MultiZilla-android-build\apk` (`build/android/` on Linux and macOS): `arm64-v8a` for phones and tablets, `x86_64` for the emulator and Chromebooks (`--target aarch64` or `--target x86_64` builds only one). It needs the Android SDK with an NDK (Android Studio › *SDK Manager* › *SDK Tools* › *NDK (Side by side)*), Java (Android Studio's own is found by itself) and `rustup target add aarch64-linux-android x86_64-linux-android`. It works on Windows, macOS and Linux.

- The plugin programs are built for Android and go into the APK as native libraries (`lib/<abi>/libmultizilla_telegram.so` and so on): Android only lets an app run programs from its native library folder. MultiZilla finds them next to its own `libmultizilla_lib.so` (`plugins.rs`, `android_program`). Their `plugin.json` and `agent.js` are built into MultiZilla and written to the app's data folder at every start (`install_mobile_plugins`).
- Tauri wants `crate-type = ["staticlib", "cdylib", "rlib"]` for Android; the desktops only need `rlib`, and the quick build would otherwise link a DLL every time. The script changes `src-tauri/Cargo.toml` only while it runs and puts it back afterwards (also on Ctrl+C).
- The Rust build folder is `%LOCALAPPDATA%\MultiZilla-android-build` (`~/.cache/multizilla-android-build`), never the quick build's. All other build output goes there too, because the project can be in Dropbox: Gradle's (`gradle`, `gradle-cache`; the `build.gradle.kts` files set it, so Android Studio follows) and the plugin programs (`plugin-libs`). Only Tauri insists on `app/src/main/jniLibs` in the project for `libmultizilla_lib.so`; the script tells Dropbox to skip that folder and empties it after the build.
- `src-tauri/gen/android` is the Gradle project (made once with `npx tauri android init`, then changed by hand: signing, `extractNativeLibs`); it is part of the repository. To run it from Android Studio, build once with the script (it builds the plugin programs), then open `src-tauri/gen/android`.
- Signing: with MultiZilla's release key when `MZ_ANDROID_KEYSTORE` (the `.jks` file), `MZ_ANDROID_KEYSTORE_PASSWORD`, `MZ_ANDROID_KEY_ALIAS` and `MZ_ANDROID_KEY_PASSWORD` are set; otherwise with Android's debug key (`~/.android/debug.keystore`), fine for your own phone. An APK with the debug key can't be updated with one signed with the release key: uninstall it first. Make the release key once and never lose it, or users can't update any more:
  ```
  keytool -genkeypair -v -keystore multizilla.jks -keyalg RSA -keysize 4096 -validity 36500 -alias multizilla
  ```
  In CI the file goes base64-encoded into the secret `MZ_ANDROID_KEYSTORE_BASE64`, with `MZ_ANDROID_KEYSTORE_PASSWORD`, `MZ_ANDROID_KEY_ALIAS` and `MZ_ANDROID_KEY_PASSWORD` next to it. Never put the key in the repository.
- On a narrow screen (up to 700 pixels wide) the chat list fills the screen; choosing a chat shows the conversation, and ← or Android's back button goes back to the list. Panels fill the screen. Discord always connects directly there (*Connect directly*), because the web app would need its window open the whole time; the window (an activity of its own) opens only to log in, for a captcha or a call. There is no tray icon and no notification window of MultiZilla's own: notifications are Android's.
- What is different on Android hangs on `store.mobile`, which also puts the class `mobile` on `<html>`: `app.css` gives every control the size of a finger there (weakly, with `:where()`; a component's own rule wins), and components add what they need under `:global(.mobile)`. `store.narrow` (one pane) and `store.small` (no room for the member list beside the conversation) depend on the size of the window, on a desktop too. `ctx.drop` in `contextmenu.svelte.ts` lets Back close an open drop-down list; the rest of Back is `back()` in `App.svelte`. `window.MzAndroid.bars(colour, dark)` (`MainActivity.kt`) colours the system's bars.

A package only works on the kind of system it was built on (build on Windows for Windows, on a Mac for macOS).
Without a code signing certificate, Windows SmartScreen shows "Unknown publisher" the first time (*More info › Run anyway*), and macOS asks you to allow the app in *System Settings › Privacy & Security*.

The icons in `src-tauri/icons/` are made from one picture with `npx tauri icon picture.png`.

## Tests and checks

```
npm test                                 # frontend tests (Vitest)
npm run check                            # Svelte and TypeScript (svelte-check)
# Windows: build in the quick build's folder (not in src-tauri\target, which is in Dropbox here)
# and with its profile, so the libraries are reused: PowerShell
#   $env:CARGO_TARGET_DIR="$env:LOCALAPPDATA\MultiZilla-build"
cd src-tauri && cargo test --profile quick     # backend tests
cd src-tauri && cargo clippy --profile quick   # Rust lints
cd plugins && cargo test --profile quick && cargo clippy --profile quick # the plugin programs (Telegram, Discord, IRC, Matrix)
cd plugins/signal && cargo test --profile quick && cargo clippy --profile quick # Signal: a workspace of its own (needs protoc: see above)
npm run i18n -- --check                  # every text translated
```

CI (`.github/workflows/ci.yml`) runs all of these on every push, and builds the app on Windows, macOS and Linux. The packages are under *Artifacts* with the run.

### Releasing

CI makes a GitHub release by itself. To release:

1. Raise the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` (CI refuses when they differ), in `plugins/signal/Cargo.toml`, and in `plugins/Cargo.toml` (`[workspace.package]`): `tools/build-plugins.mjs` writes that version into the `plugin.json` of MultiZilla's own plugins, which Preferences and the *MultiZilla* tab show.
2. In `CHANGELOG.md`, change the heading `## 0.5.0 (not released yet)` into `## 0.5.0 (2027-01-15)`.
3. Get it onto `main` and push.

When the version is higher than the newest release tag (such as `0.4.0`, without a `v`) and the changelog no longer says *not released yet*, a push to `main` builds on all three systems and for Android, and creates the release `0.5.0` with every package (the APKs too) and that version's changelog section as its text. A failing macOS build doesn't stop the release: it then comes without the `.dmg` and its notes say so. Windows, Linux and Android must build. Any other push only builds; the packages are under *Artifacts* with the run.

## Translations

The interface texts are English in the code; translations are GNU gettext `.po` files in `locale/` (one per language: `nl.po`, `de.po`, `fr.po`, `es.po`, `it.po`, `pt.po`, `pl.po`, `ru.po`, `tr.po`, `zh.po`), readable with any PO editor (Poedit, Weblate, Lokalize) or a text editor.
The app reads the `.po` files as they are: there is no compile step.

```
npm run i18n             # collect the texts, update locale/multizilla.pot and every .po
npm run i18n -- --check  # the same, and fail when a translation is missing
```

- In Svelte and TypeScript, a visible text goes through `t("…")`, or `label("…")` for menu items (`&` marks the access key, as in the Python version).
  Values go in with `{name}`: `t("Reply to {name}", { name })`.
- A text that sits in a list or a map and only goes through `t()` later is marked with `/* i18n */ "…"` so the tool finds it.
- Texts from Rust that the interface shows (connection states) are written as `tr!("…")`; the interface translates them.
- Translations no longer used stay in the `.po` as `#~` lines and come back when the text does.
- Messages always say what went wrong or what isn't possible, and where: "Editing a message is not possible on IRC.", never "Not possible." or "Failed.".
  In Rust, an action a network can't do is `actions::not_possible(net, op)`, and one that needs an open chat is `actions::needs_chat(op)`.
  Both travel as JSON (`{"text", "vars"}`); `errText(e)` in `src/lib/actions.ts` translates the sentence and puts in the action's name from `NAMES` there.
  A new method, `act` operation or command gets a name in `NAMES`. Show caught errors with `errText(e)` (or `store.error`), not `String(e)`.

A new language: copy `locale/multizilla.pot` to `locale/<code>.po`, fill it in, and add the code to `catalogs` and `languages` in `src/lib/i18n.svelte.ts`.

## Code layout

| File | Contents |
|---|---|
| `src-tauri/src/lib.rs` | the app: state, the commands the interface calls (`act` for everything beyond text; `tg_*` for Telegram's login and accounts, `irc_start`, `irc_stop`), tray icon; every chat goes to its plugin |
| `src-tauri/src/media.rs` | the local video stream, geocoding, file helpers |
| `plugins/telegram/src/telegram.rs` | Telegram through TDLib, a plugin program (`multizilla-telegram`) for every account at once: login, accounts, chat list, messages, files; turns TDLib updates into events for the interface |
| `plugins/telegram/src/more.rs` | Telegram beyond text: files, voice, polls, search, groups, profile, privacy, stickers, stories, … |
| `plugins/telegram/src/main.rs`, `host.rs` | the plugin's side of the protocol: MultiZilla's questions to the right account, its events and settings back (`ui`, `config`) |
| `plugins/irc/src/irc.rs` | IRC, a plugin program (`multizilla-irc`); its servers come with `start` from `irc_servers` in the settings (saved in `plugin-data/irc/config.json`): one connection per server (TLS with rustls, SASL PLAIN), reconnects, channels and queries as chats, member lists and topics |
| `plugins/matrix/src/matrix.rs` | Matrix, a plugin program (`multizilla-matrix`): the client-server API with reqwest (login once, session in plugin-data/matrix), /sync long-polling, rooms and direct chats, history, send/edit/redact/react, read receipts; no end-to-end encryption |
| `src-tauri/src/plugins.rs` | Plugins (no plugin is known by name: what is next to multizilla.exe is MultiZilla's own): more networks as separate programs that talk JSON lines over stdin/stdout (protocol: [plugins/README.md](plugins/README.md), example: `plugins/echo`); keeps their chats, session history and unread counts; opens a plugin's web window (`webview`); feature plugins (`"type": "feature"`) get their commands and the new messages (`command`, `to_watchers`) |
| `src-tauri/src/process.rs` | ends a plugin program and what it started (on Windows without `taskkill`, which can't start while Windows shuts down); whether Windows is shutting down |
| `plugins/signal/src/signal.rs` | Signal, a plugin program (`multizilla-signal`) in a cargo workspace of its own: linked to the phone as a device with presage (a QR code through `login` events), the store (keys, contacts, groups, messages) in plugin-data/signal; people and groups as chats, history, send/edit/delete/react with formatting and mentions, attachments. One thread with a LocalSet: presage's stream is not `Send` |
| `tools/own-plugins.mjs` | MultiZilla's own plugins as the repository has them (every `plugins/*` with `plugin.json` and `Cargo.toml`), for the build scripts and `i18n.mjs`; and `protoc` for the workspaces that need it |
| `plugins/discord/src/discord.rs` | Discord, a program of its own (`multizilla-discord`): through the real web app in a hidden window that MultiZilla opens for it; talks to `agent.js` and turns its reports into chats and messages (`full_model`) |
| `plugins/discord/src/more.rs` | Discord beyond text: files, voice, polls, search, servers, profile, … |
| `plugins/discord/src/native.rs` | *Connect directly* (experimental): Discord's gateway and REST API straight from the plugin, reported in the agent's form; the window is then only for logging in, a captcha or a call |
| `plugins/discord/agent.js` | runs inside discord.com: finds Discord's own modules (token, REST, dispatcher), reports events and carries out commands |
| `crates/mz-core/` | shared by MultiZilla and the plugin programs: `model.rs` (chats, messages, media as the interface sees them), `format.rs` (Telegram entities and Discord markdown → safe HTML), `actions.rs`, `voice.rs` (WebM → Ogg/Opus), `tr!`; with feature `plugin`, `plugin.rs`: stdin/stdout and the stderr log of a plugin program |
| `crates/tauri-runtime-servo/` | experimental Tauri runtime on the Servo engine (Windows; chosen with the setting `engine`, see [servo.md](servo.md)) |
| `crates/servo-script/` | Servo's `servo-script` 0.9.0 with two fixes, used through `[patch.crates-io]` (see its `MULTIZILLA.md`) |
| `plugins/Cargo.toml` | one cargo workspace for the plugin programs (one Cargo.lock) |
| `tools/build-plugins.mjs` | builds the plugin programs into `build/plugins` (`npm run plugins`; Tauri runs it before every build), which the installer and `tools\build.bat` put in `plugins` next to `multizilla.exe` |
| `src-tauri/src/crash.rs` | the crash guard: `multizilla.exe` runs itself once more as the app (`--supervised`), starts it again after a crash (at most three times in ten minutes), keeps its stderr in `crash-stderr.log` and the crash in `crash.json`, which the next start shows; panics go to the log |
| `src-tauri/src/themes.rs` | themes: folders with a `theme.json` (colours on top of a built-in scheme, an optional style sheet), checked before the interface gets them ([themes.md](themes.md)) |
| `src-tauri/src/notify.rs` | notifications: Windows toasts with the sender's photo, or MultiZilla's own popup window (`src/Notify.svelte`) |
| `src-tauri/src/config.rs` | settings folder and the settings, which only MultiZilla writes: one map in memory (and for the interface), on disk `config.json` for MultiZilla's own (`networks`, …) and `plugin-data/<id>/config.json` per plugin (its `plugins.<id>` block, and its own keys: Telegram's accounts, IRC's servers; `PLUGIN_KEYS`). The Telegram plugin gets its part with `start` |
| `src-tauri/capabilities/` | what each window may call: the main window the app commands, the notification popup only `notify_done`; a plugin window gets only `plugin_webview_event`, added at runtime in `plugins.rs` |
| `src/App.svelte` | the window: layout, keyboard shortcuts, divider |
| `src/lib/store.svelte.ts` | all interface state, and the handlers for the backend's events |
| `src/lib/api.ts` | types and one function per backend command |
| `src/lib/i18n.svelte.ts` | language choice and reading the `.po` files |
| `src/lib/commands.ts`, `cmdparse.ts` | the /commands and their arguments (times, polls, coordinates, keywords) |
| `src/lib/contacts.ts`, `emoticons.ts`, `save.ts`, `demo.ts` | Google Contacts, emesene emoticons, saving a conversation, demo mode |
| `src/components/` | menu bar, sidebar, header, member list, message list, input line, tabs, status bar, viewer, mini player, question popup, message bar above the input line, and the panels (preferences, search, shared media, picker, topics, stories, …) |
| `public/` | emesene emoticons and Leaflet (the friends map) |
| `tools/i18n.mjs` | collecting texts for translation |

A few things you won't immediately see from the code:

- **Chat keys.** Every chat is `tg:<id>`, `dc:<id>` or `irc:<server>/<target>`, and ids are strings: Discord ids have 19 digits, more than a JavaScript number holds. For IRC, `<server>` is the server's name made lowercase with dashes (`libera-chat`) and `<target>` a `#channel` or a nick.
- **Events.** The backend pushes changes with Tauri events (`chats`, `message`, `message-edit`, `net-state`, `irc-info`, …); the interface only asks for things with commands. Chat list changes are sent in batches every 250 ms.
- **Telegram.** A plugin program with the full model and a network per account (`"multi_net": true`): `tg`, `tg-2`, … all belong to the one program, which gets chat keys whole. It sends the interface's own events (`chats`, `tg-auth`, …) as `ui` lines that MultiZilla passes on, and its settings (`accounts`, `tg_nets`, …; never the API key) as `config` lines that MultiZilla writes into `plugin-data/tg/config.json`. TDLib's databases stay in the settings folder (`tdlib/`, `tdlib-<account>/`). When the plugin crashes, MultiZilla starts it again (three times in ten minutes at most); the rest of MultiZilla keeps running. See [plugins/telegram.md](plugins/telegram.md).
- **TDLib.** One thread reads all TDLib updates and passes them to the client they belong to. While you add an account, a second client logs in next to the first; afterwards its folder is renamed after the account.
- **Discord window.** The window belongs to the Discord plugin (`plugin-dc`): it gets the saved token and the agent before discord.com's own code runs, and closing it only hides it. Of everything in the app, the discord.com page may only call `plugin_webview_event`, which MultiZilla passes to the plugin that owns the window. The token and pinned chats live in `plugin-data\dc` in the settings folder.
- **More Discord accounts.** One more account is one more account of the plugin (`plugin_add_account "dc"`, as `matrix-2`): `dc-2`, `dc-3`, … each run the Discord program once more, with their own `plugin-data\dc-2` (token, settings), chat keys `dc-2:<channel id>` and window `plugin-dc-2`. That window has a browser profile of its own (`plugin-data\dc-2\webview`, `data_directory`), so discord.com doesn't log it in as the first account; on Android and macOS the profile is shared. The plugin learns which account it is from `net` in `start`. `dc_start`, `dc_logout` and `dc_show` take that `net`; one more account only starts by itself once it has a token. In the interface `isDc()` and `store.dcNets()` stand for every Discord account, as `isTg()` and `tgNets()` do for Telegram.
- **Discord directly.** With *Connect directly* (Preferences › Discord; `settings.direct` in `plugin-data/dc/config.json`) the plugin logs in through the window as usual, then closes it and connects itself (`native.rs`): the gateway (`wss://gateway.discord.gg`, JSON, resumed after a dropped connection) and the REST API. It sends the client properties the web app sent (`X-Super-Properties`, which the agent picks up at the login and the plugin keeps in `plugin-data\dc\super_properties`), so it looks like the web app. Its reports have the agent's form, so `discord.rs` and `more.rs` serve both. The window can still open for a captcha or a call; its agent then only passes on the token.
- **Files.** Downloaded files are shown through Tauri's asset protocol, limited to MultiZilla's own folders.
- **IRC.** A small client of our own on tokio and rustls (the plugin program `plugins/irc`), not a crate with its own TLS stack. The servers are `irc_servers` in the settings, saved as `servers` in `plugin-data/irc/config.json`:
  `[{"name": "Libera", "host": "irc.libera.chat", "port": 6697, "tls": true, "nick": "me", "realname": "", "password": "", "channels": ["#multizilla"]}]`.
  `host` may hold several hosts separated by commas; after a failure the next one is tried.
  IRC starts at launch when `networks` lists `irc` (ticked in the wizard, or added by *Save and connect* in Preferences) and there are servers. A quiet connection gets a `PING`; no answer and it reconnects. Each start has a generation number, so a connection of an older start stops by itself.
  Lines are read as bytes: UTF-8, otherwise Windows-1252. Outgoing text is cut at a space to fit 510 bytes minus our own `nick!user@host` (learnt from our JOIN), and goes through a queue (5 lines at once, then one per 2 s; registration and `PONG` go first). `CAP LS 302` asks for `message-tags`, `server-time`, `multi-prefix`, `away-notify` and `sasl` as far as offered; 005 ISUPPORT (`PREFIX`, `CHANTYPES`, `CASEMAPPING`, `CHANMODES`, `MONITOR`) is used for the member list, modes and chat keys (folded with the server's casemapping).
  `/notify` (MultiZilla's `notify_online`) reaches the plugin as `irc_notify` in its config at start and in a `config` message when it changes; the plugin watches those nicks and the people you have a private chat with, with `MONITOR` or else `ISON` every minute, and reports `online` in the `chat` event.
  An unknown /command in an IRC chat goes to the plugin (`act` `command`): `/away`, `/ctcp`, `/notice`, `/mode`, `/bans` there, anything else to the server as a raw line. CTCP `VERSION`, `PING`, `TIME` and `CLIENTINFO` get an answer, at most one every 2 seconds.
- **irc:// links.** `links.rs`: a link among the arguments (a start from the link, or a second start, which the single instance passes on as `open-link`) opens that channel or person (`openLink` in the store; `irclink.ts` reads the link); a server you don't have yet opens *Add an account*, filled in. On Windows the NSIS installer asks once whether MultiZilla should open such links (`src-tauri/nsis/hooks.nsh`, HKCU\Software\Classes\irc and \ircs), and *Preferences › IRC* switches it with `reg.exe`. Linux and macOS don't register MultiZilla for them yet.
- **Video stream.** A small HTTP server on 127.0.0.1 in MultiZilla serves Telegram videos with Range support and asks the Telegram plugin (`act` `ensure_range`) for each part just before the player needs it.
- **Voice messages.** The WebView records WebM/Opus; `voice.rs` in `crates/mz-core` rewraps the Opus packets as Ogg (no re-encoding), which Telegram and Discord need for voice messages.
- **Plugins are plug and play.** The interface knows Telegram, Discord and IRC; every other network is whatever its `plugin.json` says. *Add an account* builds a plugin's form from `settings` and `login`, *Join a group or channel* and `/join` read `rooms`, and a QR code comes with the `login` event. A new network is a new folder in `plugins/` (see [plugins/README.md](plugins/README.md)), with no change to MultiZilla.
- **Demo mode.** `--demo` (or `npm run tauri dev -- -- --demo`) skips the networks; the interface fills itself from `src/lib/demo.ts`. On Android: `adb shell am start -n org.itsafeature.MultiZilla/.MainActivity --ez demo true` (after `adb shell am force-stop org.itsafeature.MultiZilla`). It has Telegram, Discord, IRC and Matrix chats.
