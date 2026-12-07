# MultiZilla

Telegram and Discord side by side, in the style of the classic chat client ChatZilla: tabs at the bottom, a sidebar with friends and groups, and a message window with time and name in columns.
Runs on Windows, macOS and Linux.

![A group chat in MultiZilla](docs/screenshots/chat.png)

> **Version 0.4 is a rewrite** in Rust and Svelte (Tauri), replacing the Python version.
> What changed, and the few things that work a little differently, are in [docs/migration.md](docs/migration.md).
> The screenshots are still from 0.3.

Want to work on MultiZilla itself? See [docs/development.md](docs/development.md).

## Installing

There are no ready-made packages yet: you build MultiZilla yourself, see [Building](docs/development.md#building).
The result is an ordinary installer (Windows), app (macOS) or package (Linux). Telegram's library (TDLib) is built in, so nothing else needs installing.

- **Windows 10 and 11** already have the WebView2 runtime that MultiZilla uses for its window.
- **macOS** uses its own WebKit.
- **Linux** needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian and Ubuntu; it comes with the .deb).

## The first time

A settings wizard asks for your language, which networks you use (Telegram, Discord or both), the look and how friends are chosen.
You can open it again with *MultiZilla › Settings wizard…*. Everything else is in *MultiZilla › Preferences…* (Ctrl+,).

### Telegram

1. Create an app at <https://my.telegram.org/apps>. Platform: Desktop; you choose the name and short name.
2. In *Preferences › Accounts › Telegram*, enter the `api_id` and `api_hash`.
3. Enter your phone number (e.g. `+32470…`), then the code you get in the Telegram app, and your two-step verification password if you have one.

You can also put the key in a file `telegram.config` in the settings folder:

```
api_id 1234567
api_hash 0123456789abcdef0123456789abcdef
```

**Never share your `api_hash` and never put it in a repository.**

More accounts: *Add account* on the Telegram page. The account you use now stays connected while you log in; afterwards you switch in the account list. One Telegram account is connected at a time.

### Discord

MultiZilla can show your own Discord account next to Telegram: your DMs, group DMs and the text channels of your servers.

> **Risk:** Discord doesn't allow other programs to use your account. Discord can block your account for it, without warning. Only use this if you accept that risk.

On the Discord page in *Preferences › Accounts*, choose *Log in*. A window with discord.com opens; log in there as usual (captcha, two-step verification and the QR code all work).
The window then hides itself and your Discord chats appear next to your Telegram chats. *Show the Discord window* brings it back, for a captcha or a warning from Discord.

MultiZilla runs the **real Discord web app** in that hidden window and reads it out. That is harder for Discord to tell apart from a browser, but still against its rules, and a Discord update can break it. When that happens, the status bar says so.
The discord.com page can only report to MultiZilla; it can't call anything else in the app.

- DMs are among your friends, group DMs and server channels among the groups, named *Server › #channel*.
- Pinning a Discord chat works, but Discord has no pinned chats: MultiZilla keeps them itself, so they stay at the top here but not in the Discord app.
- Pinning messages works as in Discord itself (in a server only where you may manage messages).
- Unread counts follow Discord's own "read" marks, so they follow what you read on your phone too.
- Sending files (up to 10 MB) and voice messages, polls, forwarding, search, muting, kicking and banning work too.
- Not possible in Discord chats: scheduled messages, stickers and GIFs from the picker, stories, topics, archiving, and bot buttons other than links. Discord doesn't give apps the member list of a server.

### Where MultiZilla keeps its files

| System | Settings and logins |
|---|---|
| Windows | `%APPDATA%\MultiZilla` (log file: `%LOCALAPPDATA%\org.itsafeature.MultiZilla\logs`) |
| macOS | `~/Library/Application Support/MultiZilla` |
| Linux | `~/.config/MultiZilla` |

- `config.json`: your settings.
- `contacts.json`, `geocache.json`: imported Google contacts and the addresses found on the map.
- `telegram.config`: the Telegram API key.
- `tdlib/` (and `tdlib-<account>/` for more accounts): the Telegram session, messages cache and downloaded files.
- `discord.token`, `discord_pins.json`: the Discord session and your pinned Discord chats.

**`tdlib/` and `discord.token` give full access to your accounts. Never share them and don't put them in Dropbox.**
*Log out* on an account page ends the session on Telegram's or Discord's side as well, and removes the files.

Coming from 0.3: settings, API key and Discord login carry over. You log in to Telegram once more, because TDLib can't read the old `telegram.session`.

## Using it

Try everything without an account first: `multizilla --demo` starts with made-up chats.

### The window

- **Sidebar.** Real friends are at the top: people you sent something to in the last 14 days (adjustable). The others are under *Acquaintances*, then the groups. With both networks on, each chat says which network it is.
  Above the list you choose a folder: Telegram's own chat folders, your Discord DMs or one Discord server. Archived chats sit behind *► Archived (n)* (Ctrl+Shift+A).
  Right-click a chat to pin, mute, archive, block, get notified when someone comes online, or leave.
- **Header.** Photo, name and kind of chat; members, online, admins and the link; the pinned message (click to jump to it) and the description (click to read it all). Buttons for *Shared media*, *Topics* (forum groups), *Members* and *Manage*.
- **Message window.** Time and name in columns, the markers `===`, `-->|` and `|<--` as in ChatZilla, and a *new messages* line where you left off. Scroll up for older messages.
- **Tabs at the bottom.** They change colour on activity and mentions. Middle-click closes; right-click to pin a tab or close the other tabs. Half-typed messages are kept per tab, and for Telegram also in your other apps.
- **Look.** Colour schemes Default, Dark and Light, text size (Ctrl++ and Ctrl+-), font and timestamp format in *Preferences*; emesene emoticons in *View*.
- **System tray.** A red dot when there are unread messages. In *Preferences › Notifications* you choose whether minimising or closing sends MultiZilla there.

### Messages

Point at a message and a bar appears with quick reactions, *Reply* and a menu with everything else: forward, copy text or link, save attachments, pin, edit, delete. Clicking the time replies too.

- Enter sends, Shift+Enter starts a new line, ↑ edits your last message, Tab completes a name, Esc cancels.
- Formatting: `**bold**`, `__italic__`, `` `code` ``, `~~strike~~`, `||spoiler||` and `[text](https://link)`.
- `/silent text` sends without a notification; `/schedule 18:30 text` sends later (also `+30m`, `tomorrow 9:00`, `24/12 18:00`), `/scheduled` lists them.
- Polls: click an option to vote; `/poll Question? | option 1 | option 2` makes one (`-m` multiple answers, `-o` public, `*option` a quiz).
- Bot buttons work by clicking them; a link only opens after you confirm.
- `/location 51.05, 3.72` or `/location address` (the address goes to OpenStreetMap after you confirm), `/contact name`.
- Notifications for private messages and mentions, bundled per chat. Keywords (`/stalk word`) are highlighted like a mention; `/notify name` tells you when someone comes online.

### Photos, videos and files

- Photos, stickers and video previews show in the conversation; an album is shown together.
- Click a photo, video or PDF to open the viewer; ← and → browse all of them. A Telegram video plays while it downloads. *External* opens it in your own program, *Save…* saves it.
- Voice messages show their waveform and play in a mini player. Record one with ● (Ctrl+R): click again to send, Esc cancels.
- Send files with 📎, by dragging them onto the window or by pasting with Ctrl+V. Emoji, stickers and GIFs are behind ☺ (Ctrl+E).
- Before opening a received program or script, MultiZilla asks.

### Finding and organising

- Ctrl+O opens a chat; `/join @name` or an invite link joins one (after asking).
- Ctrl+F searches the whole history of a chat, Ctrl+Shift+F all your chats. A result jumps to the message.
- *Shared media* shows all photos and videos, files, links, music and voice messages of a chat.
- Forum groups: *Topics* in the header; each topic opens in a tab. Under channel posts, *💬 comments* opens the comments.
- Ctrl+S saves a conversation as a text file, the loaded messages or the whole history.

### Groups, contacts and your account

- *Chat › New group…* or *New channel…*; *Manage* in the header (or `/invite`, `/kick`, `/ban`, `/op`, `/title`, `/topic`, `/link`).
- `/add +32470… Name` adds a phone number as a contact, `/whois name` shows who someone is.
- *Chat › Stories* shows the stories of your contacts and channels.
- On the account pages of *Preferences*: your profile, privacy (who may see what), active sessions and blocked people.
- *Contacts › Import Google Contacts…*: export from contacts.google.com (Google CSV or vCard) and import it. Linked friends show their address, birthday, work and e-mail in the header; *Contacts › Friends map* (Ctrl+Shift+K) puts everyone with an address on an OpenStreetMap map.

Type `/help` for all commands and keys. *Help › Open log file* shows what went wrong, if something did.

## Language

The interface is in English or Dutch. With *Automatic*, MultiZilla follows the system language; without a translation for it, it stays English.
The language changes right away. Want to translate MultiZilla? See [Translations](docs/development.md#translations).

## Licence

MultiZilla is licensed under the GNU GPL v3 or later (see `COPYING`).
The emoticons in `public/emoticons/emesene` come from [emesene](https://github.com/emesene/emesene) and are under the same licence.
Leaflet (`public/leaflet`) is under the BSD-2 licence (see the `LICENSE` file in that folder). Map data © OpenStreetMap contributors.
TDLib is under the Boost Software License 1.0.
