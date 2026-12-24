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
| `src/calls/` | calls with one person: tgcalls' signaling, the connection (webrtc-rs) and the sound |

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

## Calls

TDLib does a call's setup (ringing, the key exchange, Telegram's servers) but not the call
itself: Telegram's apps do that with tgcalls, their C++ call library on Google's WebRTC. The
plugin speaks tgcalls' protocol itself (`src/calls/`), in Rust, for one-to-one calls with sound:

- **Versions.** `createCall` and `acceptCall` offer tgcalls `9.0.0`, `8.0.0` and `7.0.0`
  (InstanceV2), in the order Telegram Desktop uses; the first version in `callStateReady`
  is the call's. 7.0.0 sends each signaling message as one encrypted packet; 8.0.0 and
  9.0.0 acknowledge messages and resend them until acknowledged. 12.0.0 and up (signaling
  over SCTP, compressed) and the older libtgvoip versions are not spoken.
- **Signaling** (`crypto.rs`, `signaling.rs`) goes through Telegram with
  `sendCallSignalingData` and `updateNewCallSignalingData`, encrypted with the call's
  256-byte key as tgcalls does it (`EncryptedConnection`: MTProto 2.0's message key,
  AES-256-CTR). The messages are tgcalls' JSON: `InitialSetup` (ICE credentials, DTLS
  fingerprint), `NegotiateChannels` (each side offers the streams it sends, the other answers),
  `Candidates` and `MediaState`.
- **The connection** (`media.rs`) is ordinary WebRTC through webrtc-rs: ICE through the
  STUN and TURN servers TDLib gives (relay only when the privacy settings don't allow a direct
  call), DTLS-SRTP and the SCTP data channel tgcalls opens (`data`, stream 0). tgcalls writes
  no SDP, so the other side's description is written from its `InitialSetup` and audio offer,
  and ours read back from webrtc-rs's. The caller is ICE-controlling and the DTLS client, as
  in tgcalls. Telegram's reflectors speak a protocol of their own: their candidates are
  skipped.
- **Sound** (`audio.rs`): the default microphone and speakers through cpal, Opus at 48 kHz
  (libopus as Rust, `unsafe-libopus`, so nothing in C to build), and AEC3 with noise
  suppression and gain control (`aec3`) on a thread of its own.

The test `two_sides_connect` connects two of these sides on one computer, sound included.
Calls are left out on Android for now.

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
