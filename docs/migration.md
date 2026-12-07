# From Python to Tauri

MultiZilla 0.4 is a rewrite: the wxPython program (0.3) is replaced by a Tauri app with a Rust backend and a Svelte interface.
The last Python version is on the branch `discord-accounts` (commit `f99f4b3`) and in the git history.

## What changed under the hood

| | 0.3 (Python) | 0.4 (Tauri) |
|---|---|---|
| Interface | wxPython, message window in a WebView | one web page (Svelte 5) in the system WebView (WebView2, WKWebView, WebKitGTK) |
| Telegram | Telethon (`telegram.session`) | TDLib via `tdlib-rs`, linked into the program (`tdlib/` folder) |
| Discord | hidden Discord web app in a WebView, JS agent | the same agent (`src-tauri/src/discord_agent.js`) in a hidden Tauri window; it reports through one IPC command, `dc_event`, which is all discord.com may call |
| Settings | `config.json` | the same file and the same keys, in the same folder |
| Translations | gettext `.po` → `.mo` | the same `.po` files, read as they are (`locale/nl.po`) |
| Package | PyInstaller + NSIS / DMG / Flatpak | `npm run tauri build`: MSI and NSIS setup, DMG, AppImage, .deb and .rpm |

**Logging in again.** Settings, `telegram.config` (API key), `discord.token` and `discord_pins.json` carry over.
The Telegram session doesn't: TDLib can't read Telethon's `telegram.session`, so you log in to Telegram once more (phone number and code).
After that, `telegram.session` can go; *Log out* in the old version first if you want to end that session on Telegram's side too.

## Parity

Milestone 1 is "everything 0.3 could do". Ticked items work in 0.4; the few that don't are explained below.
Discord can do less than Telegram here, as in 0.3 (no stickers, GIFs, stories, topics, scheduled messages; see the README).

### Accounts and setup

- [x] Setup wizard: language, which networks (Telegram, Discord or both), look, friends
- [x] Preferences with the accounts in it, no dialogs on top of dialogs; questions appear as a bar in the window
- [x] Telegram login inside Preferences: API key, phone number, code, two-step password
- [x] Several Telegram accounts: add (the current one stays connected), switch (also `/account`), log out
- [x] Discord login through the real discord.com window; token kept in `discord.token`
- [x] Account pages show name, @username, phone number or e-mail, and live connection state
- [x] Edit profile: name, username, bio, photo (also `/nick`, `/bio`, `/username`, `/photo`); Discord: display name and bio
- [x] Privacy settings (exceptions from the Telegram app are kept), active sessions, blocked people (`/block`, `/unblock`, `/blocked`)

### Window

- [x] Menu bar: MultiZilla, Chat, Edit, Contacts, View, Tabs, Help
- [x] Sidebar: friends, acquaintances, groups; network tag; sidebar left or right; draggable divider; stories ring
- [x] Chat folders: Telegram's own folders, Discord DMs and each Discord server
- [x] Tabs: activity colours, middle-click, double-click action, pin tab, close others / to the right / all, move, next unread
- [x] Drafts per tab, synced with your other Telegram apps
- [x] Colour schemes, text size, font, timestamp format, chat header on or off
- [x] Dutch translation, language switch without restart
- [x] System tray icon with a red dot for unread messages; minimise or close to the tray; menu with next unread, notifications, quit
- [x] Notifications for private messages and mentions, bundled per chat
- [x] Keywords (`/stalk`, `/unstalk`, Preferences › Keywords); notify when someone comes online (`/notify`)
- [x] emesene emoticons (View › Emoticons), large emoji-only messages
- [x] Tab completion of names in the input line
- [x] Demo mode (`--demo`)
- [x] Log file (Help › Open log file)

### Messages

- [x] ChatZilla columns, `===`, `-->|`, `|<--`, *new messages* line, collapsing consecutive messages
- [x] Telegram formatting and Discord markdown; typing `**bold**`, `__italic__`, `` `code` ``, `~~strike~~`, `||spoiler||`, `[text](link)`
- [x] Send, reply (also by clicking the time), edit, delete, react, copy text
- [x] Hover bar with quick reactions, Reply and a menu with everything else
- [x] Forward (to the other network as a copy), copy link, save attachment as…
- [x] Keep messages others delete, in light grey
- [x] `/silent`, `//text`, `/me` and every other command of 0.3 (`/help` lists them)
- [x] Scheduled messages (`/schedule`, `/scheduled`: send now or delete)
- [x] Polls: voting, multiple answers, quizzes, retracting, stopping; `/poll` (Discord polls too)
- [x] Bot buttons (Telegram); link buttons (Discord)
- [x] `/location` (coordinates, or an address via OpenStreetMap after you confirm), `/contact`
- [x] Read receipts, "… is typing", unread and mention counters, older messages by scrolling up, jumping to a replied message
- [x] Pin and unpin messages and chats; mute and unmute (Telegram and Discord)

### Photos, videos and files

- [x] Photos, stickers and previews in the conversation; albums laid out together
- [x] Viewer for photos, videos, GIFs and PDFs with ← → browsing; Telegram videos play while they download
- [x] Shared media: photos and videos, files, links, music, voice messages
- [x] Voice messages with waveform and a mini player; recording (Ctrl+R, `/record`), sent as Ogg/Opus with a waveform
- [x] Sending attachments: button, drag and drop, paste
- [x] Emoji, sticker and GIF picker (Ctrl+E)
- [x] Warning before opening a received program or script

### Finding and organising

- [x] Open a chat (Ctrl+O), with archived chats when asked
- [x] Search in all chats (Ctrl+Shift+F, `/search`) and in one chat's whole history (Ctrl+F); a result jumps to the message
- [x] Archive and unarchive (`/archive`), the archive behind *► Archived (n)* (Ctrl+Shift+A)
- [x] Forum topics (`/topics`), each in its own tab; channel comments
- [x] Save a conversation as a text file (Ctrl+S, `/save`): the loaded messages or the whole history

### Groups and contacts

- [x] Header with members, online, admins, link, pinned message (click to jump), description (click to read all)
- [x] Member list with roles and online status
- [x] New group or channel, managing it (panel, or `/invite`, `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/title`, `/topic`, `/link`)
- [x] `/join` (asks first; invite links too), `/add`, `/whois`, `/query`, `/names`, `/list`; unknown commands go to bots and groups
- [x] Stories of contacts and channels
- [x] Google Contacts import (CSV and vCard), linked friends show address, birthday, work and e-mail; the friends map

### Not quite the same as 0.3

- **Spell checking:** 0.3 chose a language per message with the Windows spell checker. 0.4 uses the WebView's spell checker, which checks against the languages of your system.
- **Clicking a notification** doesn't open the chat yet (the notification plugin can't report clicks on Windows); the tray icon's *Next unread chat* does.
- **Discord bot buttons** other than links need Discord's own client.
- **The screenshot tool** for the documentation (`tools/screenshots.py`) is not ported; demo mode is there for it.

### Packaging

- [x] `npm run tauri build` for Windows, macOS and Linux
- [x] CI workflow that tests and builds on every push (`.github/workflows/ci.yml`)
- [ ] Flatpak manifest for the Tauri version
- [ ] Signing (Windows, macOS)
