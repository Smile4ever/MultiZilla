# MultiZilla

Telegram and Discord side by side, in the style of the classic chat client ChatZilla: tabs at the bottom, a sidebar with friends and groups, and a message window with time and name in columns.
Runs on Windows, macOS and Linux.

![A group chat in MultiZilla](docs/screenshots/chat.png)

> **Version 0.4 is a rewrite** in Rust and Svelte (Tauri), replacing the Python version.
> Not everything 0.3 could do is back yet: [docs/migration.md](docs/migration.md) lists what works and what is still to come.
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

### Where MultiZilla keeps its files

| System | Settings and logins |
|---|---|
| Windows | `%APPDATA%\MultiZilla` |
| macOS | `~/Library/Application Support/MultiZilla` |
| Linux | `~/.config/MultiZilla` |

- `config.json`: your settings.
- `telegram.config`: the Telegram API key.
- `tdlib/` (and `tdlib-<account>/` for more accounts): the Telegram session, messages cache and downloaded files.
- `discord.token`, `discord_pins.json`: the Discord session and your pinned Discord chats.

**`tdlib/` and `discord.token` give full access to your accounts. Never share them and don't put them in Dropbox.**
*Log out* on an account page ends the session on Telegram's or Discord's side as well, and removes the files.

Coming from 0.3: settings, API key and Discord login carry over. You log in to Telegram once more, because TDLib can't read the old `telegram.session`.

## Using it

- **Sidebar.** Real friends are at the top: people you sent something to in the last 14 days (adjustable). The others are under *Acquaintances*, then the groups. When both networks are on, each chat says which network it is.
  Right-click a chat to pin it or (Telegram) mute it.
- **Message window.** Time and name in columns, the markers `===`, `-->|` and `|<--` as in ChatZilla, and a *new messages* line where you left off. Scroll up for older messages.
  Right-click a message to reply, react, edit, delete, pin or copy it. Photos and stickers show in the conversation; click another attachment to download and open it.
- **Tabs at the bottom.** They change colour on activity and mentions. Middle-click closes a tab; what a double-click does is set in *Preferences*.
  Right-click a tab to pin it, or to close the other tabs or the tabs to the right. Half-typed messages are kept per tab.
- **Input line.** Enter sends, Shift+Enter starts a new line, ↑ edits your last message, Esc cancels a reply or edit.
  `/silent text` sends without a notification, `//text` sends a text that starts with `/`, `/close` closes the tab and `/help` lists the commands.
- **Look.** Colour schemes Default, Dark and Light, text size (Ctrl++ and Ctrl+-), font and timestamp format in *Preferences*; *View* has the rest.

Useful keys: Ctrl+O opens a chat, Ctrl+PgUp and Ctrl+PgDn switch tabs, Ctrl+Shift+U goes to the next unread tab, Ctrl+W closes a tab, Ctrl+Shift+A shows archived chats, Ctrl+Shift+Y opens the accounts.

## Language

The interface is in English or Dutch. With *Automatic*, MultiZilla follows the system language; without a translation for it, it stays English.
The language changes right away. Want to translate MultiZilla? See [Translations](docs/development.md#translations).

## Licence

MultiZilla is licensed under the GNU GPL v3 or later (see `COPYING`).
The emoticons in `public/emoticons/emesene` come from [emesene](https://github.com/emesene/emesene) and are under the same licence.
Leaflet (`public/leaflet`) is under the BSD-2 licence (see the `LICENSE` file in that folder). Map data © OpenStreetMap contributors.
TDLib is under the Boost Software License 1.0.
