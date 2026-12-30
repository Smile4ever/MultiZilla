# Features

What MultiZilla can do, by area. How to use it is in the [README](../README.md); changes per version are in the [changelog](../CHANGELOG.md).
Not every network can do everything: see [Per network](#per-network) at the end.

## Accounts and setup

- Settings wizard: language, which networks (Telegram, Discord, Matrix, Signal, IRC, or more than one), look, friends
- *MultiZilla › Add an account…*: every kind of account in one dialog (Telegram, Discord, Matrix, Signal, IRC, plugins), connected at once; a plugin's form comes from its plugin.json
- Preferences in a tab of their own, with the accounts in it, no dialogs on top of dialogs; questions appear as a small popup over the conversation, errors and other messages as a bar above the input line
- Telegram login inside Preferences: a QR code to scan with your phone (MultiZilla's API key built in; a build without it asks for your own key first) (or phone number, code and two-step password)
- Several Telegram accounts, all connected at the same time: their chats share the list, each has its own page in Preferences (also `/account`); remove one (logged out at Telegram too)
- Discord login through the real discord.com window; token kept in `plugin-data\dc`
- Several Discord accounts at once (*Add an account… › Discord › Add one more account*), each with its own login window, page in Preferences and folders in the chat list
- Discord directly, without the web app once logged in (experimental, on by default; Preferences › Discord): far less memory
- Matrix login via the browser (single sign-on) or with Matrix ID and password; more than one Matrix account side by side
- IRC servers in Preferences: host, port, TLS, nickname, channels, SASL password; several servers, reconnecting by itself
- Account pages show name, @username, phone number or e-mail, and live connection state
- Edit profile: name, username, bio, photo (also `/nick`, `/bio`, `/username`, `/photo`); Discord: display name, bio and photo
- Privacy settings (exceptions from the Telegram app are kept), active sessions, blocked people (`/block`, `/unblock`, `/blocked`)
- Blocking someone from the member list or a message's menu (Telegram, Discord, Matrix); on Discord the list of blocked people follows what you block in Discord's own app

## Window

- Menu bar: MultiZilla, Chat, Edit, Contacts, View, Tabs, Help; everything reachable from the keyboard
- Sidebar: friends, acquaintances, groups; network tag; sidebar left or right; draggable divider; stories ring
- Chat folders: Telegram's own folders (per account), Discord DMs, each Discord server, each IRC server, and every Matrix account or plugin
- The chats you use most at the top of the *MultiZilla* tab (opening and writing count; recent use more than old)
- The *MultiZilla* tab's header: every plugin in use with its version, connected or not, and as whom; each line in the tab labelled with who said it (MultiZilla or a plugin, with its version)
- Tabs: activity colours, middle-click, double-click action, pin tab (a pinned one closes from its menu), close others / to the right / all, move, select several, next unread, closing tabs you haven't looked at for a while
- Back and forward through the tabs you looked at, as in a browser: buttons left of the tabs (right-click one for the list of steps, to jump several at once), Alt+← / Alt+→, the mouse's side buttons
- Drafts per tab, synced with your other Telegram apps
- Telegram calls with one person, with sound (experimental): 📞 in a person's chat or `/call`; a call coming in rings in the call bar (*Answer*, *Decline*, then *Mute*, *Hang up*). MultiZilla speaks the call protocol of Telegram's own apps (tgcalls 7.0.0 to 9.0.0) through Telegram's STUN and TURN servers, with the default microphone and speakers and echo cancelling (AEC3). No video, group calls or Telegram's own relays (reflectors) yet; not on Android yet
- Colour schemes (Default, Dark, Light) and themes of your own in Preferences › Themes ([themes.md](themes.md)); text size for the whole window, font, timestamp format, chat header on or off in Preferences › Appearance
- Eleven languages (English, Dutch, German, French, Spanish, Italian, Portuguese, Polish, Russian, Turkish, Chinese), switched without restart
- Windows: starts when you sign in (on by default, Preferences › General)
- System tray icon with a red dot for unread messages, unread count on the taskbar button; minimise or close to the tray; menu with next unread, notifications, quit
- Notifications for private messages and mentions (for groups and channels optionally every message, also per group), bundled per chat, with the sender's photo; clicking one opens the chat. Windows' own notifications or MultiZilla's own small window. Messages you already read elsewhere give none, and a chat's notification goes away once you read it, here or on another device
- Keywords (`/stalk`, `/unstalk`, Preferences › Keywords); notify when someone comes online (`/notify`)
- emesene emoticons (Preferences › Appearance), large emoji-only messages
- Tab completion of names in the input line
- Spell checking: on Windows the Windows spell checker (a language per message, suggestions, add to dictionary), on macOS and Linux the WebView's own
- Web engine on Windows: WebView2, or Servo (experimental; Preferences › General › Web engine, restart from there)
- Demo mode (`--demo`)
- Log file (Help › Open log file)

## Messages

- ChatZilla columns, `===`, `-->|`, `|<--`, *new messages* line, collapsing consecutive messages
- Telegram formatting, Discord markdown, Matrix's formatted messages and IRC's bold/italics codes (plugins can send formatting too); typing `**bold**`, `__italic__`, `` `code` ``, `~~strike~~`, `||spoiler||`, `[text](link)`
- Send, reply (also by clicking the time), edit, delete, react, copy text
- Hover bar with quick reactions, Reply and a menu with everything else
- Forward (to another network as a copy), copy a link in a message or the link to the message, save attachment as…
- Keep messages others delete, in light grey
- `/silent`, `//text`, `/me` and many more commands (`/help` lists them); on Discord also `@silent` at the start
- `/autodelete 1d|1w|30d|off`: messages in a Telegram chat disappear after that time
- Scheduled messages (`/schedule`, `/scheduled`: send now or delete)
- Polls: voting, multiple answers, quizzes, retracting, stopping; `/poll` (Discord polls too)
- Bot buttons (Telegram); on Discord link buttons and a bot's own buttons
- `/location` (coordinates, or an address via OpenStreetMap after you confirm), `/contact`
- Read receipts, "… is typing", unread and mention counters, older messages by scrolling up, jumping to a replied message
- Pin and unpin messages and chats; mute and unmute

## Photos, videos and files

- Photos, stickers and previews in the conversation; albums laid out together
- Videos play in the chat itself after a click
- Viewer for photos, videos, GIFs and PDFs with ← → browsing; Telegram videos play while they download
- Shared media: photos and videos, files, links, music, voice messages
- Voice messages with waveform and a mini player; recording (Ctrl+R, `/record`), sent as Ogg/Opus with a waveform
- Sending attachments: button, drag and drop, paste
- Emoji, sticker and GIF picker (Ctrl+E): Telegram's installed stickers and saved GIFs; on Discord the server's stickers, Discord's own packs and GIF search; on Matrix the image packs (MSC2545) that Cinny, FluffyChat and Nheko keep: yours, the rooms' you chose and the room's you are in; on Signal installed sticker packs and those seen in chats
- Warning before opening a received program or script

## Finding and organising

- Open a chat (Ctrl+J), with archived chats when asked
- Search in all chats (Ctrl+Shift+F, `/search`) and in one chat's whole history (Ctrl+F); a result jumps to the message
- Archive and unarchive (`/archive`), the archive behind *► Archived (n)* (Ctrl+Shift+A)
- Groups not opened for a while (four weeks, adjustable) behind *► Rarely read (n)*; a mention or keyword brings one back
- Discord channels folded under their server in the chat list; right-click a server or *Rarely read*: mark all as read, mute or unmute all
- Forum topics (`/topics`), each in its own tab; channel comments
- Save a conversation as a text file (Ctrl+S, `/save`): the loaded messages or the whole history

## Groups and contacts

- Header with members, online, admins, link, pinned message (click to jump), description (click to read all)
- Member list with roles and online status
- New group or channel, managing it (panel, or `/invite`, `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/title`, `/topic`, `/link`)
- *Chat › New group* also makes a Discord group DM or a Matrix room; + in the member list adds people to a Discord group DM or a Matrix room
- Active sessions on the account page for Discord and Matrix, where you end one (Matrix asks you to confirm it's you, with your password or single sign-on, in a window of the homeserver's own); Signal lists your linked devices there (only the phone unlinks one)
- *Chat › Join a group or channel…*: search Telegram's public groups and channels by name, an IRC server's channel list or a Matrix server's public rooms, or paste an invite link (Telegram or Discord); a click joins
- `/join` (asks first; invite links too), `/add`, `/whois`, `/query`, `/names`, `/list`; unknown commands go to bots and groups
- Stories of contacts and channels
- Google Contacts import (CSV and vCard), linked friends show address, birthday, work and e-mail; the friends map

## IRC

- Channels among the groups, private chats among the friends, a folder per server
- Join a group or channel: the server's channel list with a search on name and topic; a click joins
- `/join` (also `#channel key`), `/part`, `/nick`, `/msg`, `/me` (a real action), `/whois`, `/names`, `/quote` (a raw line), `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/topic`
- Leaving a channel asks whether to open it again at the next start; taking a channel out of a server's settings closes it
- `/away` and `/back`, `/ctcp nick VERSION|PING|TIME` (PING shows the lag), `/notice`, `/mode` (in a channel: that channel's modes), `/bans`, `/setname <real name>` (IRCv3 setname; the real name itself is set per server in Preferences); any other /command in an IRC chat goes to the server as it is (`/who`, `/motd`, …), and the server's answer appears in the *MultiZilla* tab
- WHOIS with real name, user@host, account, server, channels, idle time and away message
- Member list with owners, operators and voices as the server names them (005 PREFIX), kept up to date when modes change; away people show as offline; the channel topic in the header, and on joining a line with the topic and who set it
- Mode changes, kicks (with reason) and, when wanted, joins, parts and quits (with their reason) as lines in the channel
- Reactions: on servers with IRCv3 message tags (Ergo and others) as real reactions (`+draft/react`), shown and sent, also taken back; elsewhere (Libera, OFTC) a reaction goes out as a short message, `nick: 👍`
- Joins and parts hidden unless you want them (Preferences › Networks & accounts › IRC); server messages in the *MultiZilla* tab
- Text in another encoding than UTF-8 (Latin-1, Windows-1252 from older clients) shows correctly instead of breaking the connection
- Long messages are cut at a space into lines that fit, a long `/me` too; lines go out at a pace servers accept (5 at once, then one every 2 seconds), so pasting many lines doesn't get you thrown out for flooding
- What the server tells about itself (005: PREFIX, CHANTYPES, CASEMAPPING, CHANMODES) is used: `Nick[a]` and `nick{a}` are the same person on most networks
- IRCv3 where the server has it: SASL, message tags (reactions, replies), server-time (a bouncer's playback with the right times), multi-prefix, away-notify, echo-message (your messages from another client of yours show too), typing both ways (`+typing`), read markers shared with your other clients (`MARKREAD`), deleting a message for everyone (`REDACT`), changing your real name while connected (`setname`)
- `/notify nick` (or right-click a private chat): a notification when that person comes online, via the server's MONITOR or ISON every minute; private chats show who is online
- irc:// and ircs:// links open the channel or person in MultiZilla, or *Add an account* filled in for a new server; on Windows the installer asks whether MultiZilla should open them (*Preferences › IRC* switches it)
- Several hosts for one server, separated by commas (`irc.example.org, irc2.example.org`): when one can't be reached, the next is tried
- Answers to CTCP VERSION, PING, TIME and CLIENTINFO (at most one every 2 seconds); a file offered with DCC SEND shows in the chat and a click receives it, also with passive DCC; files sent in a private chat (📎, drag and drop) go with DCC SEND, as passive DCC when this computer is behind a router
- History from the server where it keeps one (IRCv3 chathistory: Ergo, soju), when opening a chat and scrolling up; elsewhere the last 500 messages per chat that this computer kept, also across restarts (*Preferences* can switch that off)

## Matrix

- A plugin that comes with MultiZilla, without end-to-end encryption (encrypted rooms show only that a message arrived)
- Log in via the browser (single sign-on: GitHub, Google, Apple, …, in a window of MultiZilla's own) or with Matrix ID and password; the session is kept, the password not
- Rooms among the groups, direct chats among the friends; history, replies, editing, deleting, reactions (shown, also in history, and taken back), read receipts, typing both ways
- Photos and stickers in the conversation (downloaded by themselves up to 10 MB); videos, voice messages, audio and files open with a click
- Sending files and pictures (📎, drag and drop, paste) with a caption, and voice messages with a waveform, as Element does; up to what the homeserver allows
- Member list with owners and admins (power levels), room topic and pinned message in the header; `/whois`
- Managing a room: `/kick`, `/ban`, `/unban`, `/op`, `/deop` (a member by name or Matrix ID), `/topic`, `/title`, `/invite @name:server`, pinning messages; `/nick` changes your display name
- Mute and unmute rooms (a push rule, so Element and other apps see it too); a mention still comes through
- Pin a room to the top of the list: Element's favourites, both ways
- Online status of people in direct chats and the member list (where the homeserver shares it), `/notify`, and `/away [text]`, `/back`
- Search with the homeserver (Ctrl+Shift+F, Ctrl+F in a room; unencrypted rooms), shared media of a room
- `/query @name:server` opens the direct chat with someone, or starts one; `/block` puts them on your ignore list
- `/location` sends a location (shown as a map link), `/photo` changes your avatar
- Polls as Element makes them: shown with their votes, voted on (also several answers), taken back and ended; `/poll` makes one
- Spaces as folders: the rooms of a space stand together under its name in the folder list, and the space itself is no chat
- More than one Matrix account side by side (`matrix`, `matrix-2`, …)
- Join a group or channel: the public rooms of the homeserver (or another server), with search
- `/join #room:server`; invitations in the *MultiZilla* tab

## Signal

Experimental: it may work, or it may not.

- Linked to Signal on your phone as one of its devices, as Signal Desktop is: *Add an account › Signal* shows a QR code to scan in Signal › Settings › Linked devices
- People and groups as chats, with the history kept on this computer since linking; messages from your phone too
- Messages from before linking: choose *Transfer message history* on the phone while linking, and the phone hands its chats over (files older than 45 days excepted, as in Signal Desktop)
- Read receipts when they are on in Signal on your phone; what you read here is read on your phone too, and the other way round
- Send, reply, edit, delete (for everyone or only here), react; bold, italics, strikethrough, monospace and spoilers both ways; mentions both ways (`@name` of a group member)
- Pictures, GIFs and stickers shown in the chat (downloaded by themselves up to 10 MB); other files on a click
- Sending files and pictures (📎, drag and drop, paste, `/files`), up to 100 MB each, with a caption
- Voice messages: played, and recorded with ● and sent as Signal's apps send them
- Disappearing messages: `/autodelete 1d`, `1w`, `off` for a person or a group; disappearing messages go from here too when their time is up, from when you read them
- Polls (`/poll`): shown with their votes, voted on, taken back and ended; pinned messages both ways, the newest in the header; shared contacts shown as a card
- Groups: *Chat › New group*, joining by an invite link (`/join https://signal.group/#…`, or a request an admin approves), name (`/title`), description (`/topic`), photo (Manage), `/kick`, `/ban`, `/unban`, `/op`, `/deop`, `/invite`, an invite link (Manage), leaving; what others change shows as Signal says it ("Ann added Bob")
- Search in the messages kept on this computer, and a chat's shared media; `/whois`; your profile: name (`/nick`), about (`/bio`) and photo (`/photo`), also on its page in Preferences
- Privacy on its page in Preferences, as in Signal › Settings › Privacy and kept with Signal for all your devices: read receipts, typing indicators, link previews, sealed sender indicators, who sees your phone number and who finds you by it; your linked devices are listed there too
- Typing shown both ways; `/query name` opens a chat with a contact
- Blocking people and groups (member list, a message's menu, `/block`), the same list as on your phone, with the blocked people in Preferences; stickers from your installed packs and from packs seen in chats in the picker
- Group calls: 📞 or `/call` in a group starts the group's call or joins it, with the camera through 📹 or `/call video`; a group call ringing you rings in the call bar. The bar says who is in the call, and the cameras that are on show as tiles under it with their names. "… is in the group call" in the chat says a call is going on
- Calls with one person, with sound and video: 📞 or `/call` for sound, 📹 or `/call video` for video; a call coming in rings in the call bar (*Answer*, for a video call also *Sound only*, *Decline*, then *Mute*, *Camera*, *Hang up*). A video call shows the other side's camera under the bar and yours small in its corner; the camera button turns yours on or off during any call. It goes through Signal's own RingRTC with the default microphone and speakers; the camera is the one Windows offers the window (it asks permission the first time)
- Archiving, pinning (at most four, as on the phone) and muting chats, from a chat's menu, `/archive`, `/pin` and `/mute`: kept in Signal's storage for all your devices, so the phone shows the same, and what you change on the phone shows here
- Stories of people and groups (pictures and videos of the last day) in *Chat › Stories*, with Telegram's
- More than one Signal account side by side (`signal`, `signal-2`, …)

## Plugins

- Other networks as separate programs that speak JSON lines ([plugins/README.md](plugins/README.md)); Telegram, Discord, IRC, Matrix and Signal use the same protocol (built in); a network needs no change to MultiZilla: its login form, QR code and rooms come from its plugin.json and events
- Feature plugins (`"type": "feature"`): commands for the input line, a look at new messages on every network, lines in a chat only you see, notifications

## Packaging

- `npm run tauri build` for Windows (NSIS), macOS (app, DMG) and Linux (AppImage, .deb, .rpm)
- Quick build for testing on Windows (`tools\build.bat`)
- CI workflow that tests and builds on every push (`.github/workflows/ci.yml`)
- Android APKs (`tools/build-android.mjs`), experimental: it may work, or it may not. Notifications ask for Android's permission at the start; a foreground service with a quiet notification keeps MultiZilla and its connections running in the background
- Flatpak (`tools/flatpak.sh`, from the .deb; not yet for Flathub)
- Screenshots for the documentation from demo mode (`tools/screenshots.mjs`)

## Per network

Discord, Matrix and IRC can do less than Telegram.

A fuller table, with Signal and with what each network has but MultiZilla doesn't support yet, is in [PROTOCOLSUPPORT.md](../PROTOCOLSUPPORT.md).

| | Telegram | Discord | Matrix | IRC |
|---|---|---|---|---|
| Several accounts at once | yes | yes | yes | yes (one per server) |
| History | whole history, searchable | whole history, searchable | whole history, searchable (unencrypted rooms) | from the server with IRCv3 chathistory, otherwise the last 500 per chat kept on this computer |
| Formatting | yes | yes | yes | bold, italics, underline, strike, monospace |
| Edit, delete, react | yes | yes | yes | delete with IRCv3 message-redaction; react: IRCv3 reactions where the server supports them, otherwise a short message |
| Files, voice messages | yes | yes (up to 10 MB) | yes | files with DCC (also passive) |
| Polls | yes | yes | yes (no quizzes) | no |
| Stickers, GIFs from the picker | yes | yes | stickers (image packs); Matrix has no GIF search | — |
| Scheduled messages | yes | no | no | no |
| Stories, forum topics, archive | yes | no | no | no |
| Bot buttons | yes | links and the bot's own buttons | — | — |
| Member list | yes | group DMs; servers: the first hundred (direct connection) | yes | yes |
| End-to-end encryption | secret chats, `/secret` starts one | — | no (encrypted rooms stay closed) | — |
| Calls | one to one, with sound (experimental) | in Discord's own window | no | — |

## Not yet

- Telegram: video calls and group calls
- Matrix: end-to-end encrypted rooms
- Signal: screen sharing, call links
- Signed packages (Windows, macOS)
- Flathub (a build from source without network)
