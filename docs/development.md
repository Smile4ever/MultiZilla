# Developing MultiZilla

For people working on MultiZilla itself: building, tests, translations and the layout of the code.
Installing and using it is covered in the [README](../README.md); what still has to be ported from the Python version is in [migration.md](migration.md).

MultiZilla is a [Tauri 2](https://tauri.app) app: a Rust backend (`src-tauri/`) and a Svelte 5 interface (`src/`) in the system WebView.

## What you need

- **Rust** (stable) via <https://rustup.rs>.
- **Node.js** 20 or newer, with npm.
- **Windows:** the *Visual Studio Build Tools* with "Desktop development with C++" (MSVC and the Windows SDK). WebView2 comes with Windows 10 and 11.
- **macOS:** the Xcode command line tools (`xcode-select --install`).
- **Linux (Debian/Ubuntu):**
  ```
  sudo apt install build-essential curl file libssl-dev libwebkit2gtk-4.1-dev libxdo-dev libayatana-appindicator3-dev librsvg2-dev libc++-dev libc++abi-dev
  ```

TDLib, Telegram's library, is downloaded as a prebuilt static library while building (`tdlib-rs`, feature `download-tdlib`) and linked into the program.
Without internet access during the build, download the matching TDLib build from the [tdlib-rs releases](https://github.com/FedericoBruzzone/tdlib-rs/releases) yourself, unpack it and build with:

```
LOCAL_TDLIB_PATH=/path/to/tdlib cargo build --no-default-features --features tdlib-local
```

## Running from source

```
npm install --legacy-peer-deps
npm run tauri dev        # starts Vite and the app; changes in src/ reload at once
```

`--legacy-peer-deps` works around a peer-dependency bug in npm; the `.npmrc` in this folder sets it for good.
On Windows, `tools\dev.bat` does the same, and `tools\build.bat` makes the installers.
The first build takes a while (TDLib and the Tauri crates); after that a change in Rust rebuilds in seconds.

The app uses the real settings folder (see the README). To try things without touching your own accounts, use another user or point `HOME`/`APPDATA` elsewhere.

## Building

```
npm run tauri build
```

The packages end up in `src-tauri/target/release/bundle/`:

- Windows: `msi/` and `nsis/` (a per-user setup without admin rights);
- macOS: `macos/MultiZilla.app` and `dmg/`;
- Linux: `appimage/`, `deb/` and `rpm/`.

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

## Translations

The interface texts are English in the code; translations are GNU gettext `.po` files in `locale/` (`nl.po` for Dutch), readable with any PO editor (Poedit, Weblate, Lokalize) or a text editor.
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

A new language: copy `locale/multizilla.pot` to `locale/<code>.po`, fill it in, and add the code to `catalogs` and `languages` in `src/lib/i18n.svelte.ts`.

## Code layout

| File | Contents |
|---|---|
| `src-tauri/src/lib.rs` | the app: state, the commands the interface calls, plugins |
| `src-tauri/src/telegram.rs` | Telegram through TDLib: login, accounts, chat list, messages, files; turns TDLib updates into events for the interface |
| `src-tauri/src/discord.rs` | Discord through the real web app in a hidden window: talks to `discord_agent.js` and turns its reports into chats and messages |
| `src-tauri/src/discord_agent.js` | runs inside discord.com: finds Discord's own modules (token, REST, dispatcher), reports events and carries out commands |
| `src-tauri/src/format.rs` | Telegram entities and Discord markdown → safe HTML |
| `src-tauri/src/model.rs` | chats, messages, media as the interface sees them |
| `src-tauri/src/config.rs` | settings folder, `config.json`, `telegram.config`, `discord.token`, pinned Discord chats |
| `src-tauri/capabilities/` | what each window may call: the main window the app commands, discord.com only `dc_event` |
| `src/App.svelte` | the window: layout, keyboard shortcuts, divider |
| `src/lib/store.svelte.ts` | all interface state, and the handlers for the backend's events |
| `src/lib/api.ts` | types and one function per backend command |
| `src/lib/i18n.svelte.ts` | language choice and reading the `.po` files |
| `src/components/` | menu bar, sidebar, header, message list, input line, tabs, status bar, preferences, Telegram login, wizard, open chat |
| `public/` | emesene emoticons and Leaflet, for features still to be ported |
| `tools/i18n.mjs` | collecting texts for translation |

A few things you won't immediately see from the code:

- **Chat keys.** Every chat is `tg:<id>` or `dc:<id>`, and ids are strings: Discord ids have 19 digits, more than a JavaScript number holds.
- **Events.** The backend pushes changes with Tauri events (`chats`, `message`, `message-edit`, `net-state`, …); the interface only asks for things with commands. Chat list changes are sent in batches every 250 ms.
- **TDLib.** One thread reads all TDLib updates and passes them to the client they belong to. While you add an account, a second client logs in next to the first; afterwards its folder is renamed after the account.
- **Discord window.** The window gets the saved token and the agent before discord.com's own code runs. Closing it only hides it. Of everything in the app, the discord.com page may only call `dc_event` (see `capabilities/discord.json`), and that command checks it really comes from that window.
- **Files.** Downloaded files are shown through Tauri's asset protocol, limited to MultiZilla's own folders.
