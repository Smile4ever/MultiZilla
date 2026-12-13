# MultiZilla

Telegram, Discord, Matrix, Signal and IRC side by side, in the style of the classic chat client ChatZilla: tabs at the bottom, a sidebar with friends and groups, and a message window with time and name in columns.
Runs on Windows, macOS and Linux.

![A group chat in MultiZilla](docs/screenshots/chat.png)

Everything MultiZilla can do is listed in [docs/features.md](docs/features.md); what changed per version is in the [changelog](CHANGELOG.md).
Want to work on MultiZilla itself? See [docs/development.md](docs/development.md).

## Installing

Download the newest version from [Releases](https://github.com/Smile4ever/MultiZilla/releases): an installer for Windows (`.exe`), an app for macOS (`.dmg`) and a package for Linux (`.deb`, `.rpm` or `.AppImage`). Telegram's library (TDLib) is built in, so nothing else needs installing.
The packages aren't signed: on Windows, SmartScreen may ask once (*More info › Run anyway*); on macOS, open MultiZilla the first time with right-click › *Open*.
Building it yourself works too, see [Building](docs/development.md#building).

- **Windows 10 and 11** already have the WebView2 runtime that MultiZilla uses for its window.
- **macOS** uses its own WebKit.
- **Linux** needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian and Ubuntu; it comes with the .deb).
- **Android** (experimental: it may work, or it may not): an APK for phones and tablets (`arm64-v8a`) and one for the emulator and Chromebooks (`x86_64`).

## The first time

A settings wizard asks for your language, which networks you use (Telegram, Discord, Matrix, IRC, or more than one), the look and how friends are chosen. After it, you log in to Telegram, Discord or Matrix; with IRC you add a server (see [IRC](#irc)).
You can open it again with *MultiZilla › Settings wizard…*.

Add an account later, of any kind, with *MultiZilla › Add an account…*: Telegram (the first account, or one more next to it), Discord, Matrix, an IRC network from the list or any IRC server, and plugins. Each asks only what it needs and connects at once; the dialog shows how that goes and closes once it works.

Everything else is in *MultiZilla › Preferences…* (Ctrl+,).

![Preferences](docs/screenshots/prefs.png)

### Telegram

Scan the QR code in *Preferences › Networks & accounts › Telegram* with the Telegram app on your phone (*Settings › Devices › Link Desktop Device*).

The released packages have MultiZilla's own API key built in. A copy you build yourself without one asks for a key of your own first:

1. Create an app at <https://my.telegram.org/apps>. Platform: Desktop; you choose the name and short name.
2. Enter its `api_id` and `api_hash` when MultiZilla asks for them; then scan the QR code.

MultiZilla keeps that key in the environment variables `MZ_TELEGRAM_API_ID` and `MZ_TELEGRAM_API_HASH`, never in its settings. On Windows the login sets them as user variables; on macOS and Linux, set them yourself (for example in `~/.profile`) and start MultiZilla again. A key in these variables goes before the built-in one.

**Never share your `api_hash` and never put it in a repository.** To build a key into your own copy, see [development.md](docs/development.md#building).

More accounts: *Add account* on the Telegram page, or *MultiZilla › Add an account… › Telegram*. All your Telegram accounts are connected at the same time: their chats share the list, and each account has its own page in *Preferences* (profile, privacy, sessions). `/account` lists them.

### Discord

MultiZilla can show your own Discord account next to your other chats: your DMs, group DMs and the text channels of your servers.

> **Risk:** Discord doesn't allow other programs to use your account. Discord can block your account for it, without warning. Only use this if you accept that risk.

On the Discord page in *Preferences › Networks & accounts*, choose *Log in*. A window with discord.com opens; log in there as usual (captcha, two-step verification and the QR code all work).
The window then hides itself and your Discord chats appear next to your Telegram chats. *Show the Discord window* brings it back, for a captcha or a warning from Discord.

MultiZilla runs the **real Discord web app** in that hidden window and reads it out. That is harder for Discord to tell apart from a browser, but still against its rules, and a Discord update can break it. When that happens, the status bar says so.
The discord.com page can only report to MultiZilla; it can't call anything else in the app.

- DMs are among your friends, group DMs and server channels among the groups, named *Server › #channel*.
- Pinning a Discord chat works, but Discord has no pinned chats: MultiZilla keeps them itself, so they stay at the top here but not in the Discord app.
- Pinning messages works as in Discord itself (in a server only where you may manage messages).
- Unread counts follow Discord's own "read" marks, so they follow what you read on your phone too.
- Sending files (up to 10 MB) and voice messages, polls, forwarding, search, muting, kicking and banning work too.
- Not possible in Discord chats: scheduled messages, stickers and GIFs from the picker, stories, topics, archiving, and bot buttons other than links. Discord doesn't give apps the member list of a server.

### IRC

The quickest way in: *MultiZilla › Add an account…*. Pick a network from the list (or *Another IRC server…*), fill in a nickname and choose *Connect*. The dialog shows how connecting goes and closes once it works. The settings wizard opens it too when you choose IRC.

The network ChatZilla was made for, and no account or risk involved. In *Preferences › Networks & accounts › IRC*, *Add a server…* offers 42 well-known networks (from the [IRC network directory at irc.dbase.in.rs](https://irc.dbase.in.rs/irc/networks), which the page links to for discovering more), or *Another server* to fill in yourself: a name for it, the host (e.g. `irc.libera.chat`), the port, secure connection (TLS, on by default, port 6697), your nickname and the channels to join. A password logs in with SASL (Libera.Chat, OFTC, …). *Save and connect* saves the list, turns IRC on and connects; *Disconnect* ends all IRC connections. You can add several servers. Removing every server turns IRC off, as does unticking it in the settings wizard.
MultiZilla connects to every saved server when it starts and reconnects by itself when a connection drops. Channels are among the groups, private conversations among your friends; above the list you can choose one IRC server as a folder.

- In an IRC chat: `/join #channel`, `/part`, `/nick name`, `/msg nick text` (opens a private chat), `/me does something`, `/whois nick`, `/names`, and `/quote` sends a raw line to the server.
- *Chat › Join a group or channel…* (or `/channels`) lists a server's channels, the busiest first, with a search box on name and topic. A click joins. The list is asked once and kept for 10 minutes; on big networks it takes a few seconds.
- *Members* shows who is in a channel, with the operators (`@`) as admins; the channel topic is the description in the header.
- Who joins and leaves a channel is hidden; turn on *Show who joins and leaves a channel* on the IRC page to see it. Messages from the server itself appear in the *MultiZilla* tab.
- Bold, italics, underline, strike and monospace from other IRC clients show as such, and what you type as `**bold**` and the like goes out as IRC's own codes. Colours are left out; the text stays.
- IRC keeps no history on the server: you see what was said since you connected, the last 500 messages per chat. Editing, deleting, reactions, files, polls and search don't exist on IRC.

### Signal

Signal is experimental: it may work, or it may not. *MultiZilla › Add an account… › Signal* links MultiZilla to Signal on your phone, as Signal Desktop does: choose *Show the QR code*, then on your phone open Signal › Settings › Linked devices › Link new device and scan it. Your phone stays the main device; MultiZilla keeps its keys and messages in `plugin-data\signal` in the settings folder. To bring your earlier messages along, choose *Transfer message history* when the phone asks while linking; files older than 45 days stay on the phone, as with Signal Desktop. Removing the account in *Preferences › Networks & accounts* unlinks this computer.

### Matrix

The easiest way is *MultiZilla › Add an account… › Matrix*. There are two ways to log in:

- **Via the browser**, for an account you made with GitHub, Google, Apple or another service (single sign-on). Check the homeserver (`matrix.org` unless your account is elsewhere) and choose *Log in via the browser*. A MultiZilla window opens with the homeserver's login page; after you log in there, the window closes by itself. MultiZilla waits five minutes for this; closing the window stops the login.
- **With a password**: fill in your Matrix ID (`@name:matrix.org`) and password. MultiZilla finds your homeserver from the Matrix ID.

If you already have a Matrix account, the dialog asks what you want: one more account (both stay logged in, their rooms side by side), or remove the old one and start over. Removing logs out and forgets the session and its rooms in MultiZilla; the account itself stays on the server. *Remove…* in *Preferences › Networks & accounts* does the same for every account.

The same settings are in *Preferences › Networks & accounts › Matrix*. MultiZilla logs in once and keeps the session (not the password) in `plugin-data\matrix` in the settings folder.

- Rooms are among the groups, direct chats among your friends. History, sending (`/me` too), replies, editing, deleting, read receipts and typing work. Formatting (bold, italics, links, code, quotes, lists, spoilers) shows, and what you type as `**bold**` and the like is sent formatted.
- *Chat › Join a group or channel…* searches the public rooms of your homeserver, or of another server you fill in.
- `/join #room:server` joins a room; members and the topic show as for other chats. Invitations appear in the *MultiZilla* tab with the `/join` line to accept them.
- Not yet: end-to-end encrypted rooms (a message there shows only that something arrived), sending files, and images in the chat (they arrive as their name).

### Plugins

Other networks can be added as plugins: programs of their own, in any language, that talk to MultiZilla in JSON lines. Discord, IRC and Matrix are such plugins themselves, written in Rust and installed with MultiZilla. See [docs/plugins/README.md](docs/plugins/README.md) and the example in `plugins/echo`.

### Where MultiZilla keeps its files

| System | Settings and logins |
|---|---|
| Windows | `%APPDATA%\MultiZilla` (log file: `%LOCALAPPDATA%\org.itsafeature.MultiZilla\logs`) |
| macOS | `~/Library/Application Support/MultiZilla` |
| Linux | `~/.config/MultiZilla` |

- `config.json`: MultiZilla's own settings.
- `plugin-data\<network>\config.json`: the settings of each network or plugin, such as your IRC servers and their passwords (`plugin-data\irc`) and the Telegram accounts (`plugin-data\tg`).
- `contacts.json`, `geocache.json`: imported Google contacts and the addresses found on the map.
- `tdlib/` (and `tdlib-<account>/` for more accounts): the Telegram session, messages cache and downloaded files.
- `plugin-data\dc`: the Discord session (`discord.token`) and your pinned Discord chats.
- `plugin-data\matrix`: the Matrix sessions (not your password).

**`tdlib/`, `plugin-data\dc` and `plugin-data\matrix` give full access to your accounts, and `plugin-data\irc\config.json` holds your IRC passwords. Never share them and don't put them in Dropbox.**
*Remove account…* (in *Preferences › Networks & accounts*, on a network's page, or `/logout` in a chat) ends the session on the service's side as well, also for a Telegram account that is not in use, and removes its files. *Disconnect* only stops for a while and keeps everything.

Coming from 0.3: settings, API key and Discord login carry over. You log in to Telegram once more, because TDLib can't read the old `telegram.session`.

## Using it

Try everything without an account first: `multizilla --demo` starts with made-up chats. Everything works there, except logging in and out; nothing is sent anywhere and nothing is kept. The pictures here are from it.

### The window

- **Sidebar.** Real friends are at the top: people you sent something to in the last 14 days (adjustable). The others are under *Acquaintances*, then the groups. With more than one network on, each chat says which network it is.
  Above the list you choose a folder: Telegram's own chat folders, your Discord DMs, one Discord server, your Matrix rooms (or those of one Matrix server) or one IRC server. Archived chats sit behind *► Archived (n)* (Ctrl+Shift+A).
  Right-click a chat to pin, mute, archive, block, get notified when someone comes online, or leave.
- **Header.** Photo, name and kind of chat; members, online, admins and the link; the pinned message (click to jump to it) and the description (click to read it all). Buttons for *Shared media*, *Topics* (forum groups), *Members* and *Manage*.
- **Message window.** Time and name in columns, the markers `===`, `-->|` and `|<--` as in ChatZilla, and a *new messages* line where you left off. Scroll up for older messages.
- **Tabs at the bottom** (or at the top: *Tabs › Tabs at the top*, or *Preferences › Appearance*). They change colour on activity and mentions. Middle-click closes; right-click to pin, hide the *MultiZilla* tab, or close the other tabs. Drag a tab to move it, Ctrl+click to select several (then close, pin or mark them read together), and turn the mouse wheel over the tabs to switch. Tabs you haven't looked at for a while can close by themselves (set in *Preferences*). Half-typed messages are kept per tab, and for Telegram also in your other apps.
- **Look.** Colour schemes Default, Dark and Light, text size (Ctrl++ and Ctrl+-), font, timestamp format and emesene emoticons in *Preferences › Appearance*.
- **System tray.** A red dot when there are unread messages, and the taskbar button shows how many chats are unread. Clicking the tray icon shows or hides MultiZilla. In *Preferences › Notifications* you choose whether minimising or closing sends MultiZilla there. The taskbar button works as for any program: a click shows MultiZilla, the next one minimises it to the taskbar (never to the tray).
- **About.** *Help › About MultiZilla* shows the version and when it was built.

![The dark colour scheme](docs/screenshots/dark.png)

### Messages

![A private chat, with the bar that appears when you point at a message](docs/screenshots/private.png)

Point at a message and a bar appears with quick reactions, *Reply* and a menu with everything else: forward, copy text or link, save attachments, pin, edit, delete. Clicking the time replies too.

- Enter sends, Shift+Enter starts a new line, ↑ edits your last message, Tab completes a name, Esc cancels.
- Formatting: `**bold**`, `__italic__`, `` `code` ``, `~~strike~~`, `||spoiler||` and `[text](https://link)`.
- `/silent text` sends without a notification; `/schedule 18:30 text` sends later (also `+30m`, `tomorrow 9:00`, `24/12 18:00`), `/scheduled` lists them.
- Polls: click an option to vote; `/poll Question? | option 1 | option 2` makes one (`-m` multiple answers, `-o` public, `*option` a quiz).
- Bot buttons work by clicking them; a link only opens after you confirm.
- `/location 51.05, 3.72` or `/location address` (the address goes to OpenStreetMap after you confirm), `/contact name`.
- Long lines wrap at 80 characters (adjustable in *Preferences*, 0 for the full width).
- Notifications for private messages and mentions, with the sender's photo. Several messages from one chat come as one notification that shows them all; clicking it opens the chat, and opening MultiZilla clears them. Choose Windows' own notifications or MultiZilla's own small window in *Preferences › Notifications*. Keywords (`/stalk word`) are highlighted like a mention; `/notify name` tells you when someone comes online.

### Photos, videos and files

- Photos, stickers and video previews show in the conversation; an album is shown together.
- A click on a video plays it in the chat; ⤢ (top right while pointing at it) opens it in the viewer. Click a photo or PDF to open the viewer; ← and → browse all of them. A Telegram video plays while it downloads. *External* opens it in your own program, *Save…* saves it. Escape or a click beside the photo or video closes it.
- GIFs play by themselves (can be turned off). Music shows its title and artist in the system's media controls.
- Voice messages show their waveform and play in a mini player. Record one with ● (Ctrl+R): click again to send, Esc cancels.
- Send files with 📎, by dragging them onto the window or by pasting with Ctrl+V. Emoji, stickers and GIFs are behind ☺ (Ctrl+E).
- Before opening a received program or script, MultiZilla asks.

![The viewer](docs/screenshots/viewer.png)

### Finding and organising

- Ctrl+J opens a chat (Ctrl+O puts you in the input line); `/join @name` or an invite link joins one (after asking).
- Everything works from the keyboard: Alt+letter or F10 opens the menus (arrows, Enter, Esc), F6 goes from the friends list to the conversation to the input line, ↑/↓ walk the friends list, Alt+1…9 picks a tab, PgUp/PgDn scroll the conversation from the input line, and Esc empties a search field or the input line.
- Ctrl+F searches the whole history of a chat, Ctrl+Shift+F all your chats. A result jumps to the message.
- *Shared media* shows all photos and videos, files, links, music and voice messages of a chat.
- Forum groups: *Topics* in the header; each topic opens in a tab. Under channel posts, *💬 comments* opens the comments.
- Ctrl+S saves a conversation as a text file, the loaded messages or the whole history.
- Calls: 📞 in the header (or `/call`) shows a Discord conversation in Discord's own window, where you start the call. Calls on Telegram aren't possible yet.

### Groups, contacts and your account

- *Chat › New group…* or *New channel…*. In a group everyone can write; in a channel only you and the admins you choose post, and subscribers read along. *Manage* in the header (or `/invite`, `/kick`, `/ban`, `/op`, `/title`, `/topic`, `/link`).
- `/add +32470… Name` adds a phone number as a contact, `/whois name` shows who someone is.
- *Chat › Stories* shows the stories of your contacts and channels.
- On the account pages of *Preferences*: your profile, privacy (who may see what), active sessions and blocked people.
- *Contacts › Import Google Contacts…*: export from contacts.google.com (Google CSV or vCard) and import it. Linked friends show their address, birthday, work and e-mail in the header; *Contacts › Friends map* (Ctrl+Shift+K) puts everyone with an address on an OpenStreetMap map.

Type `/help` for all commands and keys. *Help › Open log file* shows what went wrong, if something did.

## Language

The interface is in English, Dutch, German, French, Spanish, Italian, Portuguese, Polish, Russian, Turkish or Chinese (simplified). With *Automatic*, MultiZilla follows the system language; without a translation for it, it stays English.
The language changes right away. Want to translate MultiZilla? See [Translations](docs/development.md#translations).

## Licence

MultiZilla is licensed under the GNU GPL v3 or later (see `COPYING`).
The emoticons in `public/emoticons/emesene` come from [emesene](https://github.com/emesene/emesene) and are under the same licence.
Leaflet (`public/leaflet`) is under the BSD-2 licence (see the `LICENSE` file in that folder). Map data © OpenStreetMap contributors.
TDLib is under the Boost Software License 1.0.
