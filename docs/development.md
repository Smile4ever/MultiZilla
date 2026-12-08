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

TDLib, Telegram's library, is downloaded as a prebuilt static library while building (`tdlib-rs`, feature `download-tdlib`) and linked into the program.
Without internet access during the build, download the matching TDLib build from the [tdlib-rs releases](https://github.com/FedericoBruzzone/tdlib-rs/releases) yourself, unpack it and build with:

```
LOCAL_TDLIB_PATH=/path/to/tdlib cargo build --no-default-features --features tdlib-local,tdlib-static
```

## Running from source

```
npm install --legacy-peer-deps
npm run tauri dev        # starts Vite and the app; changes in src/ reload at once
```

`--legacy-peer-deps` works around a peer-dependency bug in npm; the `.npmrc` in this folder sets it for good.
On Windows, `tools\build.bat dev` does the same; see below for the other two ways of `tools\build.bat`.
The first build takes a while (TDLib and the Tauri crates); after that a change in Rust rebuilds in seconds.

Working in a Dropbox folder? Then Dropbox should skip `node_modules`, `dist` and `src-tauri\target` (gigabytes, and it locks files while the build writes them). `tools\build.bat` marks them as ignored; by hand: `Set-Content -Path src-tauri\target -Stream com.dropbox.ignored -Value 1` in PowerShell. Vite keeps its cache in the temp folder for the same reason, and on Windows `tools\build.bat` puts the Rust build folder in `%LOCALAPPDATA%\MultiZilla-build` (the installers end up in its `release\bundle`): even ignored, files in Dropbox got locked mid-build. Vite overwrites `dist` instead of emptying it, for the same reason, and removes the files of earlier builds from `dist/assets` afterwards: Tauri puts all of `dist` into the program.

The app uses the real settings folder (see the README). To try things without touching your own accounts, use another user or point `HOME`/`APPDATA` elsewhere.

## Building

```
npm run tauri build
```

On Windows, `tools\build.bat` has three ways:

- `tools\build.bat` (nothing after it): a quick build of your own copy, to test a change. No installer; profile `quick` (libraries optimised once, MultiZilla itself incremental, no LTO), TDLib as `tdjson.dll` next to the program instead of linked in, and Rust's own linker `rust-lld` (Microsoft's `link.exe` only when `rust-lld` is missing or itself fails to link; switching linkers rebuilds every build script and its libraries, so a compile error never triggers it). It replaces `%LOCALAPPDATA%\MultiZilla\multizilla.exe`, closes the running MultiZilla and starts the new one. The first run compiles the libraries (about 12 minutes); after that a change takes a minute or two. Log: `tools\build.log`.
- `tools\build.bat release`: runs the checks, tests and translation check, then makes the installers (static TDLib, thin LTO).
- `tools\build.bat dev`: Vite and the app from source; changes in `src\` show at once.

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

A package only works on the kind of system it was built on (build on Windows for Windows, on a Mac for macOS).
Without a code signing certificate, Windows SmartScreen shows "Unknown publisher" the first time (*More info › Run anyway*), and macOS asks you to allow the app in *System Settings › Privacy & Security*.

The icons in `src-tauri/icons/` are made from one picture with `npx tauri icon picture.png`.

## Tests and checks

```
npm test                                 # frontend tests (Vitest)
npm run check                            # Svelte and TypeScript (svelte-check)
cd src-tauri && cargo test               # backend tests
cd src-tauri && cargo clippy             # Rust lints
npm run i18n -- --check                  # every text translated
```

CI (`.github/workflows/ci.yml`) runs all of these on every push, and builds the app on Windows, macOS and Linux. The packages are under *Artifacts* with the run.

### Releasing

CI makes a GitHub release by itself. To release:

1. Raise the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` (CI refuses when they differ).
2. In `CHANGELOG.md`, change the heading `## 0.5.0 (not released yet)` into `## 0.5.0 (2027-01-15)`.
3. Get it onto `main` and push.

When the version is higher than the newest `v*` tag and the changelog no longer says *not released yet*, a push to `main` builds on all three systems and creates the release `v0.5.0` with every package and that version's changelog section as its text. Any other push only builds; the packages are under *Artifacts* with the run.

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
| `src-tauri/src/lib.rs` | the app: state, the commands the interface calls (`act` for everything beyond text; `irc_start`, `irc_stop`), tray icon, plugins |
| `src-tauri/src/telegram_more.rs`, `discord_more.rs` | everything beyond text: files, voice, polls, search, groups, profile, privacy, stickers, stories, … |
| `src-tauri/src/media.rs` | voice recordings (WebM → Ogg/Opus, waveforms), the local video stream, geocoding, file helpers |
| `src-tauri/src/telegram.rs` | Telegram through TDLib: login, accounts, chat list, messages, files; turns TDLib updates into events for the interface |
| `src-tauri/src/discord.rs` | Discord through the real web app in a hidden window: talks to `discord_agent.js` and turns its reports into chats and messages |
| `src-tauri/src/discord_agent.js` | runs inside discord.com: finds Discord's own modules (token, REST, dispatcher), reports events and carries out commands |
| `src-tauri/src/irc.rs` | IRC as a built-in plugin (same JSON protocol as plugin programs, over channels): one connection per server (TLS with rustls, SASL PLAIN), reconnects, channels and queries as chats, member lists and topics |
| `src-tauri/src/matrix.rs` | Matrix as a built-in plugin: the client-server API with reqwest (login once, session in plugin-data/matrix), /sync long-polling, rooms and direct chats, history, send/edit/redact/react, read receipts; no end-to-end encryption |
| `src-tauri/src/plugins.rs` | Plugins: more networks as separate programs that talk JSON lines over stdin/stdout (protocol: [plugins.md](plugins.md), example: `plugins/echo`), and built-in ones (IRC) over channels; keeps their chats, session history and unread counts |
| `src-tauri/src/notify.rs` | notifications: Windows toasts with the sender's photo, or MultiZilla's own popup window (`src/Notify.svelte`) |
| `src-tauri/src/format.rs` | Telegram entities and Discord markdown → safe HTML |
| `src-tauri/src/model.rs` | chats, messages, media as the interface sees them |
| `src-tauri/src/config.rs` | settings folder, `config.json` (with `networks` and `irc_servers`), `telegram.config`, `discord.token`, pinned Discord chats |
| `src-tauri/capabilities/` | what each window may call: the main window the app commands, discord.com only `dc_event`, the notification popup only `notify_done` |
| `src/App.svelte` | the window: layout, keyboard shortcuts, divider |
| `src/lib/store.svelte.ts` | all interface state, and the handlers for the backend's events |
| `src/lib/api.ts` | types and one function per backend command |
| `src/lib/i18n.svelte.ts` | language choice and reading the `.po` files |
| `src/lib/commands.ts`, `cmdparse.ts` | the /commands and their arguments (times, polls, coordinates, keywords) |
| `src/lib/contacts.ts`, `emoticons.ts`, `save.ts`, `demo.ts` | Google Contacts, emesene emoticons, saving a conversation, demo mode |
| `src/components/` | menu bar, sidebar, header, member list, message list, input line, tabs, status bar, viewer, mini player, question bar, and the panels (preferences, search, shared media, picker, topics, stories, …) |
| `public/` | emesene emoticons and Leaflet (the friends map) |
| `tools/i18n.mjs` | collecting texts for translation |

A few things you won't immediately see from the code:

- **Chat keys.** Every chat is `tg:<id>`, `dc:<id>` or `irc:<server>/<target>`, and ids are strings: Discord ids have 19 digits, more than a JavaScript number holds. For IRC, `<server>` is the server's name made lowercase with dashes (`libera-chat`) and `<target>` a `#channel` or a nick.
- **Events.** The backend pushes changes with Tauri events (`chats`, `message`, `message-edit`, `net-state`, `irc-info`, …); the interface only asks for things with commands. Chat list changes are sent in batches every 250 ms.
- **TDLib.** One thread reads all TDLib updates and passes them to the client they belong to. While you add an account, a second client logs in next to the first; afterwards its folder is renamed after the account.
- **Discord window.** The window gets the saved token and the agent before discord.com's own code runs. Closing it only hides it. Of everything in the app, the discord.com page may only call `dc_event` (see `capabilities/discord.json`), and that command checks it really comes from that window.
- **Files.** Downloaded files are shown through Tauri's asset protocol, limited to MultiZilla's own folders.
- **IRC.** A small client of our own on tokio and rustls (already there for the other networks), not a crate with its own TLS stack. The servers are `irc_servers` in `config.json`:
  `[{"name": "Libera", "host": "irc.libera.chat", "port": 6697, "tls": true, "nick": "me", "password": "", "channels": ["#multizilla"]}]`.
  IRC starts at launch when `networks` lists `irc` (ticked in the wizard, or added by *Save and connect* in Preferences) and there are servers. A quiet connection gets a `PING`; no answer and it reconnects. Outgoing lines are cut at 400 bytes to stay under IRC's 512. Each start has a generation number, so a connection of an older start stops by itself. CTCP `VERSION` gets an answer, other CTCP is ignored.
- **Video stream.** A small HTTP server on 127.0.0.1 serves Telegram videos with Range support and asks TDLib for each part just before the player needs it.
- **Voice messages.** The WebView records WebM/Opus; `media.rs` rewraps the Opus packets as Ogg (no re-encoding), which Telegram and Discord need for voice messages.
- **Demo mode.** `--demo` (or `npm run tauri dev -- -- --demo`) skips the networks; the interface fills itself from `src/lib/demo.ts`. It has Telegram and Discord chats, no IRC.
