# Plugins: more chat networks

Telegram, Discord, IRC and Matrix are built into MultiZilla (IRC and Matrix as built-in plugins; Discord is planned to become a plugin in
0.5, see [discord-plugin.md](discord-plugin.md)). A plugin adds another network. It is a
program of its own, written in any language, and MultiZilla starts it and talks to it in JSON
over its stdin and stdout. Language servers in code editors work the same way. This design
has three consequences:

- When a plugin crashes, it does not take MultiZilla down. The plugin's network shows
  "not connected", and its page in Preferences › Networks & accounts can start it again.
- It does not matter whether the plugin is 32-bit or 64-bit. A 32-bit plugin can therefore
  load libpurple and the old Pidgin 2 protocol plugins, then pass their chats on to
  MultiZilla.
- A plugin needs no MultiZilla code and no Rust. The example plugin
  [`plugins/echo`](../plugins/echo) is about 100 lines of Python and uses only the standard
  library.

Plugins that add menus, commands, buttons and views, plugins that are not a network, and
colour themes are planned: see [plugin-ui-and-themes.md](plugin-ui-and-themes.md).

IRC and Matrix are themselves plugins, but built-in ones. They are written in Rust and
compiled into MultiZilla ([`src-tauri/src/irc.rs`](../src-tauri/src/irc.rs),
[`src-tauri/src/matrix.rs`](../src-tauri/src/matrix.rs)), and they speak exactly the
protocol below. The only difference is that their lines travel over channels inside
MultiZilla instead of stdin and stdout. Together they are the most complete examples of a
plugin. IRC shows connection state, identity, chats that appear and disappear, member lists,
and `act` operations such as `join`, `query`, `nick` and `raw`. Matrix shows a plugin with a
login: its settings on the Plugins page, a session kept in `data_dir`, history with
`open_chat` and `load_older`, and edits and deletions.

## Where plugins live

A plugin is a folder that contains a `plugin.json`. MultiZilla looks for these folders in two
places when it starts:

1. `plugins` in the settings folder: `%APPDATA%\MultiZilla\plugins` on Windows and
   `~/.config/MultiZilla/plugins` on Linux. Preferences › Plugins › *Open the plugins
   folder* opens it.
2. `plugins` next to `multizilla.exe`, for plugins that come with an installation.

If two plugins use the same id, the first one found is used. MultiZilla only looks for
plugins when it starts, so restart it after you add one.

A plugin in the settings folder does not run until the user says so. At the next start
MultiZilla asks *New plugin found: Echo 1.0*, with the plugin's description and folder:
*Activate* (or *Activate and add an account* for a plugin with `settings`, which then opens
its page), *Not now* (asked again at the next start) or *Don't activate* (not asked again; it
can still be switched on on its page). The first-start wizard lists every plugin instead, and
what is ticked there is the answer. Plugins next to `multizilla.exe` were put there by the
installer and start without a question. MultiZilla stores the answer as
`plugins.<id>.enabled` in `config.json`, and the version it last ran under `plugin_versions`,
so that it can say in its own tab when a plugin was updated.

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
  `tg`, `dc`, `irc`, `all`, `net`, `home`, `plugin` and `plugins` are reserved.
- **`command`**: the program and its arguments, as one string or as a list. The program runs
  with the plugin's folder as its working folder. If the first word names a file in that
  folder (`my-plugin.exe`), MultiZilla runs that file. Otherwise it searches the PATH, as it
  does for `python` or `node`. On Windows the program gets no console window.
- **`settings`**: the fields on the plugin's page in Preferences › Networks & accounts. A field's `type` is `text`
  (the default), `password`, `number` or `checkbox`. `help` is an optional tooltip.
  MultiZilla stores the values in `config.json` under `plugins.<id>.settings` and passes them
  to the plugin with `start`. If a setting is secret, such as a token, the plugin can keep it
  in its own data folder instead.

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
| `start` | `settings`, `data_dir` (a folder of the plugin's own, for sessions and tokens), `language`, `version` | `null`. Connect, then report with events. |
| `stop` (notification) | | Disconnect and exit. Stdin closes right after this message. A plugin that is still running 3 seconds later is ended. |
| `open_chat` | `chat` | `{"messages": [...], "more": bool}` with the plugin's own history, or `null`, in which case MultiZilla shows the messages it kept from this session. |
| `load_older` | `chat`, `before` (a message id) | `{"messages": [...], "more": bool}` or `null`. |
| `send` | `chat`, `text`, `reply_to` | The message as it was sent (see *Message*), or `null`, in which case MultiZilla shows the text as it is. |
| `edit` | `chat`, `id`, `text` | `null`, or an error. |
| `delete` | `chat`, `ids`, `revoke` | `null`, or an error. |
| `react` | `chat`, `id`, `emoji`, `add` | `null`, or an error. |
| `pin_message` | `chat`, `id`, `pin` | `null`, or an error. |
| `set_pinned` / `set_muted` | `chat`, `pinned` / `seconds` | `null`, or an error. |
| `act` | `op`, `chat` (or `null`), `args` | Depends on `op` (see below). Answer with the error `unsupported` for an `op` the plugin doesn't know. |
| `mark_read` (notification) | `chat`, `ids` | |
| `typing` (notification) | `chat` | |
| `close_chat` (notification) | `chat` | The tab was closed. |

A method the plugin does not support can be answered with an error, or for notifications
ignored. The error is shown when the user tries the action, such as editing a message.

`act` is how the interface asks for everything else. A plugin may implement some of these
operations:

- `members`, with `args.query`: a list of
  `{"user", "name", "role": "owner"|"admin"|"member", "online", "username"?, "bot"?}` for the
  member list.
- `info`: `{"description"?, "members"?, "online"?, "link"?, "can_members"?}` for the chat
  header. Errors from `info` are not shown.
- `directory`, with `args.query`, `args.server` and `args.since`: channels the user can join,
  for *Join a group or channel*: `{"rooms": [{"id", "name", "topic"?, "members"?, "joined"?}], "total"?,
  "partial"?, "next"?}`. `id` is what `join` gets; `next` is the `since` of the next page;
  `partial: true` makes MultiZilla ask again after 3 seconds. Answer with the error
  `unsupported` if the network has no such list.
- `logout`: the user removes this account. End the session on the server too; MultiZilla
  stops the plugin afterwards and deletes its `data_dir`.
- `whois`, `join`, `leave` and the like: the same names as the built-in networks, see
  `act` in `src-tauri/src/irc.rs`.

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
{"event": "info", "text": "Server says: maintenance at 22:00"}
{"event": "log", "text": "only for the log file"}
{"event": "open_url", "url": "https://matrix.org/_matrix/client/v3/login/sso/redirect?…"}
```

- **`status`**: appears in the status bar and Preferences. `connected: true` marks the
  network as ready. The usual texts `connecting…`, `connected` and `not connected` are
  translated; other texts are shown as they are.
- **`chat`**: adds a chat or updates one. Fields the plugin leaves out keep their earlier
  value: `rank`, `last_text`, `unread` and `mentions`.
- **`open_url`**: opens a web page in the user's browser, for example a login page for single
  sign-on. Only `https://` and `http://` addresses are opened; anything else is refused and
  logged. The built-in Matrix plugin uses it to log in via GitHub, Google and the like, then
  waits for the homeserver to send the browser back to a one-off address on `127.0.0.1`.
- **`message`**: a new message. MultiZilla files it under the chat (a chat it doesn't know
  appears with the chat id as its title), keeps it for this session, and counts it as unread.
  Notifications follow the same rules as for the built-in networks.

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
| `text` | string | Plain text. MultiZilla makes links clickable, and HTML in the text is shown literally. |
| `kind` | `msg`, `join`, `part` or `service` | Defaults to `msg`. |
| `reply_to` | string | The id of the message being answered. |
| `mentioned`, `edited` | bool | |

## A plugin for libpurple

To bring in Pidgin's protocols, write a plugin as a small C program (or Python with a
libpurple binding) that does three things. It initialises libpurple with its own `ui_ops`.
It loads the accounts from its settings. It then translates libpurple's callbacks into the
events above: `received-im-msg` and `received-chat-msg` into `message`, buddies and
conversations into `chat`, and the account's connection state into `status`. It runs
libpurple's GLib loop on its main thread and reads stdin on a second thread.

Because the plugin is a separate program, it can be built as 32-bit. It can then load the
32-bit DLLs of an existing Pidgin 2 installation, `libpurple.dll` and the prpl plugins.
