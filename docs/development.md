# Developing MultiZilla

For people working on MultiZilla itself: tests, translations, screenshots, building packages and the layout of the code.
Installing and using it is covered in the [README](../README.md).

## Running from source

```
pip install -r requirements.txt
python -m multizilla              # with a console: you see the error messages
python -m multizilla --demo       # made-up chats, no account or connection
python -m multizilla --lang en    # a different language just this once
```

The demo uses its own folders (the app is then called `MultiZilla-demo`) and saves no settings, so it doesn't touch your real account or settings.

On Windows the message window needs the Edge WebView2 runtime, which comes with Windows 10 and 11. If you start Python via the Python Install Manager's launcher (`bin\python.exe`), `webout.setup_webview_env()` finds `WebView2Loader.dll` itself.

## Tests

```
python -m unittest discover -s tests -t . -v
python tools/translations.py check     # translations up to date (also runs in CI)
```

The tests in `tests/` cover the parts without a window: parsing commands, exporting, media sizes, the video stream, and so on.

## Translations

Translations use GNU gettext. They live in `multizilla/locale/<language>/LC_MESSAGES/multizilla.po` and can be edited with any PO editor (Poedit, Weblate, Lokalize) or a text editor.

```
python tools/translations.py extract    # texts from the code -> multizilla/locale/multizilla.pot
python tools/translations.py update     # put new texts into every .po
python tools/translations.py compile    # .po -> .mo (what the program reads)
python tools/translations.py new de     # start a new translation (here: German)
```

A new language also needs a line in `LANGUAGES` in `multizilla/i18n.py`. If the language isn't in `_REGION` in the same file, add it there too: that way the standard Windows dialogs get the same language.

In the code, every visible text is English and wrapped in `_("...")`, or in `ngettext(...)` if it contains a count. The rules are at the top of `i18n.py`. Commit the compiled `.mo` file as well.

## Screenshots

The pictures in `docs/screenshots/` come from demo mode, so they show made-up chats:

```
python tools/screenshots.py                 # all scenes, English interface
python tools/screenshots.py chat viewer     # only these scenes
python tools/screenshots.py --lang nl       # Dutch interface
```

Each scene runs in its own MultiZilla process, and the windows briefly appear on screen.
- Leave the mouse alone during the `hover` scene: it moves the mouse itself.
- The `map` scene needs internet for the map tiles.
- The standard Windows dialogs (Yes/No, open file) follow the chosen language as well; see `i18n._system_dialogs`.

Add new scenes to `SCENES` in `tools/screenshots.py`. A dialog goes in `DIALOGS`; for those, only the dialog itself is captured.

## Building a standalone program

Build with PyInstaller (result in the `dist/` folder), on the system you are building for:

```
pip install pyinstaller
pyinstaller --noconfirm packaging/multizilla.spec
```

On macOS that gives `MultiZilla.app`. On Linux you can put `packaging/multizilla.desktop` in `~/.local/share/applications` for a menu entry.
The package contains no keys or sessions: those always live in the user's settings folder.

### Installers

**Windows (NSIS).** Install [NSIS](https://nsis.sourceforge.io) and run this after PyInstaller:

```
makensis /DVERSION=0.3 packaging\windows\multizilla.nsi
```

That gives `dist\MultiZilla-0.3-setup.exe`.
- It installs per user, without admin rights, in `%LOCALAPPDATA%\Programs\MultiZilla`.
- It adds a Start menu shortcut and an entry under *Apps* for uninstalling.
- When uninstalling, you can choose whether your settings and login should go too.

Without a code signing certificate, Windows SmartScreen shows "Unknown publisher" the first time (*More info › Run anyway*).

**macOS (DMG).** On a Mac, after PyInstaller:

```
sh packaging/macos/make_dmg.sh
```

That gives `dist/MultiZilla-0.3-macOS.dmg`. Without signing, macOS blocks the app the first time. The user then opens it via *System Settings › Privacy & Security › Open Anyway*.

Signing needs an Apple Developer account (99 dollars a year):
1. Create a "Developer ID Application" certificate.
2. Create a profile with `xcrun notarytool store-credentials`.
3. Set `MACOS_SIGN_IDENTITY` and `MACOS_NOTARY_PROFILE`. The script then signs and notarises by itself.

A package only works on the kind of Mac it was built on (Apple Silicon or Intel).

**Linux (Flatpak).** With `flatpak-builder`:

```
flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50
flatpak-builder --user --install --force-clean build-flatpak packaging/flatpak/org.itsafeature.MultiZilla.yml
flatpak run org.itsafeature.MultiZilla
```

The first time takes long, because wxPython is compiled.
In the Flatpak, settings live in `~/.var/app/org.itsafeature.MultiZilla/config/MultiZilla`. MultiZilla may only use the Downloads, Documents, Pictures, Videos and Music folders.

For Flathub itself the manifest still needs changes. Builds there may not use the network, so all Python packages must be listed as sources in the manifest (with `flatpak-pip-generator`).

### CI

On every push to GitHub, `.github/workflows/ci.yml` runs the tests and builds:
- the setup.exe;
- the .dmg;
- a .tar.gz for Linux;
- the .flatpak.

You find them with the run under *Artifacts*.

## Code layout

| File | Contents |
|---|---|
| `multizilla/ui.py` | main window: construction, menus, preferences, quitting, `main()` |
| `multizilla/frame_*.py` | the rest of the main window, by topic: `backend` (events), `tabs`, `look` (schemes, drawing), `sidebar`, `input`, `messages`, `media`, `search` (searching, saving), `notify` (notifications, system tray), `contacts` (map), `commands` |
| `multizilla/webout.py` | the message window and the header: one web page in a WebView (Edge WebView2 on Windows), with the hover bar; also prepares the web engine (`setup_webview_env`) |
| `multizilla/render.py` | HTML for the message window, the header and shared media; colour schemes |
| `multizilla/viewer.py` | viewer for photos, videos and PDFs, with progress while downloading |
| `multizilla/streamer.py` | local HTTP server that lets a video play while it is still downloading |
| `multizilla/mapview.py` | friends map (Leaflet and OpenStreetMap in a WebView) |
| `multizilla/widgets.py` | tab bar, chat lists and other parts of the main window |
| `multizilla/splitter.py`, `tray.py` | the divider between the panels, the system tray icon |
| `multizilla/backend_tg.py` | Telegram via Telethon, in its own asyncio thread |
| `multizilla/backend_tg_more.py` | more Telegram features: muting, polls, groups, privacy, stickers, threads, stories |
| `multizilla/frame_more.py`, `frame_groups.py`, `frame_extras.py` | their interface (commands, menus, thread tabs, recording, chat folders, accounts) |
| `multizilla/frame_watch.py` | keywords (`/stalk`) and notifying when someone comes online (`/notify`) |
| `multizilla/cmdparse.py` | parsing command arguments (times, polls, coordinates) |
| `multizilla/backend_demo.py` | offline demo with the same interface as `backend_tg` |
| `multizilla/backend_multi.py` | Telegram and Discord side by side: passes each call to the network of the chat (`networks.py`: Discord ids have 17+ digits) |
| `multizilla/backend_dcweb.py`, `web/discord_agent.js`, `dcformat.py` | Discord through the real Discord web app in a hidden WebView: a JS agent talks to Discord's REST API and FluxDispatcher and reports back; the backend turns that into chats and messages. `dcformat.py` is Discord markdown → HTML |
| `multizilla/mediautil.py` | thumbnails, media sizes, waveforms, emoji, audio player |
| `multizilla/avatars.py` | round profile photos and initials (sidebar, header, notifications) |
| `multizilla/model.py`, `config.py`, `dialogs.py`, `dialogs_more.py` | data model, settings, dialogs |
| `multizilla/wizard.py` | setup wizard |
| `multizilla/export.py` | conversation as a text file |
| `multizilla/osutil.py` | differences between Windows, macOS and Linux (folders, fonts, opening files) |
| `multizilla/inputctrl.py`, `spellcheck.py` | input field and spell checking for Windows |
| `multizilla/inputctrl_portable.py`, `spelling.py` | input field for macOS and Linux, spell checking per system |
| `multizilla/applog.py` | log file and error handling |
| `multizilla/i18n.py`, `multizilla/locale/` | language choice and translations (gettext) |
| `tools/translations.py` | updating and compiling translations |
| `tools/screenshots.py` | screenshots for the documentation |
| `tests/` | tests |
| `packaging/` | PyInstaller recipe, Linux menu entry, macOS icon; `windows/` (NSIS), `macos/` (DMG, signing), `flatpak/` |

A few things you won't immediately see from the code:

- **Message window.** The page is a fixed HTML/JS shell. Python passes new content with `setContent(...)`, and the page sends events back via `window.mz.postMessage`.
  A watchdog recreates the WebView if the page stops responding, and puts you back at the same place.
- **Web engine.** Each process gets its own data folder for the web engine (`%LOCALAPPDATA%\MultiZilla\webview\<pid>`). That way two MultiZillas, or the demo and a test, don't get in each other's way.
- **Images.** They are made at screen pixels and shown at CSS pixels, so they stay sharp on high-DPI screens.
- **Backend and interface.** The backend runs in its own thread. Everything going to the interface goes through `wx.CallAfter` (`_ui(...)` in `backend_tg.py`).
