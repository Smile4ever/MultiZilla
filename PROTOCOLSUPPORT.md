# Protocol support

What each network can do, and how much of that MultiZilla supports today. For how to use these
features see the [README](README.md) and [docs/features.md](docs/features.md); for what changed
when, the [changelog](CHANGELOG.md).

| Sign | Meaning |
|---|---|
| ✅ | the network has it and MultiZilla supports it |
| 🟡 | partly supported (see the note in the cell) |
| ❌ | the network has it, MultiZilla doesn't yet |
| — | the network itself doesn't have it |

Plugins: Telegram (`plugins/telegram`, TDLib), Discord (`plugins/discord`, discord.com window or
a direct connection), Matrix (`plugins/matrix`, client-server API), IRC (`plugins/irc`, our own
client), Signal (`plugins/signal`, presage, as a linked device; experimental: it may work, or it may not).

## Accounts and connection

| | Telegram | Discord | Matrix | IRC | Signal |
|---|---|---|---|---|---|
| Log in | ✅ QR code, or phone number + code + two-step password | ✅ through the discord.com window | ✅ password or single sign-on (browser) | ✅ nickname, SASL password, TLS | ✅ QR code, linked to the phone |
| Several accounts at once | ✅ | ✅ | ✅ | ✅ one per server | ✅ |
| Reconnect by itself | ✅ | ✅ | ✅ | ✅ also to a next host | ✅ |
| Edit profile (name, bio, photo) | ✅ name, username, bio, photo | ✅ display name, bio, photo (`/photo`, Preferences) | ✅ display name (`/nick`) and photo (`/photo`): all a Matrix profile has | ✅ `/nick`; the real name in Preferences, and `/setname` while connected (IRCv3 `setname`) | ✅ name, bio and photo (`/nick`, `/bio`, `/photo`, Preferences) |
| Privacy settings, active sessions | ✅ | 🟡 active sessions (list, end one); privacy settings ❌ | ✅ sessions (devices): list, end one (confirmed with your password or single sign-on on the homeserver's own page); Matrix has no privacy settings beyond blocking | — | ✅ privacy (read receipts, typing, link previews, sealed sender indicators, who sees and finds your number), the same on the phone; linked devices listed (only the phone unlinks one, as with Signal Desktop) |
| Block people | ✅ | ✅ `/block`, from the member list and a message, list in Preferences | ✅ ignore list (`/block`, from the member list and a message), list in Preferences | — (server-side `/silence` on some networks) | ✅ from the member list and a message, list in Preferences, the same as on your phone |
| Log out / remove account | ✅ | ✅ | ✅ | ✅ | ✅ |

## Chats and history

| | Telegram | Discord | Matrix | IRC | Signal |
|---|---|---|---|---|---|
| Chat list | ✅ people, groups, channels | ✅ DMs, servers with their channels | ✅ rooms and direct chats | ✅ channels and private chats | ✅ people and groups |
| History | ✅ whole history | ✅ whole history | ✅ whole history | ✅ from the server with IRCv3 `chathistory` (Ergo, soju); elsewhere what this computer kept (the last 500 messages per chat, across restarts) | ✅ since linking, and from the phone when you choose *Transfer message history* while linking |
| Search in history | ✅ | ✅ | ✅ the homeserver's search (unencrypted rooms) | — | ✅ in what this computer keeps |
| Unread and mention counters | ✅ | ✅ | ✅ | ✅ (counted by MultiZilla) | ✅ |
| Read receipts | ✅ | — | ✅ | ✅ between your own clients: IRCv3 `read-marker` (`MARKREAD`) | ✅ sent when on in Signal; read here = read on the phone |
| Typing notifications | ✅ | ✅ | ✅ | ✅ IRCv3 `+typing`, where the server passes it on | ✅ both ways |
| Drafts synced with other apps | ✅ | — | — (Element keeps drafts per device) | — | — |
| Folders | ✅ Telegram's own folders | 🟡 a folder per server; Discord's own server folders ❌ | ✅ spaces: a folder per space | — (MultiZilla: a folder per server) | — |
| Archive | ✅ | — | — | — | ✅ the same on the phone (Signal's storage) |
| Pin chats | ✅ | — | ✅ favourites (as Element) | — | ✅ at most four, the same on the phone |
| Mute chats | ✅ | ✅ | ✅ (push rule, as Element) | — (MultiZilla-only) | ✅ the same on the phone |
| Join from a directory | ✅ public groups and channels | 🟡 invite links | ✅ public rooms per server | ✅ `LIST` | — |
| Invitations | ✅ invite links | ✅ invite links | ✅ shown, `/join` accepts; `/invite` people | ✅ `/invite` | ✅ `/invite` people; invite links made and copied, `/join` by one (in at once, or a request an admin approves) |
| Threads / forum topics | ✅ topics, channel comments | 🟡 threads you are in, as chats under their channel (connected directly); forum channels ❌ | 🟡 thread messages in the room, as answers to the thread's first message; replying to one stays in the thread | — | — |
| Stories | ✅ | — | — | — | 🟡 watched (pictures and videos, in Chat › Stories); posting one ❌ |

## Messages

| | Telegram | Discord | Matrix | IRC | Signal |
|---|---|---|---|---|---|
| Send and receive text | ✅ | ✅ | ✅ | ✅ (cut into lines, flood-safe pace) | ✅ |
| Formatting | ✅ | ✅ markdown | ✅ HTML | ✅ bold, italics, underline, strike, monospace | ✅ bold, italics, strike, monospace, spoiler |
| Mentions | ✅ | ✅ | ✅ | ✅ (nick in the text) | ✅ `@name` of a group member |
| Reply | ✅ | ✅ | ✅ | ✅ IRCv3 `+draft/reply` | ✅ |
| Edit | ✅ | ✅ | ✅ | — (no IRCv3 specification) | ✅ |
| Delete | ✅ | ✅ | ✅ | ✅ IRCv3 `message-redaction` (Ergo), elsewhere only here | ✅ for everyone or only here |
| Reactions | ✅ | ✅ | ✅ shown, sent and taken back | ✅ IRCv3 `+draft/react` where the server has message tags (elsewhere IRC has none: a short message) | ✅ |
| Forward | ✅ | ✅ | ✅ as a copy, as Element does | — (MultiZilla sends a copy) | ✅ as a copy, as Signal's apps do |
| Pin messages | ✅ | ✅ | ✅ (pinned events, as Element) | — | ✅ |
| Polls | ✅ incl. quizzes | ✅ | ✅ (no quizzes: Matrix has none) | — | ✅ (no quizzes: Signal has none) |
| Scheduled messages | ✅ | — | — | — | — |
| Silent messages | ✅ | ✅ `/silent` or `@silent` | — | — | — |
| Disappearing messages | ✅ `/autodelete` | — | — | — | ✅ `/autodelete`, for people and groups; messages disappear here too |
| Bot buttons | ✅ | 🟡 link buttons and the bot's own buttons; select menus ❌ | — | — | — |
| Location, contact | ✅ | — | ✅ location; contacts: — | — | 🟡 contacts shown; location — |

## Photos, videos and files

| | Telegram | Discord | Matrix | IRC | Signal |
|---|---|---|---|---|---|
| Receive photos, videos | ✅ | ✅ | ✅ (by themselves up to 10 MB) | — | ✅ (by themselves up to 10 MB) |
| Receive files | ✅ | ✅ | ✅ | ✅ DCC SEND on a click, also passive DCC | ✅ on a click |
| Send files | ✅ | ✅ up to 10 MB (Discord's limit without Nitro) | ✅ up to what the homeserver allows | ✅ DCC SEND to a person; passive DCC behind a router | ✅ up to 100 MB |
| Voice messages: play / record and send | ✅ / ✅ | ✅ / ✅ | ✅ / ✅ | — | ✅ / ✅ (Ogg Opus; whether Signal on an iPhone plays it is untested) |
| Stickers: show / send | ✅ / ✅ | ✅ / ✅ this server's, Discord's own packs (others need Nitro) | ✅ / ✅ image packs (MSC2545, as Cinny, FluffyChat, Nheko): yours, rooms' you chose, this room's | — | ✅ / ✅ installed packs and packs seen in chats |
| GIFs: show / send from the picker | ✅ / ✅ | ✅ / ✅ trending and search, as Discord's picker | ✅ / — (Matrix has no GIF search) | — | ✅ / ❌ (Signal's GIF search through its own proxy) |
| Shared media of a chat | ✅ | ✅ | ✅ | — | ✅ |

## Groups and moderation

| | Telegram | Discord | Matrix | IRC | Signal |
|---|---|---|---|---|---|
| Member list | ✅ | 🟡 group DMs, and a server channel's first hundred with who is online (connected directly) | ✅ with roles (power levels) | ✅ owners, ops, voices (`PREFIX`) | ✅ |
| Topic / description in the header | ✅ | ✅ | ✅ | ✅ | ✅ |
| Change topic, title | ✅ | ✅ | ✅ | ✅ `/topic` | ✅ and the group's photo (Manage) |
| Kick, ban, unban | ✅ | ✅ | ✅ | ✅ | ✅ |
| Op / deop (admin rights) | ✅ | ✅ (roles) | ✅ power level 50 | ✅ | ✅ |
| Create a group or channel | ✅ | 🟡 group DMs (*New group*); a server ❌ | ✅ rooms (*New group*) and direct chats (`/query @name:server`) | ✅ (by joining a new channel) | ✅ groups (*New group*): people whose profile you have join at once, others are invited |
| Add people to a group | ✅ | ✅ to a group DM (+ in the member list, `/invite`) | ✅ invite (+ in the member list, `/invite`) | ✅ `/invite` | ✅ invited, they join once they accept |
| Who is it? (`/whois`) | ✅ | ✅ | ✅ | ✅ real name, host, account, idle, away | ✅ name, number, about, groups in common |
| Modes, ban list, raw commands | — | — | — | ✅ `/mode`, `/bans`, `/quote` | — |

## Presence and calls

| | Telegram | Discord | Matrix | IRC | Signal |
|---|---|---|---|---|---|
| Online status of others | ✅ | ✅ | ✅ presence, where the homeserver has it on | ✅ `MONITOR`/`ISON`, `away-notify` | — |
| Own away status | ✅ (online/offline) | ✅ | ✅ `/away`, `/back` | ✅ `/away`, `/back` | — |
| Notify when someone comes online | ✅ | ✅ | ✅ | ✅ | — |
| CTCP (VERSION, PING, TIME) | — | — | — | ✅ | — |
| Voice and video calls | 🟡 one to one, with sound (tgcalls' protocol of our own over webrtc-rs; experimental): no video, no group calls, no reflectors | 🟡 in Discord's own window | ❌ | — | 🟡 one to one and in groups, with sound and video (RingRTC and Signal's call server; the camera from the window); no screen sharing, no call links |

## Security

| | Telegram | Discord | Matrix | IRC | Signal |
|---|---|---|---|---|---|
| Transport encryption | ✅ MTProto | ✅ HTTPS / WSS | ✅ HTTPS | ✅ TLS (optional on the server's side) | ✅ |
| End-to-end encryption | ✅ secret chats, started with `/secret` | — (only calls) | ❌ encrypted rooms show only that a message came | — | ✅ always |

## Network-specific extras MultiZilla supports

- **Telegram**: bots and inline commands, chat folders, archive, stories, forum topics,
  scheduled messages, polls and quizzes, drafts synced across devices, privacy settings,
  active sessions.
- **Discord**: servers with folded channels, roles, polls, bots' buttons, direct connection
  without the web app (experimental), calls through Discord's own window.
- **Matrix**: any homeserver, single sign-on, public room directory of any server, muting as
  a push rule that Element sees too, voice messages as Element sends them (waveform), roles
  from power levels, sticker packs (MSC2545), ending sessions with the homeserver's own
  confirmation page.
- **IRC**: IRCv3 (SASL, message tags, server-time, multi-prefix, away-notify, MONITOR, batch,
  chathistory, echo-message, read-marker, message-redaction, typing, setname),
  005 ISUPPORT (PREFIX, CHANTYPES, CASEMAPPING, CHANMODES), several hosts per server,
  `irc://` and `ircs://` links, text in Latin-1/Windows-1252, DCC SEND both ways (also passive).
- **Signal**: linked device as Signal Desktop is, typing both ways, formatting both ways, polls, pinned
  messages, group management (name, description, photo, members, admins, timer, invite link) with the
  changes others make shown as Signal says them, privacy settings and archive, pins and mutes kept
  in Signal's storage service for all your devices.

## Most wanted gaps

From the tables above, the largest ones per network:

- **Telegram**: video calls and group calls; calls through Telegram's own relays (reflectors).
- **Discord**: forum channels, all threads of a channel, the whole member list of big servers,
  privacy settings, Discord's own server folders, creating a server, bots' select menus.
- **Matrix**: end-to-end encryption, calls, threads in a view of their own.
- **Signal**: posting stories, sending GIFs from the picker, sending contacts, screen sharing,
  call links.

Checked against the plugins' code on 2026-12-24. When a plugin gains or loses a feature, update
this file together with `docs/features.md`.
