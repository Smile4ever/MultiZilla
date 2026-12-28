# Plugins: more chat networks, and more functionality

Every network of MultiZilla is a plugin program: Telegram, Discord, IRC, Matrix and Signal
come with it, in the `plugins` folder next to `multizilla.exe` (`plugins\telegram`,
`plugins\discord`, `plugins\irc`, `plugins\matrix`, `plugins\signal`; for Telegram see [telegram.md](telegram.md),
for Discord *Discord window* in [development.md](../development.md)). A plugin adds another network. It is a
program of its own, written in any language, and MultiZilla starts it and talks to it in JSON
over its stdin and stdout. Language servers in code editors work the same way. This design
has three consequences:

- When a plugin crashes, it does not take MultiZilla down. The plugin's network shows
  "not connected", and its page in Preferences › Networks & accounts can start it again.
- It does not matter whether the plugin is 32-bit or 64-bit. A 32-bit plugin can therefore
  load libpurple and the old Pidgin 2 protocol plugins, then pass their chats on to
  MultiZilla.
- A plugin needs no MultiZilla code and no Rust. The example plugin
  [`plugins/echo`](../../plugins/echo) is about 100 lines of Python and uses only the standard
  library.

Plugins that add menus, commands, buttons and views, plugins that are not a network, and
colour themes are planned: see [ui-and-themes.md](ui-and-themes.md).

IRC and Matrix are plugins like any other: programs written in Rust
([`plugins/irc`](../../plugins/irc), [`plugins/matrix`](../../plugins/matrix)) that speak exactly
the protocol below over stdin and stdout. They share a little plumbing with Discord
(`plugin.rs` in `crates/mz-core`). Together they are the most complete examples of a
plugin. IRC shows connection state, identity, chats that appear and disappear, member lists,
and `act` operations such as `join`, `query`, `nick` and `raw`. Matrix shows a plugin with a
login: its settings on the Plugins page, a session kept in `data_dir`, history with
`open_chat` and `load_older`, and edits and deletions.

Matrix and Signal show that a network needs nothing in MultiZilla itself: everything the
interface does differently for them comes from their `plugin.json` (`login` and `rooms`
below) and from events every plugin may send (`login` for a QR code). Signal
([`plugins/signal`](../../plugins/signal)) links to the phone as one of its devices through
presage and libsignal: the login is led by the plugin, which sends the QR code to scan.

**MultiZilla's own plugins are found, not listed.** Every folder in the repository's
`plugins/` with a `plugin.json` and a `Cargo.toml` is built (`tools/build-plugins.mjs`,
`tools/build-android.mjs`), translated (`tools/i18n.mjs`, which reads `plugin.json`'s texts)
and shipped (`src-tauri/build.rs` builds the Android list) like the others; the program is the
`[[bin]]` that `command` names. A plugin is a member of the shared workspace
(`plugins/Cargo.toml`) or has a `[workspace]` of its own (Signal: presage and libsignal come
from git with versions of their own). Anything MultiZilla finds next to `multizilla.exe` is
its own (`own()` in `plugins.rs`): started again after a crash, its id taken from the
settings folder. Adding a network is adding a folder.

Discord ([`plugins/discord`](../../plugins/discord)) has one privilege: `full_model`. It sends
chats and messages exactly as MultiZilla keeps them (`model.rs` in `crates/mz-core`: HTML,
media, reactions, polls, buttons) instead of the plain fields below, and keeps its own
history and unread counts, so MultiZilla stores nothing for it. Only plugins next to
`multizilla.exe` (put there by the installer) and built-in ones can have this: a plugin from
the settings folder can never put HTML in the window.
Its extra events are `chats` (a list) and `chats_reset`; every plugin may send `reaction`,
`typing` and `read`.

Telegram ([`plugins/telegram`](../../plugins/telegram)) goes one step further, which only
MultiZilla's own plugins next to `multizilla.exe` may do:

- **`"multi_net": true`**: one program for every account, each with a network of its own
  (`tg`, `tg-2`, `tg-3`, …). Its chat keys reach it whole (`"chat": "tg-2:123"`), and `act`
  without a chat names the network (`"net": "tg-2"`).
- **`ui` events**: `{"event": "ui", "name": "tg-auth", "payload": {…}}` is passed to the
  interface as the event `name` with that payload, as when the code was part of MultiZilla.
  Only a fixed list of names, and only about the plugin's own networks and chats.
- **`config`**: `{"event": "config", "values": {…}}` writes the plugin's own settings into
  its settings file (Telegram: `accounts`, `tg_nets`, …); MultiZilla sends
  them with `start`, and again with `config` when they change in Preferences.
  `{"event": "network", "net": "tg", "on": true}` switches the network on in `networks`.
- **`stream_mime`**: the type of a file that MultiZilla's video stream serves.

A crashed own plugin is started again by MultiZilla, at most three times in ten minutes.

## Where plugins live

A plugin is a folder that contains a `plugin.json`. MultiZilla looks for these folders in two
places when it starts:

1. `plugins` in the settings folder: `%APPDATA%\MultiZilla\plugins` on Windows and
   `~/.config/MultiZilla/plugins` on Linux. Preferences › Plugins › *Open the plugins
   folder* opens it.
2. `plugins` next to `multizilla.exe`, for plugins that come with an installation (on macOS
   `Contents/Resources/plugins`, on Linux `lib/MultiZilla/plugins`). Telegram, Discord, IRC,
   Matrix and Signal live here. The id of every plugin here (`tg`, `dc`, `irc`, `matrix`,
   `signal`, …) is refused in the settings folder.

If two plugins use the same id, the first one found is used. MultiZilla only looks for
plugins when it starts, so restart it after you add one.

A plugin in the settings folder does not run until the user says so. At the next start
MultiZilla asks *New plugin found: Echo 1.0*, with the plugin's description and folder:
*Activate* (or *Activate and add an account* for a plugin with `settings`, which then opens
its page), *Not now* (asked again at the next start) or *Don't activate* (not asked again; it
can still be switched on on its page). The first-start wizard lists every plugin instead, and
what is ticked there is the answer. Plugins next to `multizilla.exe` were put there by the
installer and start without a question.

Each plugin's settings are a file of their own, `plugin-data\<id>\config.json` in the
settings folder (`config.json` in the settings folder itself holds only MultiZilla's own).
MultiZilla writes it, never the plugin:

```json
{
  "enabled": true,
  "settings": { "nick": "Me", "shout": false },
  "version_seen": "1.0"
}
```

`enabled` is the answer above (missing: nobody decided yet), `settings` the values of the
fields below, and `version_seen` the version it last ran, so that MultiZilla can say in its
own tab when a plugin was updated. One more account of a plugin (`matrix-2`) also has
`"account_of": "matrix"`. MultiZilla's own plugins keep their own settings there too:
Telegram its accounts (its API key is in environment variables, never in the settings), IRC its `servers` and `joins`. A `config.json` of
MultiZilla 0.5 or older is split up this way at the first start.

To try the example, copy `plugins/echo` to `%APPDATA%\MultiZilla\plugins\echo`, restart
MultiZilla and choose *Activate*. Python must be installed and available as `python`.

## plugin.json

```json
{
  "id": "echo",
  "name": "Echo",
  "version": "1.0",
  "description": "What it is, shown in the settings wizard and on its page.",
  "command": ["python", "-u", "echo.py"],
  "settings": [
    { "key": "nick", "label": "Your name", "type": "text", "default": "Me" },
    { "key": "token", "label": "Access token", "type": "password" },
    { "key": "shout", "label": "Answer in capitals", "type": "checkbox", "default": false }
  ]
}
```

- **`id`**: the network's id. Chat keys become `<id>:<chat id>`. It must start with a
  lowercase letter, followed by lowercase letters, digits, `-` or `_`, up to 32 characters.
  `tg`, `dc`, `irc`, `all`, `net`, `home`, `plugin` and `plugins` are reserved, and so are
  Telegram's other accounts (`tg-2`, `tg-3`, …).
- **`command`**: the program and its arguments, as one string or as a list. The program runs
  with the plugin's folder as its working folder. If the first word names a file in that
  folder (`my-plugin.exe`), MultiZilla runs that file. Otherwise it searches the PATH, as it
  does for `python` or `node`. On Windows the program gets no console window.
- **`settings`**: the fields on the plugin's page in Preferences › Networks & accounts. A field's `type` is `text`
  (the default), `password`, `number` or `checkbox`. `help` is an optional tooltip.
  MultiZilla stores the values under `settings` in `plugin-data\<id>\config.json` and passes them
  to the plugin with `start`. If a setting is secret, such as a token, the plugin can keep it
  in its own data folder instead.
- **`webview`** (optional): the web pages the plugin may open in a window of its own, as
  `https://` addresses; a trailing `*` matches everything that starts with it. See
  *A window of its own* below.
- **`full_model`** (optional): see above; only honoured next to `multizilla.exe`.
- **`multi_net`** (optional): a network per account, see above; only with `full_model`, next
  to `multizilla.exe`.
- **`type`** (optional): `"network"` (the default) for a chat network, or `"feature"` for a
  plugin that adds functionality instead: see *Feature plugins* below. *Preferences › Plugins*
  lists the two kinds apart.
- **`commands`** and **`watch`**: for feature plugins only, see below.
- **`login`** (optional): how *Add an account* shows the plugin, see *Logging in* below.
- **`can`** (optional): what else it answers, for parts of the interface that ask every
  network: `"search"` (the search in all chats, `act` `search`), `"shared"` (a chat's shared
  media, `act` `shared`), `"away"` (`/away` and `/back`, `act` `away` with `args.away` and
  `args.text`), `"photo"` (`/photo`, `act` `set_photo` with `args.path`), `"call"` (📞 in a person's
  header and `/call`, see the `call` event), `"video_call"` (📹 and `/call video`, the camera
  button: video in the `call` event), `"group_call"` (📞 in a group's header too: `call`
  with a group's `chat`), `"archive"` (*Archive* in a chat's menu, as for Telegram: `act`
  `archive` with `args.on`), `"message_link"` (*Copy message link* in a message's menu: `act`
  `link` with `args.id` answers the link), `"group_photo"` (*Group photo* in Manage: `act` `set_photo`
  with the group's `chat` and `args.path`), `"stories"` (*Chat › Stories*: `act` `stories`
  answers a list of `{"chat"` (a whole chat key, `net:id`)`, "title", "photo", "unseen", "stories": [{"id", "date"}]}`,
  `act` `story` with `args.id` answers `{"id", "date", "caption", "media": {"kind", "path", "width", "height"}}`), `"profile"` (your name and bio on the plugin's
  page in Preferences: `act` `me_full` answers `{"name", "username"?, "bio"?}`, `set_name`
  with `args.name` and `set_bio` with `args.bio` change them; `/bio` sends `set_bio` too),
  `"sessions"` (your sessions there: `act` `sessions` answers a list of `{"id", "current",
  "app", "device", "location", "ip", "active", "can_end"?}`, `terminate` with `args.id` ends one;
  `"can_end": false` lists one without *End*, as Signal's other devices, which only the phone unlinks),
  `"privacy"` (who sees what, on the plugin's page in Preferences: `act` `privacy` answers a list
  of `{"key", "label", "value", "options": [{"value", "label"}]}`, labels translated as status texts,
  and `privacy_set` with `args.setting` (a `key`) and `args.level` (a `value`) changes one),
  `"new_group"` (*Chat › New group* for this network: `act` `new_group` with `args.title`,
  `args.description` and `args.users`, the user ids of private chats; answers the new chat's
  id), `"blocked"` (blocked people on the plugin's page in Preferences: `act` `blocked`
  answers `[{"user", "name"}]`, `block` with `args.user` and `args.on: false` unblocks),
  `"stickers"` (a *Stickers* tab in the picker: `act` `sticker_sets` answers
  `[{"id", "title", "thumb"}]`, `sticker_set` with `args.id` answers
  `[{"file", "emoji", "width", "height", "path"}]` (`path`: a file or https address, or `null`
  to show `emoji`), and `sticker` with the chosen one's fields as `args` sends it, answering
  the message as sent), `"gifs"` (a *GIF* tab: `act` `gifs` answers
  `[{"file", "width", "height", "duration", "thumb", "preview"}]`, `gif` sends one like
  `sticker`) and `"gif_search"` (a search field on that tab: `gifs` gets `args.query`, empty
  for what to show first). An `info` answer with `"can_add": true` puts + in that chat's
  member list, which sends `invite` with `args.names`. Examples: Matrix, Discord.
- **`rooms`** (optional): its groups and channels for *Join a group or channel* and `/join`,
  see *Rooms* below.

A field of `settings` may also have, for the form in *Add an account*: `placeholder` (grey
text in the empty field), `required: true`, `pattern` (a JavaScript regular expression the
value must match) and `invalid` (the sentence shown when it is empty or doesn't match).

### Logging in

*Add an account* lists every network plugin and makes its form from `plugin.json`: nothing in
MultiZilla knows a plugin by name. Without `login`, the form has every setting and one
*Connect* button. With it:

```json
"login": {
  "summary": "Matrix ID and password, or GitHub, Google … via the browser",
  "intro": "A paragraph above the form.",
  "ways": [
    { "label": "Log in via the browser", "help": "A line under the button.",
      "fields": ["homeserver"], "set": { "sso": true }, "defaults": { "homeserver": "matrix.org" } },
    { "label": "Log in with password", "fields": ["user", "password", "homeserver"], "set": { "sso": false } }
  ],
  "note": "Small print under the form.",
  "account": ["user", "sso"],
  "forget": ["password"],
  "single": false
}
```

- **`summary`**: the line next to its name in the list of kinds of account.
- **`ways`**: one button each, with the settings it shows (`fields`; a field an earlier way
  showed is not shown again), the settings it sets as they are (`set`) and those it fills in
  when empty (`defaults`). The button checks its fields (`required`, `pattern`), saves the
  settings, switches the plugin on and (re)starts it.
- **`account`**: the settings that, filled in, mean there is an account (default: any field
  but a checkbox). With an account already there, *Add an account* asks: one more account
  (`<id>-2`, …), or remove one and start over. **`single: true`** leaves out "one more".
- **`forget`**: settings emptied once the plugin reports `connected` (a password it no longer
  needs once it keeps a session).

A login the plugin leads itself, such as a QR code to scan with the phone, goes with the
`login` event (see *What the plugin reports*): *Add an account* and the plugin's page in
Preferences show it.

### Rooms

```json
"rooms": {
  "directory": true,
  "servers": [{ "name": "matrix.org", "about": "Matrix itself, the biggest server", "rooms": 93 }],
  "names": "^[#!][^:\\s]+:\\S+$",
  "short": "^#[^:\\s]+$",
  "hash": true
}
```

- **`directory`**: the plugin answers `act` `directory`, so *Join a group or channel* offers it.
- **`servers`**: other servers whose list it can give (`args.server`); the dialog offers them as
  buttons, with `about` as their tooltip, and a field for any other one.
- **`names`**: a regular expression for a whole room name of this network. `/join` with such a
  name goes to it from any chat.
- **`short`**: a short name that `/join` first looks up on `servers` with `act` `resolve`
  (`{"name", "servers"}` → `[{"alias", "server"}]`): one found is joined, more are offered.
- **`hash`**: `/join #name` outside its chats goes to it when IRC isn't connected.

## The protocol

Every message is one JSON object on one line, ending with `\n`, encoded as UTF-8. Flush
stdout after every line, or start Python with `-u`. Anything the plugin writes on stderr goes
to MultiZilla's log (`multizilla.log`), so use stderr for debugging output.

### What MultiZilla asks

A request has an `id`, and the plugin must answer it with the same `id`:

```json
→ {"id": 7, "method": "send", "params": {"chat": "bot", "text": "hello", "reply_to": null}}
← {"id": 7, "result": {"id": "m1", "text": "hello"}}
← {"id": 7, "error": "Not logged in."}
```

The text of an `error` is shown to the user, so say what went wrong and with what ("Not
logged in: fill in your token in Preferences"), never just "Failed". For something the plugin
can't do at all, answer `{"id": 7, "error": "unsupported"}`: MultiZilla then names the action
and the network itself ("Editing a message is not possible on Echo."). MultiZilla waits 20 seconds for an answer before
it gives up. A notification has no `id` and needs no answer. In the table below, `chat` is
always the plugin's own chat id, without the `<id>:` prefix.

| Method | Params | Answer |
|---|---|---|
| `start` | `settings`, `data_dir` (a folder of the plugin's own, for sessions and tokens; `config.json` in it is MultiZilla's, don't use that name), `net` (the network id it runs as: its `id`, or `<id>-2`, … for one more account), `language`, `version`, `login` (`true` when you asked to log in, so a plugin that shows a login page by itself does so only then, not at every start of MultiZilla) | `null`. Connect, then report with events. |
| `stop` (notification) | | Disconnect and exit. Stdin closes right after this message. A plugin that is still running 3 seconds later is ended. |
| `open_chat` | `chat` | `{"messages": [...], "more": bool}` with the plugin's own history, or `null`, in which case MultiZilla shows the messages it kept from this session. |
| `load_older` | `chat`, `before` (a message id) | `{"messages": [...], "more": bool}` or `null`. |
| `send` | `chat`, `text`, `plain`, `entities`, `reply_to` | The message as it was sent (see *Message*), or `null`, in which case MultiZilla shows the text as it is, with its formatting. `text` is what the user typed (`**bold**` and the like); `plain` and `entities` are the same text without the markers and with the formatting as ranges (see *Formatting*). Use whichever your network understands. |
| `edit` | `chat`, `id`, `text`, `plain`, `entities` | `null`, or an error. |
| `delete` | `chat`, `ids`, `revoke` | `null`, or an error. |
| `react` | `chat`, `id`, `emoji`, `add` | `null`, or an error. |
| `pin_message` | `chat`, `id`, `pin` | `null`, or an error. |
| `set_pinned` / `set_muted` | `chat`, `pinned` / `seconds` | `null`, or an error. |
| `download` | `file` (the plugin's own id from a message's `media`) | The absolute path of the file once it is on disk, inside the plugin's `data_dir`. MultiZilla waits as long as it takes. |
| `act` | `op`, `chat` (or `null`), `args` | Depends on `op` (see below). Answer with the error `unsupported` for an `op` the plugin doesn't know. |
| `mark_read` (notification) | `chat`, `ids` | The user read these messages (or, with an empty `ids`, everything up to the chat's newest message, also when it was never opened: marking a whole server read). Send read receipts here if the network has them. |
| `typing` (notification) | `chat` | |
| `close_chat` (notification) | `chat` | The tab was closed. |

A method the plugin does not support can be answered with an error, or for notifications
ignored. The error is shown when the user tries the action, such as editing a message.

`act` is how the interface asks for everything else. A plugin may implement some of these
operations:

- `members`, with `args.query`: a list of
  `{"user", "name", "role": "owner"|"admin"|"member", "online", "username"?, "bot"?}` for the
  member list.
- `info`: `{"description"?, "members"?, "online"?, "link"?, "can_members"?, "pinned"?, "role"?}` for the chat
  header; `pinned` is a message (see *Message*) the header shows; `role` (`"admin"`) shows *Manage*.
  Errors from `info` are not shown.
- `directory`, with `args.query`, `args.server` and `args.since`: channels the user can join,
  for *Join a group or channel*: `{"rooms": [{"id", "name", "topic"?, "members"?, "joined"?}], "total"?,
  "partial"?, "next"?}`. `id` is what `join` gets; `next` is the `since` of the next page;
  `partial: true` makes MultiZilla ask again after 3 seconds. Answer with the error
  `unsupported` if the network has no such list.
- `files`, with `args.paths` (files on the user's disk), `args.caption`, `args.reply` (a
  message id or `null`) and `args.as_file`: sends the files, with the caption as their text.
  The answer is a list of the messages as sent, like `send`'s.
- `search`, with `args.query` and `args.next` (`chat` is null for all chats), and `shared`,
  with `args.kind` (`media`, `files`, `links`, `music`, `voice`) and `args.next`:
  `{"messages": [...], "next"?, "total"?}`; in a search of all chats every message names its
  `chat`.
- `location` (`args.lat`, `args.lon`), `block` (`args.on`), `set_name` (`args.name`),
  `autodelete` (`args.seconds`, 0: off): as the built-in networks use them.
- `find`, with `args.query`: a person to chat with (`/query Ann` in one of its chats): the
  chat id, after a `chat` event for it. `/query` adds `args.start: true`: start a chat when
  there is none yet. Without it (`/block`, `/notify`) only look up an existing one.
- `logout`: the user removes this account. End the session on the server too; MultiZilla
  stops the plugin afterwards and deletes its `data_dir`.
- `whois`, `join`, `leave` and the like: the same names as the built-in networks, see
  `act` in `plugins/irc/src/irc.rs`.

### More than one account

A plugin with settings can run more than once, one process per account: *Add an account*
offers "one more account" when there is one already. The second account gets the id
`<plugin>-2` (its chats are `<plugin>-2:<chat id>`), settings of its own and a `data_dir` of
its own. So keep everything per account in `data_dir`, never next to the program.

### What the plugin reports

An event has an `event` field and no `id`. A plugin can send events whenever it wants, for
example in the middle of a request.

```json
{"event": "status", "text": "connected", "connected": true}
{"event": "identity", "name": "Geoffrey", "username": "geoffrey", "id": "u123"}
{"event": "chat", "chat": {"id": "42", "title": "Rust", "kind": "group"}}
{"event": "chat_gone", "chat": "42"}
{"event": "message", "message": {"chat": "42", "id": "m9", "sender": "Ann", "text": "hi"}}
{"event": "message_edit", "message": {"chat": "42", "id": "m9", "sender": "Ann", "text": "hi!", "edited": true}}
{"event": "message_delete", "chat": "42", "ids": ["m9"]}
{"event": "reaction", "chat": "42", "id": "m9", "emoji": "👍", "delta": 1, "mine": false}
{"event": "info", "text": "Server says: maintenance at 22:00"}
{"event": "log", "text": "only for the log file"}
{"event": "open_url", "url": "https://example.com/help"}
{"event": "login_open", "url": "https://matrix.org/_matrix/client/v3/login/sso/redirect?…", "title": "Log in to Matrix"}
{"event": "login_close"}
{"event": "login", "text": "Scan this QR code with Signal on your phone.", "qr": "sgnl://linkdevice?…"}
{"event": "login", "done": true}
{"event": "file", "file": "mxc://matrix.org/AbC", "path": "C:\…\plugin-data\matrix\media\matrix.org_AbC.png"}{"event": "call", "chat": "u5", "call": "8812", "state": "incoming", "name": "Ann"}
```

- **`status`**: appears in the status bar and Preferences. `connected: true` marks the
  network as ready. The usual texts `connecting…`, `connected` and `not connected` are
  translated; other texts are shown as they are.
- **`info`**: a line in MultiZilla's tab, or with `chat` in that chat, for the user only.
  Without `chat` the text is translated as a status text, with `vars` for its
  `{placeholders}` (`{"event": "info", "text": "{n} messages", "vars": {"n": 3}}`).
- **`chat`**: adds a chat or updates one. Fields the plugin leaves out keep their earlier
  value: `rank`, `last_text`, `unread` and `mentions`.
- **`reaction`**: someone reacted to a message (`delta: 1`) or took a reaction back
  (`delta: -1`); `mine` when it was you. MultiZilla keeps the count with the message.
- **`open_url`**: opens a web page in the user's browser. Only `https://` and `http://`
  addresses are opened; anything else is refused and logged.
- **`login_open`**: opens a web login (single sign-on) in a window of MultiZilla's own, not
  in the user's browser. Unlike `webview_open` it needs nothing in `plugin.json`: the window
  may go to any `https://` or `http://` page (GitHub, Google, …), and its pages can't reach
  MultiZilla at all. A second `login_open` shows the new address in the same window.
  **`login_close`** closes it; when the user closes it, the plugin gets `login_closed`
  (`{"method": "login_closed"}`, no answer expected). When the window can't open, the
  address goes to the browser as with `open_url`. The built-in Matrix plugin logs in via
  GitHub, Google and the like this way, and waits for the homeserver to send the window to
  a one-off address on `127.0.0.1` with the login token.
- **`login`**: a step of a login the plugin leads itself: `text` (translated as a status text,
  with `vars`), and `qr`, a text MultiZilla draws as a QR code (never opened as a link).
  `"error": true` shows the text as an error; `"done": true` ends it. *Add an account* and
  the plugin's page in Preferences show the latest step; when neither is open, MultiZilla's
  tab says where to go. Signal sends its link this way.
- **`file`**: a file of a message is downloaded (the plugin did it by itself, for example
  a picture to show in the chat). Every message with this `file` in its `media` shows it.
  `path` must be inside the plugin's `data_dir`; anything else is refused.
- **`call`**: a call changed (a plugin with `"call"` in `can`): `state` is `incoming`,
  `outgoing`, `ringing`, `connecting`, `connected` or `ended`, `call` its id, `name` who,
  `text` a remark or why it ended (translated, with `vars`), `video` for a video call. The
  call bar above the input line follows it; `incoming` also notifies. Its buttons and
  `/call` ask the plugin `act` with `call` (start one in `chat`; `args.video` for a video
  call), `call_accept` (`args.video: false` answers a video call without the camera),
  `call_hangup` (also declining) and `call_mute` (`args.mute`). The Signal plugin calls this
  way, through RingRTC.

  Video (a plugin with `"video_call"` in `can`): `camera` says your camera goes out,
  `remote_video` that the other side's is on, and `video_url` is a WebSocket of the plugin's
  own, `ws://127.0.0.1:<port>/<secret>` (MultiZilla passes nothing else on). The window
  connects to `<video_url>/in` for the others' pictures and to `<video_url>/out` to send
  the camera's, each picture one binary message of u32s (little endian) and then the RGBA
  pixels: width and height for the camera's, width, height and whose picture it is (a
  number of the plugin's own, the same as in `tiles`) for the others'. `act` `call_video`
  with `args.on` turns the camera on or off.

  A group's call: `group: true`, `name` is the group, `participants` the names of the others
  in it and `tiles` their cameras that are on, `[{"demux", "name"}]`; the call bar shows a
  tile for each.
- **`message`**: a new message. MultiZilla files it under the chat (a chat it doesn't know
  appears with the chat id as its title), keeps it for this session, and counts it as unread.
  Notifications follow the same rules as for the built-in networks.

### A window of its own

A plugin with `webview` in its `plugin.json` can open one window with a web page, hidden or
shown. Discord uses it for discord.com.

```json
{"event": "webview_open", "url": "https://discord.com/app", "visible": false, "title": "Discord", "init": "window.__x = 1;", "script": "agent.js"}
{"event": "webview_eval", "js": "agent.run(…)"}
{"event": "webview_show"}
{"event": "webview_hide"}
{"event": "webview_close"}
```

- The address, and every page the window goes to afterwards, must match `webview`;
  other navigation is stopped. `init` and the file named by `script` (inside the plugin's
  folder) run before the page's own code, on every page load.
- The page can only call one thing in MultiZilla:
  `__TAURI__.core.invoke("plugin_webview_event", {payload})`. It arrives at the plugin as
  `{"method": "webview_message", "params": {"payload": …}}`, without an `id` (no answer).
- Closing the window by hand only hides it. When it is gone (`webview_close`, or the plugin
  stopped), the plugin gets `webview_closed`. MultiZilla closes it when the plugin stops or
  crashes.

### Chat

| Field | Type | |
|---|---|---|
| `id` | string or number | Required. Unique within the plugin. |
| `title` | string | Defaults to the id. |
| `kind` | `private`, `group`, `channel` or `bot` | Defaults to `private`. |
| `username`, `user_id`, `server` | string | The folder list above the chat list has a group per network, under the plugin's name: all its chats, and one entry per `server` when its chats name more than one. |
| `unread`, `mentions`, `rank` | number | `rank` is the unix time of the last activity and orders the list. |
| `last_text` | string | The preview line. |
| `muted`, `pinned`, `archived`, `online`, `contact`, `friend` | bool | |
| `can_send` | bool | Defaults to `true`. |
| `photo` | string | Only an `https://` address. A local path is ignored. |

### Message

| Field | Type | |
|---|---|---|
| `chat` | string | Required in events. Not needed in answers. |
| `id` | string or number | Required for `edit`, `delete` and `reply_to` to work. |
| `date` | number | Unix seconds. Defaults to now. |
| `sender`, `sender_id` | string | |
| `out` | bool | `true` for the user's own messages. |
| `text` | string | The text. MultiZilla makes links clickable, and HTML in the text is shown literally. |
| `entities` | list | Formatting of `text`, see *Formatting*. |
| `format` | `"markdown"` | Without `entities`: `text` uses the markers people type in MultiZilla, see *Formatting*. |
| `kind` | `msg`, `join`, `part` or `service` | Defaults to `msg`. |
| `reply_to` | string | The id of the message being answered. |
| `mentioned`, `edited` | bool | |
| `media` | list | Pictures and files, see below. `text` is then the caption, or empty. |
| `reactions` | list | The reactions so far, `[{"emoji", "count", "mine"}]` (for history; later changes come as `reaction` events). |
| `pinned` | bool | The message is pinned in its chat. |
| `poll` | object | A poll: `{"question", "options": [{"id", "text", "votes", "percent", "chosen"}], "total", "multiple", "anonymous", "closed"}`. `act` `vote` (`args.id`, `args.options`: option ids, none to take the vote back) and `stop_poll` (`args.id`) come back; `/poll` asks `act` `poll` (`args.question`, `args.options`, `args.multiple`). Send the poll again with `message_edit` when votes change. Example: Signal. |

A `media` entry:

| Field | Type | |
|---|---|---|
| `kind` | `photo`, `video`, `gif`, `sticker`, `voice`, `audio` or `file` | Required; other kinds are ignored. |
| `file` | string | The plugin's own id for the file; MultiZilla gives it back with `download` (and with `file` events). |
| `name`, `mime` | string | The file name and its type. |
| `size`, `width`, `height`, `duration` | number | Bytes, pixels and seconds. |
| `path` | string | Where it is already: an `https://` address, or a file in the plugin's `data_dir`. Without it, the picture shows once a `file` event names it, and other files are downloaded when the user opens them. |
| `thumb` / `preview` | string | A thumbnail: its id (arrives with a `file` event) or where it is already, as `path`. |

The built-in Matrix plugin downloads pictures up to 10 MB by itself, with the login (Matrix
1.11's authenticated media), into `data_dir/media`.

### Formatting

A plugin never sends HTML: MultiZilla makes the HTML itself, so nothing a plugin sends can put
markup or scripts in the window. Formatting comes in one of two ways:

- **`entities`**: ranges of `text`, as Telegram has them. Offsets and lengths count UTF-16
  code units (JavaScript's `string.length`; in Python, `len(s.encode("utf-16-le")) // 2`).

  ```json
  {"text": "Read the docs", "entities": [
    {"type": "bold", "offset": 0, "length": 4},
    {"type": "text_url", "offset": 9, "length": 4, "url": "https://example.org/docs"}
  ]}
  ```

  `type` is one of `bold`, `italic`, `underline`, `strike`, `code`, `pre`, `spoiler`,
  `quote`, `text_url` (with `url`: `http`, `https`, `mailto` and `tg` only) and `mention`.
  Other types are ignored; ranges may nest.
- **`"format": "markdown"`**: `text` uses the markers people type in MultiZilla itself:
  `**bold**`, `__italic__`, `` `code` ``, ```` ```block``` ````, `~~strike~~`, `||spoiler||`
  and `[text](https://link)`. Simple, but text that happens to contain `**` changes.

MultiZilla's own plugins show the way: IRC turns mIRC's bold, italics, underline, strike and
monospace codes into entities and back (`irc_entities` and `irc_codes` in `format.rs` of `crates/mz-core`), and
Matrix turns its `formatted_body` HTML into entities and sends `formatted_body` made from
`plain` and `entities` (`html_entities` and `matrix_html`).

## Feature plugins

A plugin with `"type": "feature"` has no network: no chats, no account, nothing in the
status bar or the chat list. It adds functionality on top of all networks, with the same
program model and the same protocol as above: MultiZilla starts it (once it is switched on
in *Preferences › Plugins*, and once you said yes to it, as for every plugin from the
settings folder), sends it `start` with its `settings` and `data_dir`, and `stop` at the end.

```json
{
  "id": "weather",
  "name": "Weather",
  "version": "1.0",
  "type": "feature",
  "command": ["python", "-u", "weather.py"],
  "commands": [{ "name": "weather", "help": "/weather <city> — the weather there" }],
  "watch": ["messages"]
}
```

- **`commands`**: commands for the input line. `name` is lowercase letters, digits, `-` and
  `_`, without the slash. MultiZilla's own commands go first; `/help` lists a plugin's
  commands after its own. When you type `/weather Ghent`, the plugin gets a request:

  ```json
  → {"id": 3, "method": "command", "params": {"name": "weather", "args": "Ghent", "chat": "tg:123", "network": "tg", "chat_title": "Ann"}}
  ← {"id": 3, "result": {"say": "Ghent: 12 °C, rain"}}
  ```

  `chat` is the whole chat key of the tab you typed it in (`home` for MultiZilla's own tab).
  The answer says what happens: `{"say": text}` sends the text in that chat as if you typed
  it, `{"info": text}` shows it in that chat for you only, and `null` does nothing. An
  `error` is shown to you.
- **`watch`: `["messages"]`**: every new message, on every network, goes to the plugin too,
  as a notification (no answer):

  ```json
  → {"method": "message", "params": {"chat": "dc:42", "network": "dc", "chat_title": "general", "message": {"id": "9", "sender": "Ann", "sender_id": "u1", "text": "hi", "out": false, "date": 1765400000, "kind": "msg", "mentioned": false}}}
  ```

  That means the plugin reads all your messages: its page in Preferences says so. Ask for
  it only when the plugin needs it.

What a feature plugin may report:

```json
{"event": "info", "chat": "dc:42", "text": "Translated: hello"}
{"event": "info", "text": "Weather: no city given"}
{"event": "notify", "title": "Reminder", "body": "Call Ann", "chat": "tg:123"}
{"event": "status", "text": "ready", "connected": true}
{"event": "log", "text": "only for the log file"}
{"event": "open_url", "url": "https://example.com"}
```

- **`info`** with a `chat`: a line in that chat that only you see (it is not sent);
  without one, a line in MultiZilla's own tab.
- **`notify`**: a notification, as for a message; a click opens `chat` when there is one.
- **`status`**: shown on the plugin's page.

Chats and messages (`chat`, `message` and the like) are ignored and logged: a feature plugin
can't add them. It can't send a message by itself either, only as the answer to a command
you typed.

## A plugin for libpurple

To bring in Pidgin's protocols, write a plugin as a small C program (or Python with a
libpurple binding) that does three things. It initialises libpurple with its own `ui_ops`.
It loads the accounts from its settings. It then translates libpurple's callbacks into the
events above: `received-im-msg` and `received-chat-msg` into `message`, buddies and
conversations into `chat`, and the account's connection state into `status`. It runs
libpurple's GLib loop on its main thread and reads stdin on a second thread.

Because the plugin is a separate program, it can be built as 32-bit. It can then load the
32-bit DLLs of an existing Pidgin 2 installation, `libpurple.dll` and the prpl plugins.
