# MultiZilla

A Telegram app for your computer in the style of the classic chat client ChatZilla: tabs at the bottom, a sidebar with friends and groups, and a message window with time and name in columns.
You can also add your Discord account: Telegram and Discord chats then sit side by side in the same window (see [Discord](#discord)).
Runs on Windows, macOS and Linux.

![A group chat in MultiZilla](docs/screenshots/chat.png)

Want to work on MultiZilla itself (tests, translations, building packages)? See [docs/development.md](docs/development.md).

## Installing

You need Python 3.10 or newer.

**Windows**

```
pip install -r requirements.txt
```

Windows 10 and 11 already include the Edge WebView2 runtime. MultiZilla uses it for the message window and the viewer.

**macOS**

```
brew install portaudio libsndfile
pip3 install -r requirements.txt
```

**Linux (Debian/Ubuntu)**

```
sudo apt install libgtk-3-0 libwebkit2gtk-4.1-0 libnotify4 libportaudio2 libsndfile1 fonts-noto-color-emoji
pip install -f https://extras.wxpython.org/wxPython4/extras/linux/gtk3/ubuntu-24.04 wxPython
pip install -r requirements.txt
```

On other distributions, install the same libraries with your package manager. Pick the wxPython folder that matches your distribution, or let pip build wxPython itself (that takes a long time).

You can also run `pip install .` in this folder. That adds a `multizilla` command.

## Starting

- **Windows:** double-click `MultiZilla.pyw` to start without a console window.
- `python -m multizilla` starts with a console, so you see error messages (use `python3` on macOS and Linux).
- `python -m multizilla --demo` starts demo mode with made-up chats, without an account. A good way to try everything out.
- Error messages also go to a log file. You open it with *Help › Open log file*.
- The first time, a settings wizard helps you choose the most important settings. You can open it again later with *MultiZilla › Settings wizard…*.

## Logging in the first time

1. Create an app at <https://my.telegram.org/apps>. Platform: Desktop; you choose the name and short name.
2. Enter the `api_id` and `api_hash` in MultiZilla's window.
3. Enter your phone number (e.g. `+32470…`), then the code you get in the Telegram app, and your two-step verification password if you have one.

You can also put the key in a file `telegram.config`, in the settings folder:

```
api_id 1234567
api_hash 0123456789abcdef0123456789abcdef
```

**Never share your `api_hash` and never put it in a repository.** `.gitignore` already excludes `telegram.config`.

Where MultiZilla keeps its files:

| System | Settings, session and log file | Cache (images, files) |
|---|---|---|
| Windows | `%APPDATA%\MultiZilla` | `%LOCALAPPDATA%\MultiZilla\cache` |
| macOS | `~/Library/Application Support/MultiZilla` | `~/Library/Caches/MultiZilla` |
| Linux | `~/.config/MultiZilla` | `~/.cache/MultiZilla` |

**The file `telegram.session` gives full access to your account. Never share it and don't put it in Dropbox.**
*Log out…* in *MultiZilla › Accounts…* also revokes the session on Telegram's side.

## Discord

MultiZilla can show your own Discord account next to Telegram: your DMs, group DMs and the text channels of your servers.

> **Risk:** Discord doesn't allow other programs to use your account. Discord can block your account for it, without warning. Only use this if you accept that risk.

MultiZilla doesn't need an extra package for this. It opens the **real Discord web app** in a window and reads it out:

1. Open *MultiZilla › Accounts…* (Ctrl+Shift+Y: the *Accounts* pages of Preferences, one per network) and choose *Log in…* on the Discord page. A window with discord.com opens; log in there as usual (captcha, two-step verification and the QR code all work).
2. After you log in, the window hides itself and your Discord chats appear next to your Telegram chats. MultiZilla keeps the session (the token) in `discord.token` in the settings folder. **That file gives full access to your Discord account: never share it.** *Log out…* under Discord in *MultiZilla › Accounts…* removes it. *Show the Discord window* there brings up the Discord page MultiZilla runs in the background (for a captcha or a warning from Discord).

Because this drives Discord's own web app, it is harder for Discord to tell apart from a browser — but it is still against the rules, and it leans on Discord's internals, so a Discord update can break it. When that happens, MultiZilla says so.

How Discord fits in:

- DMs are among your friends, marked *Discord*. Someone counts as a real friend when they are on your Discord friend list and the DM was active in the last 14 days. Group DMs and server channels are among the groups, named *Server › #channel*.
- Each server is also a chat folder (*Discord: name of the server*), so you can show one server at a time. There is a folder with all your Discord DMs too.
- The first tab is called *MultiZilla* and shows both accounts; the status bar shows both connections.
- Sending, replying, editing (without a time limit), deleting, reactions (several per message, as in Discord), attachments, searching and "… is typing" all work.
- Not possible in Discord chats yet: scheduled messages, polls, sending files and voice messages, Telegram stickers, archive and chat folders of your own. Muting works through Discord's own settings.
- Attachments only download by themselves in DMs, up to 10 MB; on servers you click what you want to see.
- Pinning messages works as in Discord itself (in a server only where you may manage messages). Pinning a Discord chat (right-click › Pin) works too, but Discord has no pinned chats: MultiZilla keeps them itself (`discord_pins.json` in the settings folder), so they stay at the top here but not in the Discord app.
- Unread counts come from Discord's own "read" marks, so they follow what you read on your phone or in the browser too.


### The window

- **Sidebar.**
  - Real friends are at the top: people you sent at least one message to in the last 14 days. The others are below them under *Acquaintances*. MultiZilla works this out in the background at startup and remembers it in `friends.json` (in the settings folder).
  - You also see profile photos, or, as in Telegram, initials on a colour.
  - In groups, the member list shows each member's role (owner, admin, bot) and online status ("online" = online now or in the last 60 seconds).
- **Header.** At the top of the chat:
  - the profile photo, the name and the kind of chat;
  - the main facts (members, online, admins, link);
  - buttons such as *Shared media*;
  - the pinned message (click to jump to it) and the description (click to read all of it).
- **Message window.**
  - A column for time and name, and the markers `===`, `-->|` and `|<--` as in ChatZilla.
  - A *new messages* line shows where you left off.
- **Tabs at the bottom**, with an icon. They change colour on activity and mentions.
  - Middle-click closes a tab; what a double-click does is set in *Preferences*.
  - Right-click a tab to close all tabs, the other tabs or the tabs to the right of it (all tabs: Ctrl+Shift+W or `/closeall`).
  - Right-click › *Pin tab* puts a tab compactly at the front, with a line under it. Pinned tabs stay in place when you scroll through the other tabs, don't close by accident and come back after a restart.
  - Half-typed messages are kept per tab when you switch tabs.
- **Input line.**
  - `/commands` and Tab completion of names.
  - Enter sends, Shift+Enter starts a new line.
  - Spelling mistakes get a red wavy line; right-click shows suggestions.
- **Colour schemes** Default, Dark and Light, and an adjustable text size.

![The dark colour scheme](docs/screenshots/dark.png)

- From ChatZilla, in the *View* menu:
  - *Font*: Default, Serif, Sans serif or Fixed width;
  - *Timestamp*: date and time, time only, or time with seconds;
  - *Collapse consecutive messages*: when the same person sends several messages in a row within 5 minutes, the name appears only once (on by default);
  - *Friends and groups on the right*: the sidebar on the right instead of the left.

### Messages

Point at a message and a bar appears with quick reactions, *Reply* and a menu with everything else.

![The bar on a message](docs/screenshots/hover.png)

- Reply, react with emoji, edit, delete, forward, copy text or a link, and save attachments. You can also click the time or right-click a message.
- Messages someone else deletes can stay in light grey with "deleted" after them (Preferences). By default they disappear, as in Telegram.
- Send silently (`/silent text`, no notification for the recipient) and send later (`/schedule 18:30 text`, also `+30m`, `tomorrow 9:00` or `24/12 18:00`). `/scheduled` shows the scheduled messages; you can send them now or delete them.
- Polls.
  - Voting: click an option (with multiple answers: tick them, then *vote*). Right-click › *Retract vote*.
  - Create your own poll with `/poll Question? | option 1 | option 2`. `-m` allows multiple answers, `-o` makes it public and a `*` before an option makes it a quiz.
- Buttons under bot messages: click them. A link only opens after you confirm.
- Pin and unpin messages (right-click a message, or `/pinmsg`).
- Send a location with `/location 51.05, 3.72` or `/location address` (the address goes to OpenStreetMap after you confirm), and a contact card with `/contact name` (from Google Contacts or your Telegram friends).
- Read receipts (✓ and ✓✓), "… is typing", unread counters, and loading older messages by scrolling up.
- Drafts: a half-typed message also shows up in your other Telegram apps, and the other way round.
- Emoticons in the style of emesene (*View › Emoticons › emesene (classic smileys)*). Emoji and text smileys such as `:)` and `:D` become emesene emoticons; emoji without a counterpart stay system emoji. A message with only 1 to 3 emoji is shown large.

![A private chat with a voice message](docs/screenshots/private.png)

### Photos, videos and files

- Photos, stickers and previews of videos, GIFs and video messages are shown large in the conversation. A photo album is laid out neatly in rows.
- Click a photo, video or PDF to open it in the viewer.
  - Use ← and → (or ◀ ▶) to browse all photos and videos of the chat. Esc closes.
  - A video already plays while it is still downloading. For other files you see how far the download is, with speed and time left.
  - *External* opens the file in your own program, *Save…* saves it.

![A photo in the viewer](docs/screenshots/viewer.png)

- *Shared media* in the header shows all photos and videos, files, links, music and voice messages of a chat. When you come back from the viewer, you are still at the same place.

![Shared media of a group](docs/screenshots/shared.png)

- Voice messages and audio with a waveform, played right away, and a mini player to pause and seek.
- Record voice messages with *● Voice* (Ctrl+R or `/record`): click again to send, Esc cancels.
- Send attachments with the *Attach…* button, by dragging files in, or by pasting an image or files with Ctrl+V.
- Choose emoji, stickers and GIFs with the ☺ button (Ctrl+E or `/sticker`, `/gif`). An emoji goes into your message and the window closes (Shift+click to pick several); a sticker or saved GIF is sent right away.

![Choosing emoji, stickers and GIFs](docs/screenshots/picker.png)

- Before you open a received attachment that may be a program or script (`.exe`, `.bat`, `.js`, `.sh`, `.app`, …), MultiZilla asks whether you really want to.

### Finding and organising chats

- Open a chat with Ctrl+O (or Ctrl+J). Archived chats only show when you tick *Also archived chats*.

![Opening a chat with Ctrl+O](docs/screenshots/open.png)

- Searching:
  - in all your chats at once: *Edit › Search in all chats…* (Ctrl+Shift+F) or `/search text`. Click a result to go there;
  - in the whole history of one chat (Ctrl+F), not just in the loaded messages. Clicking a result jumps to the message and briefly highlights it.
- Telegram chat folders: choose a folder above the search box in the sidebar.
- Archive: right-click a chat › *Archive* (or `/archive`).
  - Archived chats sit at the bottom of the list behind *► Archived (n)*.
  - You show them by clicking that, with *View › Show archived chats* (Ctrl+Shift+A) or with `/archived`. Search always finds them.
  - This is Telegram's own archive, so it applies on all your devices.
- Mute chats: right-click › *Mute* (1 hour, 8 hours, 2 days or forever), or `/mute 8h` and `/unmute`. Muted chats are marked *muted* in the list.
- Forum groups: click *topics* in the header (or `/topics`); a topic opens in a tab of its own. Under channel posts there is *💬 comments*: click to read the comments and add your own.
- Save a conversation as a text file (Ctrl+S or `/save`): the loaded messages or the whole history, in the style of a ChatZilla log.

### Notifications

- Notifications for private messages and mentions, bundled per chat ("3 new messages in …").
- An icon in the system tray with a red dot and the number of unread messages. Muted and archived chats don't count.
  - Click it to bring MultiZilla to the front.
  - Right-click shows: next unread chat, notifications on or off, and quit.
  - In *Preferences* you choose whether minimising or closing (X) sends MultiZilla to the system tray.
- Keywords, like ChatZilla's stalk words: `/stalk word` (or *Preferences › Keywords*).
  - A message with that word is highlighted like a mention, the tab turns red and you get a notification.
  - `/unstalk word` removes it, `/stalk` shows the list.
- Notify when someone comes online, like `/notify` in ChatZilla.
  - `/notify Anna` turns it on or off (also via right-click on a friend).
  - You get a notification and a line in the Telegram tab. `/notify` shows the list.

### Groups, contacts and your account

- Create groups and channels (*Chat › New group…* or *New channel…*) and manage them: right-click › *Manage*, or IRC commands such as `/invite`, `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/title`, `/topic` and `/link`.
- Join a channel or group with `/join @name` or an invite link (t.me/+…); MultiZilla asks first.
- Add a contact by phone number: *Chat › Add contact…* or `/add +32470… Name`.
- Block and unblock people: right-click someone › *Block…*, or `/block`, `/unblock`, `/blocked`.
- Edit your profile: *MultiZilla › Accounts…* › *Edit profile…* (name, username, bio and profile photo), or `/bio`, `/username`, `/photo`.
- Privacy (who may see your last seen time, profile photo, phone number, …): *MultiZilla › Accounts…* › *Privacy…*. Exceptions you set in the Telegram app stay as they are.
- View and end active sessions: *MultiZilla › Accounts…* › *Active sessions* or `/sessions`.
- View stories from your contacts and channels: *Chat › Stories* or `/stories`.
- Several accounts: *MultiZilla › Accounts…* › Telegram › *Add account…*. One window guides you through phone number, code and (with two-step verification) password; the account you use now stays connected meanwhile. You switch there with the account list (or with `/account name`); one account is connected at a time. Each account has its own session file (`telegram-name.session`).
- `/whois` also shows the profile photo. Commands MultiZilla doesn't know (such as `/mybots`) simply go to Telegram in a bot or group chat. With `//` you always send a text that starts with `/`.

Type `/help` in the app for all commands and keyboard shortcuts.

## Preferences and language

You set everything in *MultiZilla › Preferences…*:

![Preferences](docs/screenshots/prefs.png)

The interface is in English by default. There is also a Dutch translation.
You choose the language in the preferences or in the settings wizard. With *Automatic*, MultiZilla follows the system language; without a translation for that language it stays English.
On Windows, the standard dialogs (Yes/No, open and save file) also use MultiZilla's language, if Windows has that language.
After changing the language, MultiZilla asks you to restart. For a different language just once: `python -m multizilla --lang nl`.

Want to translate MultiZilla? See *Translations* in [docs/development.md](docs/development.md#translations).

## Spell checking

MultiZilla uses the Windows spell checker, entirely locally: nothing goes to the internet.
- In *Preferences* you choose the languages. By default that is the Windows language.
- For each message, MultiZilla automatically takes the language with the fewest mistakes.
- The list only shows languages for which Windows has a dictionary.
- To add a language, go to *Settings › Time & language › Language & region* and add the language with the spell checking feature.

On macOS and Linux the input field does the spell checking itself, with the system's languages (on Linux via GTK and the hunspell/enchant dictionaries). Choosing a language per message isn't possible there.

## Google Contacts and the friends map

1. Go to <https://contacts.google.com>, choose *Export* and then *Google CSV* or *vCard*.
2. In MultiZilla, choose *Contacts › Import Google Contacts…* and open the file.

MultiZilla links contacts to your Telegram friends. It matches on phone number, or otherwise on name if that name occurs only once.
For a linked friend, the header shows the address, birthday, work and email address. Click the address to see it on the map.

*Contacts › Friends map* (Ctrl+Shift+K) shows all contacts with an address on an OpenStreetMap map:

- blue: Telegram friends;
- grey: other contacts.

Click a dot for the details and the *Open chat* link.

![The friends map](docs/screenshots/map.png)

To put addresses on the map, MultiZilla sends them once to OpenStreetMap's Nominatim, at most one address per second. The result is kept in `geocache.json`.
The contacts themselves are in `contacts.json`. Both files are in the settings folder, so not in Dropbox.
Importing again updates the contacts. *Remove imported contacts…* removes them again.

## Known limitations

- Composite emoji (families, skin tones, flags) only show the first character.
- Videos, GIFs and animated stickers don't play in the conversation itself: you see a still image with ▶, and a click opens them in the viewer.
- Not built in yet: secret chats and calls (including video calls and group calls).
- Several Telegram accounts work one at a time: switching disconnects the previous account. Next to it, one Discord account can be connected.
- Discord: no voice or video calls, threads and forum channels; sending files and voice messages aren't built in yet; custom emoji show as `:name:`.
- You can choose chat folders but not create or change them; do that in the Telegram app.
- macOS and Linux have only been tested automatically, not by hand yet.

## Licence

MultiZilla is licensed under the GNU GPL v3 or later (see `COPYING`). The emoticons in `multizilla/themes/emesene` come from [emesene](https://github.com/emesene/emesene) and are under the same licence.
Leaflet (`multizilla/web/leaflet`) is under the BSD-2 licence (see the `LICENSE` file in that folder). Map data © OpenStreetMap contributors.
