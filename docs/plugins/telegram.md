# The Telegram plugin

Telegram is a plugin program like Discord, IRC and Matrix: `multizilla-telegram`, in
`plugins\telegram` next to `multizilla.exe`, with its source in
[`plugins/telegram`](../../plugins/telegram). It talks to Telegram through TDLib, Telegram's own
library, via [`tdlib-rs`](https://crates.io/crates/tdlib-rs). MultiZilla itself does not
contain TDLib.

## One program for every account

One `multizilla-telegram` serves every Telegram account at the same time
(`"multi_net": true` in its `plugin.json`). Each account is a network of its own: `tg` for
the first, then `tg-2`, `tg-3`, … Chat keys reach the plugin whole (`tg-2:123`), and an
`act` without a chat names the network. The protocol is that of [README.md](README.md),
plus the privileges of MultiZilla's own plugins described there: `full_model`, `multi_net`,
`ui` events (such as `tg-auth` for the login screen) and `config` events.

| File | What it does |
|---|---|
| `src/main.rs` | the plugin protocol: MultiZilla's questions to the right account |
| `src/host.rs` | events for the interface, the settings, where TDLib keeps its data |
| `src/telegram.rs` | login, accounts, chat list, messages, files; TDLib updates as events |
| `src/more.rs` | everything beyond text: files, voice, polls, search, groups, profile, privacy, stickers, stories |

## Settings and data

MultiZilla is the only one that writes the settings. The Telegram settings (`accounts`, `account_labels`, `tg_nets`, …; the list is `KEYS` in `host.rs`) are
saved in `plugin-data\tg\config.json` (`tg_nets` as `nets`) and go to the plugin with `start`, and again with `config` when they change in
Preferences. What the plugin changes, such as a new account, it sends back as a `config`
event.

TDLib's databases and downloaded files stay where MultiZilla kept them before Telegram was a
plugin: `tdlib/` for the first account and `tdlib-<account>/` for the others, in the settings
folder itself, not in `plugin-data\tg`. Nobody had to log in again for the move.

## Logging in

The login runs inside Preferences (`TgLogin.svelte`), driven by `tg-auth` events from the
plugin: a QR code to scan with the Telegram app on a phone. The API key comes first, and
is never in the settings: the environment variables `MZ_TELEGRAM_API_ID` and
`MZ_TELEGRAM_API_HASH` if they are set (MultiZilla passes them on; on Windows it reads them
from the registry too, `src-tauri/src/tgkeys.rs`), otherwise the key built in at compile time
(the same names, read with `option_env!` in `telegram.rs`). Only without either does the
login ask for a key from my.telegram.org. MultiZilla saves that key as user variables
(Windows; elsewhere it says to set them) and sends it to the running plugin (`set_keys`),
which keeps it in memory. Phone number, code and two-step password remain as the other way. Adding an
account starts the same login for a new network while the others stay connected.

## Crashes

A crash in TDLib ends `multizilla-telegram`, not MultiZilla. MultiZilla starts it again, at
most three times in ten minutes; the other networks keep running. The program's main thread
gets 8 MB of stack on Windows (`build.rs`), because TDLib's big update types overflow the
default 1 MB.

## Building

`tools/build-plugins.mjs` builds the plugin with the other plugin programs. Where TDLib comes
from is a cargo feature of `multizilla-telegram`, chosen with `MZ_TDLIB`:

| `MZ_TDLIB` | Features | Used by |
|---|---|---|
| `static` (default) | `tdlib-download`, `tdlib-static`: TDLib linked into the program | the installers (`tools\build.bat release`, CI) |
| `dll` | `tdlib-download`: `tdjson.dll` (with OpenSSL and zlib) next to the program | the quick build (`tools\build.bat`) |
| `local` | `tdlib-local`, `tdlib-static`: TDLib from `LOCAL_TDLIB_PATH` | behind a proxy that blocks the download |

`tdlib_rs::build` downloads and unpacks all of TDLib every time a `build.rs` that calls it
runs. `plugins/telegram/build.rs` therefore downloads only once and leaves the marker
`.multizilla-complete` in its `OUT_DIR`; after that it links the unpacked copy as it is.
Keep it that way: without it every quick build downloads TDLib again.
