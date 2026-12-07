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

Milestone 1 is "everything 0.3 could do". Ticked items work in 0.4; the rest is still to be ported.
The Dutch translations of texts that aren't used yet are kept in `locale/nl.po` as `#~` lines; `npm run i18n` brings them back when the text returns.

### Accounts and setup

- [x] Setup wizard: language, which networks (Telegram, Discord or both), look, friends
- [x] Preferences with the accounts in it (General, Accounts, Telegram, Discord), no dialogs on top of dialogs
- [x] Telegram login inside Preferences: API key, phone number, code, two-step password
- [x] Several Telegram accounts: add (the current one stays connected), switch, log out
- [x] Discord login through the real discord.com window; token kept in `discord.token`
- [x] Account pages show name, @username, phone number or e-mail, and live connection state
- [ ] Edit profile (name, username, bio, photo), `/bio`, `/username`, `/photo`
- [ ] Privacy settings, active sessions (`/sessions`), blocked people (`/block`, `/unblock`, `/blocked`)

### Window

- [x] Menu bar (MultiZilla, Chat, Edit, View, Tabs, Help) with the network named where it matters
- [x] Sidebar: friends, acquaintances, groups; network tag when both networks are on; sidebar left or right; draggable divider
- [x] Friends = people you wrote to in the last … days (worked out in the background)
- [x] Tabs at the bottom: activity colours, middle-click closes, double-click action, pin tab, close others / to the right / all, move left and right, next unread
- [x] Drafts per tab
- [x] Colour schemes Default, Dark and Light; text size; font (default, serif, sans serif, fixed width); timestamp format
- [x] Status bar with both connections
- [x] Dutch translation, language switch without restart
- [ ] System tray icon with unread count, minimise or close to tray
- [ ] Notifications (private messages, mentions, bundled per chat)
- [ ] Keywords (`/stalk`, `/unstalk`), notify when someone comes online (`/notify`)
- [ ] Spell checking with a choice of languages per message (the WebView's own spell checking works)
- [ ] emesene emoticons (the images are already in `public/emoticons/emesene`), large emoji-only messages
- [ ] Tab completion of names in the input line
- [ ] Demo mode (`--demo`) and the screenshot tool

### Messages

- [x] ChatZilla columns, `===`, `-->|`, `|<--`, *new messages* line, collapsing consecutive messages
- [x] Telegram formatting (entities) and Discord markdown, safe links
- [x] Send, reply, edit (↑ edits your last message), delete, react, copy text
- [x] `/silent`, `//text`, `/help`, `/close`
- [x] Read receipts, "… is typing", unread and mention counters, loading older messages by scrolling up
- [x] Pin and unpin messages (Telegram and Discord); pin chats (Discord pins kept locally in `discord_pins.json`); mute and unmute (Telegram)
- [x] Photos, stickers and previews in the conversation; other attachments open after downloading
- [ ] Hover bar with quick reactions (now: right-click menu)
- [ ] Forward, copy link, save attachment as…
- [ ] Keep messages others delete (the setting exists, the grey "deleted" display doesn't yet)
- [ ] Scheduled messages (`/schedule`, `/scheduled`)
- [ ] Polls: voting, retracting, `/poll`
- [ ] Bot buttons
- [ ] `/location`, `/contact`
- [ ] Telegram drafts synced with other apps

### Photos, videos and files

- [ ] Viewer for photos, videos and PDFs with ← → browsing, playing while downloading
- [ ] Shared media (photos, files, links, music, voice)
- [ ] Voice messages: waveform, mini player; recording (`/record`)
- [ ] Sending attachments: button, drag and drop, paste
- [ ] Emoji, sticker and GIF picker
- [ ] Warning before opening a received program or script
- [ ] Albums laid out in rows

### Finding and organising

- [x] Open a chat (Ctrl+O), with archived chats when asked
- [x] Archive shown on demand (Ctrl+Shift+A)
- [ ] Search in all chats (Ctrl+Shift+F, `/search`) and in one chat's history (Ctrl+F)
- [ ] Telegram chat folders and Discord server folders in the sidebar
- [ ] Archiving and unarchiving chats (`/archive`)
- [ ] Forum topics (`/topics`), channel comments
- [ ] Save a conversation as a text file (Ctrl+S, `/save`)

### Groups and contacts

- [ ] Header with members, admins, link, pinned message, description; member list with roles and online status
- [ ] New group or channel, managing it (`/invite`, `/kick`, `/ban`, `/op`, `/title`, `/topic`, `/link`, …)
- [ ] `/join`, `/add`, `/whois`, `/account`; unknown commands passed to Telegram
- [ ] Stories
- [ ] Google Contacts import and the friends map (Leaflet is already in `public/leaflet`)

### Packaging

- [x] `npm run tauri build` for Windows, macOS and Linux
- [ ] CI that builds the packages on every push (the workflow builds and tests; uploading release files still to do)
- [ ] Flatpak manifest for the Tauri version
- [ ] Signing (Windows, macOS)
