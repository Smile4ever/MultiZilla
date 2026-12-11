# Plan: plugins that extend the interface, themes and emoticon sets

Status: design, nothing built yet. Target: 0.5, alongside [discord-plugin.md](../development.md).

Today a plugin can add exactly one thing: a chat network ([README.md](README.md)). This plan
lets a plugin add items to every part of the interface (menus, context menus, `/commands`,
buttons, the status bar, panels, tabs and Preferences), lets a plugin exist without being a
network (a translator, an auto-reply, a statistics view), fills the gaps in the network
protocol, and makes colour themes and emoticon sets something users and plugins can add.

## Contents

1. [Where things stand](#1-where-things-stand)
2. [Principles](#2-principles)
3. [plugin.json, version 2](#3-pluginjson-version-2)
4. [Contribution points](#4-contribution-points)
5. [`when`: where an item shows](#5-when-where-an-item-shows)
6. [Views: panels and tabs drawn from data](#6-views-panels-and-tabs-drawn-from-data)
7. [Hooks: plugins that are not networks](#7-hooks-plugins-that-are-not-networks)
8. [The network protocol: what is missing](#8-the-network-protocol-what-is-missing)
9. [Capabilities instead of `net === "tg"`](#9-capabilities-instead-of-net--tg)
10. [Loading, reloading and errors](#10-loading-reloading-and-errors)
11. [Translation](#11-translation)
12. [Security](#12-security)
13. [Themes](#13-themes)
14. [Emoticon sets](#14-emoticon-sets)
15. [Order of work](#15-order-of-work)

## 1. Where things stand

### What a plugin gets now, without asking

| Where | How |
|---|---|
| Chat list | A group per plugin under its name, one entry per `server` (`Sidebar.svelte:80`) |
| Status bar | Its connection state, click opens its page (`StatusBar.svelte:8`) |
| Preferences | A page with fields `text`, `password`, `number`, `checkbox` (`Prefs.svelte:411`) |
| Wizard, *Add an account* | On or off; "one more account" for plugins with settings |
| Chats | Messages, edit, delete, react, pin, mute, history, members, header info, room directory, `/join`, `/whois` |

### What is fixed in the code

| Place | File | What is fixed |
|---|---|---|
| Menu bar | `Menubar.svelte:47` | One array of items. Several are Telegram-only through `!store.ready.tg` or `!tg` (new group, new channel, add contact, stories, send later, scheduled, archive). |
| Message menu | `MessageList.svelte:298` (`items()`) | Reply, forward, copy, pin, save media, poll, whois, edit, delete |
| Chat menu | `Sidebar.svelte:117` | Archive only `c.net === "tg"` |
| Tab menu | `Tabs.svelte:65` | |
| Member menu | `Members.svelte:33` | |
| Input menu | `InputLine.svelte:75` | Spelling and edit items |
| Chat header buttons | `ChatHeader.svelte:64` | *Call* only for `c.net === "dc"` |
| Header facts | `ChatHeader.svelte:37` | Fixed fields from `store.facts` |
| `/commands` | `commands.ts:76` (`switch (cmd)`), `HELP` at line 11 | An unknown command goes to bots and groups or gives an error (line 569) |
| Panels | `App.svelte:281`, `type Panel` at `store.svelte.ts:21` | A closed union and an `if` chain |
| View tabs | `store.svelte.ts:17` (`MAP = "view:map"`), `App.svelte:218`, `Tabs.svelte:170` | Only the friends map |
| Keys | `App.svelte:110` (`keys()`) | |
| Plugin settings | `Prefs.svelte:418` | Four field types, no choice list, no button |
| Discovery | `plugins.rs:144` | Only when MultiZilla starts |

### What a plugin cannot say in the protocol

- **Messages:** `message_from` (`plugins.rs:261`) reads only `text`, `kind`, `id`, `date`,
  `sender`, `sender_id`, `out`, `edited`, `mentioned` and `reply_to`. `Message` in `model.rs:164`
  also has `media`, `reactions`, `poll`, `buttons`, `forwarded`, `thread`, `pinned`, `album`,
  `comments`, and `html` with formatting. A plugin can set none of these.
- **Events:** the interface already listens for `typing`, `reaction`, `read`, `read-out`,
  `message-id` and `file` (`store.svelte.ts:254-294`), but a plugin has no event that produces them.
- **Files:** `download` (`lib.rs:469`) only knows TDLib file ids, and sending files goes
  through `act` `files` (`store.svelte.ts:914`), which `docs/plugins/README.md` does not mention.
- **Bug: plugin photos do not show.** `chat_from` accepts only `https://` for `photo`, but the
  CSP in `tauri.conf.json` allows `img-src` only for Discord's CDN and OpenStreetMap. A photo
  from any other host is blocked. Section 8.3 fixes this by letting MultiZilla fetch the
  picture and serve it from disk.

## 2. Principles

1. **Declarative, not code in the window.** A plugin describes what it adds in `plugin.json`
   and in messages. It never runs JavaScript or puts HTML in MultiZilla's own page. A plugin
   stays a separate program that can crash without taking MultiZilla down, and it cannot read
   other networks' tokens or messages it was not given. The one exception is a plugin's own
   web view, which runs in a sandbox and talks to MultiZilla only through messages (12.1).
2. **One protocol.** Everything goes over the JSON lines that exist now. A click on an item
   is a request to the plugin, and a change to an item is an event from the plugin. Built-in
   plugins (IRC, Matrix, later Discord) use the same contributions.
3. **Static first, dynamic when needed.** Most items are known in advance and go in
   `plugin.json`, so they show even before the plugin has started. Labels, check marks,
   badges and views can change at run time through events.
4. **Compatible.** A plugin without `"api"` is version 1 and works as it does now. Anything
   new is optional.
5. **MultiZilla names what failed.** Errors from a contribution are shown as
   `<plugin name>: <label>: <error>`, following the rule in `specific-messages`
   (`actions::not_possible`, `errText`).

## 3. plugin.json, version 2

```json
{
  "api": 2,
  "id": "translate",
  "name": "Translate",
  "version": "1.0",
  "description": "Translates messages with DeepL.",
  "command": ["translate.exe"],
  "network": false,
  "settings": [
    { "key": "key", "label": "DeepL key", "type": "password" },
    { "key": "to", "label": "Translate to", "type": "select",
      "options": [{ "value": "nl", "label": "Dutch" }, { "value": "en", "label": "English" }], "default": "nl" }
  ],
  "contributes": {
    "commands": [ … ],
    "menus": { … },
    "buttons": { … },
    "statusbar": [ … ],
    "views": [ … ],
    "keys": [ … ],
    "hooks": [ … ],
    "prefs": [ … ],
    "themes": [ … ]
  },
  "l10n": { "nl": { "Translate": "Vertalen", "Translate to": "Vertalen naar" } }
}
```

New top-level fields:

| Field | Type | Meaning |
|---|---|---|
| `api` | number | Protocol version, `1` if missing. MultiZilla refuses a plugin with a higher `api` than it knows and names it under *Plugin not loaded*. |
| `network` | bool | Default `true`. `false`: no chats, no group in the chat list, no account, not in the wizard's network list. It still gets `start` and `stop`, a page in Preferences, and a status bar entry only if it contributes one. |
| `contributes` | object | Section 4. Every key is optional. |
| `l10n` | object | Section 11. |
| `icon` | string | A file in the plugin's folder (PNG or SVG, at most 64 KB), shown in Preferences and in the *Plugins* menu. |
| `min_version` | string | The oldest MultiZilla it works with, for example `"0.5.0"`. |

Every item in `contributes` has an `id` that is unique within the plugin. MultiZilla refers
to it as `<plugin id>.<item id>`.

### Rust

- `Manifest` (`plugins.rs:42`) gets `api: u32`, `network: bool`, `contributes: Value`,
  `l10n: Value` and `icon: Option<PathBuf>`.
- `Manifest::parse` checks `contributes` with a function `contrib::validate(&Value) -> Vec<String>`
  in a new `src-tauri/src/contrib.rs`. An invalid item is left out and its problem added to
  `problems`. One bad item does not reject the whole plugin.
- `describe()` (`plugins.rs:450`) adds `api`, `network`, `contributes` (validated), `l10n` and
  `icon` (as a path for `convertFileSrc`).
- `start_all` also starts plugins with `network: false`. `store.networks` and `netName` skip them.

## 4. Contribution points

When an item is chosen, MultiZilla sends the request **`invoke`** to the plugin:

```json
→ {"id": 12, "method": "invoke", "params": {
     "item": "translate-msg",
     "context": { "chat": "tg:12345", "net": "tg", "message": { …Message… }, "selection": "", "args": "" }
   }}
← {"id": 12, "result": null}
← {"id": 12, "result": {"info": "Translated."}}
← {"id": 12, "result": {"open_view": "stats"}}
← {"id": 12, "error": "No DeepL key: fill it in under Preferences › Translate."}
```

`context` holds what is known at the place of the click, as section 4.10 describes. `chat`
here is the **full key** (`tg:…`), because a contribution can act on another network's chat.
This is different from the network methods, which get the plugin's own chat id.

An answer may contain:

| Key | Effect |
|---|---|
| `info` | A line in the MultiZilla tab and the status line |
| `flash` | Only the status line |
| `insert` | Text put into the input line at the cursor |
| `replace_input` | The input line's whole text |
| `send` | `{ "chat", "text" }`: MultiZilla sends this on the plugin's behalf, as if typed. It needs the `send` permission (section 12). |
| `open_view` | Opens a view of the plugin (section 6) |
| `open_chat` | A chat key: opens that tab |
| `copy` | Text put on the clipboard |
| `open_url` | As the `open_url` event: http(s) only |
| `annotate` | `{ "chat", "id", "text" }`: a line under that message, shown in this session only (for a translation, say) |

The interface turns the answer into actions in one place: `runResult()` in a new
`src/lib/contrib.svelte.ts`.

### 4.1 `/commands`

```json
"commands": [
  { "id": "tr", "name": "tr", "args": "<text>", "help": "Translate the text and send it", "when": "inChat" }
]
```

- A command may not have a built-in name (`join`, `query`, …: the cases in `commands.ts`). It is
  rejected with a problem line. If two plugins claim a name, the first plugin loaded keeps it and
  the other's command is reachable as `/<plugin id>:<name>`. Every plugin command can be
  reached that way.
- `context.args` is the rest of the line after the name.
- `HELP` gets a section *Plugins* with `/<name> <args> — <help>` for every command.
- Tab in the input line completes names only (`InputLine.svelte:212`). Completing command names,
  built-in and from plugins, is a small addition in the same function: a word that starts with
  `/` at the start of the line.
- Change in `commands.ts`: before the bot fallback at line 568, `const pc = contrib.command(cmd)`;
  if found and its `when` holds, `await contrib.invoke(pc, ctx)` and `return true`.

### 4.2 Menus

```json
"menus": {
  "message": [ { "id": "translate-msg", "label": "Translate", "when": "message.text != ''", "group": "copy" } ],
  "chat":    [ { "id": "export", "label": "Export to HTML…" } ],
  "tab":     [], "member": [], "input": [], "link": [], "media": [],
  "menubar": [ { "id": "stats", "label": "&Statistics", "menu": "chat", "key": "Ctrl+Shift+S" } ],
  "tray":    []
}
```

| Menu | Built in | Context | Where in the code |
|---|---|---|---|
| `message` | `MessageList.svelte:298` | `chat`, `net`, `message`, `selection` | end of `items()`, before the separator for Edit/Delete |
| `chat` | `Sidebar.svelte:117` | `chat`, `net`, `chatInfo` (the `Chat`) | before *Delete chat/Leave* |
| `tab` | `Tabs.svelte:81` | `chat` (or `view`), `tabs` (selected keys if several) | after the pin item |
| `member` | `Members.svelte:33` | `chat`, `net`, `member` (`Member`) | after *Who is* |
| `input` | `InputLine.svelte:75` | `chat`, `text`, `selection` | before the edit items |
| `link` | new: a link in a message | `chat`, `message`, `url` | `MessageList`, `contextmenu` on `a` |
| `media` | new: a photo, video or file | `chat`, `message`, `media` (index and `Media`) | after *Save … as* |
| `menubar` | `Menubar.svelte:47` | `chat` (active tab) | `menu` is `multizilla`, `chat`, `edit`, `contacts`, `view`, `tabs`, `help`, or `plugins` |
| `tray` | `lib.rs:781` (`build_tray`) | none | above *Quit* |

- **Groups.** `group` places the item next to related ones: `top`, `copy`, `edit`, `manage`,
  `danger`, `end` (the default). Each built-in menu sets these anchors once, and the order within
  a group is the plugin order, then the item order. Separators between groups are drawn
  automatically.
- **Submenus.** `"items": [ … ]` instead of an `id` makes a submenu. `ContextMenu.svelte` and
  `Menubar.svelte` get one level of nesting. That is enough, and deeper menus are refused.
- **The *Plugins* menu.** It appears in the menu bar between *View* and *Tabs* as soon as one item
  names `"menu": "plugins"` or a plugin has views. It also gets an entry per plugin with views
  (*Translate › Statistics*) and a last item *Manage plugins…* (Preferences › Plugins).
- **Access keys** (`&`) work as in `Menubar.svelte:20`. A plugin's `&` is ignored if it clashes with
  an existing one in that menu.
- **Check marks and state.** `"check": true` makes it a toggle, whose state comes from
  `ui_state` (4.9) or from a setting: `"check": "setting:shout"` reads `plugins.<id>.settings.shout`.
- **Tray.** `build_tray` is built once. Contributions there mean the tray menu has to be rebuilt
  when plugins change: `contrib::tray_items()` in Rust, called from `build_tray` and after a reload.

Implementation: `MenuItem` (`contextmenu.svelte.ts:7`) gets `items?: MenuItem[]` and
`check?: boolean`. Each menu builder calls one function:

```ts
items.push(...contrib.menu("message", { chat, net, message: m, selection }));
```

`contrib.menu(place, ctx)` filters with `when`, translates labels, sorts by `group` and returns
`MenuItem`s whose `run` calls `invoke`.

### 4.3 Buttons

```json
"buttons": {
  "header":  [ { "id": "call", "label": "Call", "icon": "📞", "tooltip": "Voice call", "when": "net == self" } ],
  "input":   [ { "id": "tr", "label": "Translate", "icon": "🌐", "tooltip": "Translate before sending" } ],
  "message": [ { "id": "tr1", "icon": "🌐", "tooltip": "Translate", "when": "!message.out" } ]
}
```

| Place | Where | Notes |
|---|---|---|
| `header` | `ChatHeader.svelte:63` (`.tools`) | Before *Shared media*. The Discord *Call* button becomes a contribution of the built-in Discord code. |
| `input` | `InputLine.svelte`, next to the emoji and file buttons | At most 3 per plugin; more go under a `⋯` button |
| `message` | the hover bar over a message (`MessageList.svelte:520`, `.hoverbar`: four quick reactions and *Reply*) | After *Reply*. At most 2 per plugin, icon only, `tooltip` required |

`icon` is an emoji or a file in the plugin's folder (SVG or PNG, at most 32 KB). Files are read
by Rust and passed as `data:` URLs, so the asset scope doesn't have to grow.

### 4.4 Header facts

The `info` act already gives `description`, `members`, `online`, `link`. Extend it with:

```json
{ "facts": [ { "label": "Server", "value": "irc.libera.chat" }, { "label": "Lag", "value": "42 ms" } ] }
```

Plugins that are not networks can add facts to any chat with the hook `chat_facts` (section 7):
`ChatHeader.svelte:37` gets `{#each store.extraFacts[base] ?? [] as f}`.

### 4.5 Status bar

```json
"statusbar": [ { "id": "quota", "text": "DeepL: …", "tooltip": "Characters left this month", "align": "right" } ]
```

The text is changed with `ui_state` (4.9). A click sends `invoke`. `StatusBar.svelte` gets a flex
spacer, with plugin items on the right of the toast (`align: "right"`) or after the networks
(`"left"`).

### 4.6 Views

These are panels and tabs: section 6.

### 4.7 Keys

```json
"keys": [ { "key": "Ctrl+Shift+T", "item": "translate-last" } ]
```

`item` names a command or menu item of the same plugin. Built-in keys always win: the list of
taken keys is the set in `App.svelte:110` plus the `key` fields of `Menubar.svelte`. A key that is
taken is refused with a problem line. Two plugins with the same key: the first plugin loaded
gets it.

### 4.8 Preferences

The plugin's page grows in two ways.

New field types for `settings`:

| `type` | Shown as | Value |
|---|---|---|
| `select` | choice list, `options: [{value, label}]` | string |
| `textarea` | text box, `rows` | string |
| `file` / `folder` | path with a *Choose…* button (`plugin-dialog`) | string |
| `color` | colour picker | `#rrggbb` |
| `button` | a button, sends `invoke` with `item = key` | (none) |
| `info` | a line of text, `label` only | (none) |
| `section` | a heading | (none) |

Also new: `"show": "<when>"` hides a field depending on others (`"show": "settings.sso == false"`).

**Changed settings without restarting.** Today a new value only reaches the plugin through
`start`. New notification **`settings`** with `{ settings }` when the user saves. A plugin that
does not answer `start` again simply gets the new values. A plugin that needs a restart for a
setting marks it `"restart": true`, and MultiZilla then restarts it on save.

Extra pages: `"prefs": [{ "id": "rules", "title": "Auto-reply rules", "view": "rules" }]` adds a
page under the plugin's page in the Preferences navigation, filled with a view (section 6).

### 4.9 State at run time: `ui_state`

```json
{"event": "ui_state", "items": {
   "quota":  { "text": "DeepL: 412 000 left" },
   "shout":  { "check": true },
   "export": { "disabled": true, "label": "Export (busy…)" },
   "call":   { "hidden": true },
   "stats":  { "badge": "3" }
}}
```

Every contributed item can be changed this way: `label`, `text`, `tooltip`, `check`,
`disabled`, `hidden`, `badge`. MultiZilla keeps the state per plugin in `contrib.state` and forgets
it when the plugin stops. Per-chat state is possible with a `chat` key:

```json
{"event": "ui_state", "chat": "tg:12345", "items": { "tr": { "check": true } }}
```

`when` can then test `state.tr.check`.

### 4.10 Context keys

| Key | Type | Where available |
|---|---|---|
| `chat` | string, full key | everywhere in a chat |
| `net` | string | everywhere in a chat |
| `kind` | `private`/`group`/`channel`/`bot` | in a chat |
| `chatInfo` | `Chat` | chat menu, header |
| `admin` | bool (`store.facts[chat].role`) | in a chat |
| `message` | `Message` (without `html`) | message menu, button, `media`, `link` |
| `media` | `{ index, ...Media }` | `media` menu |
| `url` | string | `link` menu |
| `member` | `Member` | member menu |
| `selection` | string | message and input menus |
| `text` | string | input line |
| `args` | string | commands |
| `tabs` | string[] | tab menu with several selected |
| `view` | string | in a plugin view |

Messages from other networks only go to a plugin that has the permission `read` (section 12).
Without it, `message` holds only `id`, `chat`, `out`, `kind` and `date`.

## 5. `when`: where an item shows

A small language so that the interface can decide without asking the plugin. It must be fast,
because it is evaluated every time a menu opens.

```
expr    := or
or      := and ("||" and)*
and     := not ("&&" not)*
not     := "!" not | cmp
cmp     := value (("==" | "!=" | "in" | "=~") value)?
value   := path | string | number | true | false | list | "(" expr ")"
path    := name ("." name)*
list    := "[" value ("," value)* "]"
```

- `path` reads the context (4.10), plus `self` (this plugin's id), `connected` (this plugin's
  network is connected), `inChat`, `caps.<capability>` (section 9), `settings.<key>` and
  `state.<item>.<field>`.
- `=~` is a case-insensitive "contains" on text, never a regular expression. This keeps
  evaluation from hanging.
- An unknown path is `undefined`, which is false and equal to nothing.
- An expression that does not parse makes the item a problem line at load time, never at
  click time.
- Examples: `net == self`, `kind in ['group', 'channel'] && admin`, `!message.out && message.text != ''`,
  `caps.voice_call`, `settings.enabled_everywhere || net == self`.

The parser lives in `src/lib/when.ts` (about 120 lines) with tests in `src/lib/when.test.ts`.
Rust only checks the syntax, through the same grammar in `contrib.rs`, so errors show at start.

## 6. Views: panels and tabs drawn from data

A view is an area the plugin fills with a tree of nodes. MultiZilla draws it with its own
components and styles, so it matches the theme.

```json
"views": [
  { "id": "stats", "title": "Statistics", "where": "tab" },
  { "id": "rules", "title": "Auto-reply rules", "where": "panel" },
  { "id": "side",  "title": "Translate", "where": "sidebar" }
]
```

| `where` | Shown as | Change |
|---|---|---|
| `panel` | an overlay like *Search* (`Overlay.svelte`) | `Panel` gets `` `plugin:${string}` `` and `App.svelte:281` a branch |
| `tab` | a tab, key `view:<plugin>.<view>` | `isChat` already excludes `view:`. `App.svelte:218` and `Tabs.svelte:170` treat it like `MAP`. |
| `sidebar` | a pane below or instead of the members list, per chat | `App.svelte` next to `Members` |

When a view opens, MultiZilla asks for its content:

```json
→ {"id": 20, "method": "view", "params": {"view": "stats", "context": {"chat": "tg:1"}}}
← {"id": 20, "result": {"title": "Statistics", "body": [ …nodes… ]}}
```

The plugin changes it later with an event, either all of it or one node by its `id`:

```json
{"event": "view", "view": "stats", "body": [ … ]}
{"event": "view_patch", "view": "stats", "node": "count", "set": { "text": "1 204 messages" }}
```

### Nodes

Every node has `type` and optionally `id`. Text is always plain text.

| `type` | Fields | Drawn as |
|---|---|---|
| `heading` | `text`, `level` (1–3) | `h2`–`h4` |
| `text` | `text`, `muted`, `mono`, `wrap` | paragraph |
| `rich` | `text` in the format of 8.2 | paragraph with bold, italic, code, links |
| `row` / `column` | `children`, `gap` | flex |
| `list` | `items: [{ id, title, sub, icon, badge }]`, `select` (single/multi), `actions` | list, double-click sends `view_event` |
| `table` | `columns: [{ key, title, align }]`, `rows`, `sort` | table, sortable columns |
| `button` | `id`, `label`, `primary`, `danger`, `confirm` (question first) | button |
| `input` | `id`, `label`, `value`, `placeholder`, `kind` (text, password, number, search, textarea) | field |
| `select` | `id`, `label`, `value`, `options` | choice list |
| `checkbox` | `id`, `label`, `value` | check box |
| `image` | `src` (file in the plugin folder or `data_dir`, or `data:`), `width`, `height`, `alt` | picture |
| `progress` | `value` (0–1), `text` | bar |
| `chart` | `kind` (bar, line), `series`, `labels` | simple SVG chart, drawn with `--p0`…`--p8` |
| `link` | `text`, `url` (http(s)) or `chat` (a key) | link |
| `separator` | | line |

What the user does comes back as a notification or a request:

```json
→ {"id": 21, "method": "view_event", "params": {"view": "rules", "node": "save", "type": "click",
     "values": {"pattern": "hello", "reply": "hi!", "on": true}}}
← {"id": 21, "result": {"flash": "Saved."}}
```

`values` holds the current value of every `input`, `select` and `checkbox` in the view, so a
form needs no extra round trips. `type` is `click`, `change` (debounced 300 ms for text),
`select` or `open` (a double-click in a list). The answer is handled as in section 4.

The new component is `src/components/PluginView.svelte` (with `ViewNode.svelte` drawing nodes
recursively). Limits: 5000 nodes and 2 MB per view, and a view that exceeds them shows an error
instead.

## 7. Hooks: plugins that are not networks

A hook is a point where MultiZilla asks the plugin before or after something happens.

```json
"hooks": [
  { "on": "before_send", "when": "net != 'irc'" },
  { "on": "message", "when": "kind == 'private'" },
  { "on": "chat_facts" }
]
```

| Hook | Kind | Params | Answer |
|---|---|---|---|
| `before_send` | request, **1.5 s** | `chat`, `text`, `reply_to` | `null` (unchanged), `{text}` (changed), `{cancel: "reason"}` |
| `message` | notification | `message` (incoming, after it is filed) | |
| `message_sent` | notification | `message` (own) | |
| `chat_open` | notification | `chat` | |
| `chat_facts` | request, 1.5 s | `chat` | `{facts: [{label, value}]}` |
| `render` | request, 300 ms | `message` | `{annotate}` or `{badges: ["🌐"]}` |
| `notify` | request, 300 ms | `message`, `title`, `body` | `null`, `{suppress: true}` or `{title, body}` |
| `startup` | notification | `networks` | |

- **Order.** Several plugins with `before_send` run one after another, in plugin order, each
  getting the previous one's text.
- **Timeouts.** A plugin that does not answer in time is skipped, and the text goes as it is.
  After three timeouts in a row, MultiZilla turns that hook off for the session and says so
  in the MultiZilla tab: "Translate: before_send turned off, the plugin answered too slowly."
- **Where.** `before_send` lives in Rust's `send_text` (`lib.rs:336`), so it also covers
  `/commands` that send. `message` sits where the `message` event is emitted (for Telegram and
  Discord in `telegram.rs` and `discord.rs`, for plugins in `add_message`): one function
  `hooks::incoming(&Message)` called from all three. `render` is applied in the interface
  (`MessageList`) with a cache per message id, never blocking the drawing. A slow answer just
  shows up a moment later.
- **Permissions.** `message`, `message_sent`, `render`, `notify` and `before_send` on chats of
  other networks need the permission `read` (and `before_send` also `send`). See section 12.

This gives the "plugin that is no network" its purpose: translation, auto-reply, logging to a
file, keyword alerts, statistics.

## 8. The network protocol: what is missing

### 8.1 Message fields

`message_from` reads these as well:

| Field | Type | Becomes |
|---|---|---|
| `format` | `"plain"` (default) or `"markdown"` | see 8.2 |
| `media` | list of media (8.3) | `Message.media` |
| `reactions` | `[{emoji, count, mine, who?}]` | `Message.reactions` |
| `buttons` | `[[{text, kind: "callback"/"url"/"copy", data}]]` | `Message.buttons`; `callback` sends `press_button` |
| `poll` | as `Poll` in `model.rs:123` | `Message.poll`; votes go to `vote` |
| `forwarded` | string (from whom) | `Message.forwarded` |
| `thread` | string | `Message.thread` |
| `pinned` | bool | `Message.pinned` |
| `album` | string | groups photos as for Telegram |
| `reply_to` | string, or `{id, sender, snippet}` | `ReplyTo` with sender and snippet filled in |

New methods: `press_button` (`chat`, `id`, `data`) and `vote` (`chat`, `id`, `options`). A plugin
that lacks them answers `unsupported`.

### 8.2 Formatting

`format: "markdown"` allows a fixed subset: `**bold**`, `*italic*`, `~~strike~~`, `` `code` ``,
code blocks, `> quote`, `||spoiler||`, links `[text](https://…)` and mentions `@[name](user id)`.
Rust turns this into HTML in `format.rs` with a new `plugin_html()`. The function escapes
everything else, as `linkify` does now. HTML from a plugin is never let through.

### 8.3 Files, photos and media

A plugin cannot hand the window a file or URL to show, because the CSP and the asset scope
block that, and they should. Instead MultiZilla gets the file through the plugin:

```json
"media": [{ "kind": "photo", "name": "cat.jpg", "size": 182000, "width": 800, "height": 600,
            "file": "mxc://matrix.org/abc", "preview": "data:image/jpeg;base64,…" }]
```

- `file` is a token of the plugin's own choosing. To show or save it, MultiZilla sends
  **`download`** `{ file }` and the plugin answers `{ path }`: a file that it wrote **inside its
  `data_dir`**. Rust checks that the path really is inside it (canonicalised, no `..`, no links
  outside) and refuses it otherwise. `data_dir` is under `%APPDATA%\MultiZilla\plugin-data`,
  which the asset scope `$CONFIG/MultiZilla/**` already covers.
- The `download` command (`lib.rs:469`) gets a branch: a `file` of the form `<plugin id>|<token>`
  goes to the plugin. `Media.file` is filled in like that by `message_from`.
- `preview` may be a `data:` URL of at most 16 KB.
- **Chat photos** work the same way: `photo` may be a token. MultiZilla asks `download` and puts the
  path in `Chat.photo`. An `https://` photo is fetched once by Rust (at most 2 MB, image types
  only) into `plugin-data/<id>/.photos/` and replaced by that path. This fixes the bug from
  section 1 without widening the CSP.
- **Sending files** becomes a documented method: **`send_files`** with `chat`, `paths` (local
  paths that the user chose), `caption`, `reply_to`, `as_file`. The answer is like `send`. Today
  the interface sends this as the `act` op `files`, and Rust maps that to `send_files` for plugins.
- `file-progress` for large downloads: event `{"event": "progress", "file", "done", "size"}`.

### 8.4 Events

| Event | Fields | Becomes (existing interface event) |
|---|---|---|
| `typing` | `chat`, `name`, `typing` | `typing` (`store.svelte.ts:284`) |
| `presence` | `chat` or `user`, `online`, `seen` | updates `Chat.online` without resending the chat; `notify_online` works |
| `read` | `chat`, `unread` | `read` |
| `read_out` | `chat`, `upto` | `read-out`: the ✓✓ on own messages |
| `reaction` | `chat`, `id`, `emoji`, `delta`, `mine` | `reaction` |
| `message_id` | `chat`, `old`, `message` | `message-id`: a sent message gets its final id |
| `members` | `chat`, `members` (all) or `added`/`removed` | reloads `store.members` |
| `chat_info` | `chat`, the fields of `info` | updates `store.facts` |
| `notify` | `chat`, `title`, `body` | a notification without a message (calls, invitations) |
| `folders` | `[{id, title}]` | own folders in the chat list, as for Telegram (`folders` event) |
| `progress` | `file`, `done`, `size` | `file-progress` |

### 8.5 Accounts and login

- **Login steps.** A plugin can ask the user something during login without a settings page:
  `{"event": "ask", "ask": "code", "title": "Code from your app", "kind": "text"|"password"|"qr", "qr": "…"}`.
  MultiZilla shows it in the AskBar (`AskBar.svelte`) or with a QR code, and answers with the
  request `answer` `{ ask, value }`. This is what Discord-as-plugin and WhatsApp-like
  plugins need.
- **Identity photo:** `identity` gets `photo` (as 8.3).

## 9. Capabilities instead of `net === "tg"`

The interface decides in about 65 places what a network can do by its name (`c.net === "tg"`,
`!store.ready.tg`). For plugins that does not work. The plan is to let each network declare its
abilities, built-in ones included:

```json
"capabilities": ["edit", "delete", "react", "pin", "archive", "schedule", "stories", "new_group",
                 "new_channel", "add_contact", "voice_call", "files", "voice", "stickers", "gifs",
                 "polls", "topics", "block", "folders", "search", "directory", "members", "invite"]
```

- In `plugin.json`, and for Telegram as a constant in Rust (`telegram.rs`), passed along in
  `get_state`.
- `store.can(net, cap)` in the interface. `Menubar.svelte` then reads
  `disabled: !store.can(net, "schedule")` instead of `!tg`. The *New group* item is enabled when
  **some** connected network can do it, and asks which one if there are several.
- Items whose ability a network lacks are hidden in context menus and disabled in the menu
  bar (with the tooltip "Not possible on IRC"), never shown only to fail.
- Migration: a search for `net === "`, `.net === "`, `ready.tg`, `ready.dc`, `startsWith("tg:")`
  and `startsWith("dc:")` gives the list. Each one becomes a capability or stays
  (protocol-specific UI such as the Telegram login).

## 10. Loading, reloading and errors

### 10.1 A new plugin: ask before it runs

**Built (step 5)**, without the permissions line, which waits for `permissions` (step 16).

**Now:** a plugin that someone puts in `%APPDATA%\MultiZilla\plugins` starts at the next launch
without a question. `enabled()` (`plugins.rs:444`) is `true` by default for every plugin that is
not built in. A program that another program dropped there would run unnoticed.

**New:** MultiZilla asks whether to activate a new plugin, and right after that offers to add
an account. This applies only to plugins the user put there themselves. Plugins that the
installer placed are trusted, because the user chose them by installing.

**Where a plugin comes from.** `Manifest` gets `origin`, set by `discover()` from the folder it
was found in (`folders()`, `plugins.rs:135`):

| `origin` | Folder | Default without a decision | Asked? |
|---|---|---|---|
| `builtin` | compiled in (IRC, Matrix, later Discord) | off, except IRC (as now) | no |
| `installed` | `plugins` next to `multizilla.exe` (the installer puts them there; under Program Files only an administrator can add to it) | **on** | no |
| `user` | `%APPDATA%\MultiZilla\plugins` | **off** | **yes** |

**What counts as new.** A `user` plugin whose `plugins.<id>` in `config.json` has no `enabled`
yet: nobody has decided about it. A plugin that was already on or off keeps that. After the
update, a plugin that someone already used without a decision (the `echo` example, say) is asked
about once. That is intended.

**When MultiZilla asks:**
- At start, once `started` is true and no other panel is open, never during the first-start
  wizard (`isNew`). The wizard lists every plugin already (`Wizard.svelte:105`) and its *Finish*
  stores a decision for each, so nothing is asked twice.
- After a rescan or when the folder watcher (10.2) finds a new plugin, while MultiZilla runs.
- Not in demo mode.
- With several new plugins: one question per plugin, one after another, in the order of
  `discover()`.

**The question.** It is an in-window dialog, the existing `store.choose()` (`store.svelte.ts:532`,
panel `choose`), never an operating-system window:

> **New plugin found: Echo 1.0**
> Answers every message, an example plugin.
> Folder: `C:\Users\…\AppData\Roaming\MultiZilla\plugins\echo`
> Wants to: read messages from all your networks; send messages on your behalf.
> Only activate plugins that you trust. A plugin is a program that can do on this computer
> whatever you can.

| Button | Shown when | What it does |
|---|---|---|
| **Activate and add an account** | `network` is true and the plugin has `settings` (it needs a login) | stores `enabled: true` and `granted` (section 12), starts it, opens its page in Preferences › Networks & accounts (`prefsPage = "plugin:<id>"`) to fill in the login. With an `ask` login (8.5) the start itself asks the questions. |
| **Activate** | no account needed: no `settings`, or `network: false` | stores `enabled: true` and `granted`, starts it, says "Echo is on." in the MultiZilla tab |
| **Not now** | always; also Esc or closing the dialog | stores nothing. The plugin stays off, and MultiZilla asks again at the next start. |
| **Don't activate** | always | stores `enabled: false`. It is never asked again, and the plugin can still be switched on later on its page. |

The *Wants to* line only appears for plugins with `permissions` (section 12). This dialog
replaces the separate permissions question: one question per plugin, not two.

**In Preferences.** The plugin's page shows a `user` plugin that is still undecided as "New:
not activated yet", with the same *Activate* button. The status bar does not show plugins that
are off (`StatusBar.svelte:8` already filters on `enabled`).

**An update of a plugin.** On a version change, MultiZilla notes it in the MultiZilla tab: "Echo
updated: 1.0 → 1.1." If the new version asks for permissions that were not granted, the plugin
is **not** started and the dialog comes again, now with "Echo 1.1 wants more than before: …",
and only *Allow* or *Don't activate*. The plugin keeps its account.

**Rust:**
- `Manifest.origin: Origin` (`Builtin`, `Installed`, `User`). `discover()` knows the folder index:
  0 is `User`, 1 is `Installed`.
- `enabled()` becomes: the stored `enabled` if there is one, otherwise `origin == Installed`, with
  IRC's own rule unchanged. `start_all` needs no change, because it already only starts enabled
  plugins.
- `describe()` adds `origin`, `new` (`User` without a decision), `permissions` and `granted`.
- New command `plugin_decide(id, enable: bool)`: stores `enabled` and, if `enable`, `granted =
  permissions` and `seen_version`, in one `cfg.save()`, then starts the plugin. The Wizard's
  separate `setConfig` + `pluginStart` (`Wizard.svelte:64-74`) can use it too.
- Tests: `enabled()` for each origin with and without a decision. New permissions mean not
  enabled until decided again.

**Interface:**
- `src/lib/newplugins.ts`: `pending(plugins, config): PluginInfo[]`, a pure function so that
  vitest can test it, and `askNext()`, which shows the dialog for the first one and calls itself
  again after each answer.
- `store.init()` calls `askNext()` after `setPlugins` when neither `isNew` nor `demo` is set.
  `reloadPlugins()` and the `plugins-changed` event call it as well.
- New texts (through `npm run i18n` and `locale/nl.po`): the title, "Folder: {path}", "Wants
  to: {list}", the three permission descriptions, the warning, the four buttons, "New: not
  activated yet", "{name} is on.", "{name} updated: {old} → {new}." and "{name} {version} wants
  more than before: {list}".

**Documentation:** `docs/plugins/README.md` › *Where plugins live*: "MultiZilla asks before a new plugin
in the settings folder runs. Plugins next to `multizilla.exe` are trusted and start by
themselves." `CHANGELOG.md`: "New plugins in the plugins folder no longer start by themselves:
MultiZilla asks first, and then offers to add an account."

### 10.2 Reloading and errors

- **Rescan without a restart.** Preferences › Plugins gets *Look for new plugins*. It calls a new
  command `plugins_rescan`, which runs `discover()` again, adds new manifests to `list`, and
  updates changed ones for plugins that are not running. It also emits `plugins-changed`, after
  which `store.reloadPlugins()` runs and the contributions are rebuilt.
- **Watching the folder.** With the `notify` crate on `%APPDATA%\MultiZilla\plugins`, a changed
  `plugin.json` triggers the same rescan (debounced 1 s). A running plugin keeps running, and its
  page says "Changed: restart to use the new version."
- **Removing.** A plugin whose folder is gone stops and is removed from the list. Its settings
  stay in `config.json`, so putting the folder back restores it.
- **On and off.** Already per plugin. Off means: not started, and contributions hidden. A plugin
  that has stopped or crashed keeps its static contributions visible but disabled, with the
  tooltip "Translate is not running."
- **Problems page.** `problems` are now shown once as lines at the start. Preferences › Plugins
  gets a list *Problems* with each problem: the file, what was wrong, and a *Open the file* button.
  This covers bad `contributes` items, `when` errors and refused keys.
- **Developer mode.** A setting `plugin_dev` adds a *Reload* button per plugin and a *Protocol log*
  view that shows the last 500 lines in both directions (secrets of type `password` masked).
  This view uses the same view mechanism (section 6) as a built-in pseudo-plugin.
- **Version check.** `api` higher than known, or `min_version` higher than this MultiZilla: not
  loaded, with a problem line saying which version is needed.

## 11. Translation

- Labels, tooltips, help, setting labels and view text are English in `plugin.json`.
- `l10n` holds translations per language code: `{ "nl": { "<English>": "<Dutch>" } }`. Larger
  plugins may use `l10n: "locale"`, a folder with `<lang>.json` files of the same shape.
- The interface's `t()` (`i18n.svelte.ts`) gets a variant `pt(pluginId, text, vars)`: the plugin's
  table first, then MultiZilla's own catalogue (so common words such as "Delete" are translated
  anyway), then the text as it is. `{name}` placeholders work as in `t()`.
- Text that the plugin sends at run time (views, `info`, errors) is already in the user's
  language: `start` passes `language`, and a change of language sends the notification
  `settings` again with `language`.

## 12. Security

A plugin is a program the user installed, so it can do anything on the computer already. The
point is that it cannot use **MultiZilla** to reach further than the user expects: other
networks' messages and tokens, the window, the web.

**Permissions** in `plugin.json`:

```json
"permissions": ["read", "send"]
```

| Permission | Allows |
|---|---|
| (none) | its own network; contributions in its own chats; views; status bar |
| `read` | full messages of other networks in `context`, and hooks on them |
| `send` | sending in chats of other networks (`send` answer, `before_send` changes) |
| `chats` | the list of all chats (`act` `list_chats`), for a statistics plugin |
| `internet` | `fetch` from its web view (12.1), only to the hosts listed in `"internet"` |

MultiZilla asks for the permissions in the same dialog that asks whether to activate a new
plugin (10.1): "Wants to: read messages from all your networks; send messages on your behalf."
Activating stores them in `plugins.<id>.granted`. A version that asks for more does not start
until the user allows it (10.1, *An update of a plugin*). Plugins placed by the installer get
their permissions without a question, as they start without one.

**What never goes to a plugin:** tokens, sessions, `config.json` other than its own settings,
the other plugins' settings, and file paths outside what the user chose.

**What a plugin can never put in the window:** HTML, scripts, CSS (except through themes,
section 13.6), images outside its own folder or `data_dir`, and `http`/`file` URLs in `img`.
The CSP in `tauri.conf.json` stays as it is.

**Limits:** a line of at most 4 MB (longer lines are dropped and logged), at most 200
contributions per plugin, a view as in section 6, and `ui_state` at most 20 times per second
(more are merged).

**Confirmation:** an `invoke` answer with `send` to a chat the user is not looking at asks first,
unless the plugin has `send`. `open_url` keeps its http(s) rule.

### 12.1 JavaScript in the window, only in a sandbox

Some plugins want more than the views of section 6 can draw: a chart, a game, a map, an editor.
They may bring their own HTML and JavaScript, under the rules below. They follow the usual
practice for code from others in a web page: **isolate it, give it nothing by default, and
let it ask for each thing through one narrow, checked channel.**

**Where it runs.**

- In an `<iframe sandbox="allow-scripts">`, in a panel or a tab, never in MultiZilla's own
  page. Without `allow-same-origin` the frame has an opaque origin: no access to MultiZilla's
  DOM, `localStorage`, cookies or the `window.__TAURI__` objects, and nothing it can reach
  through `window.parent` except `postMessage`.
- Not in the sandbox list either: `allow-popups`, `allow-top-navigation`, `allow-modals`,
  `allow-forms`, `allow-downloads`, `allow-pointer-lock`. A plugin cannot open windows, move the
  main page elsewhere, show `alert()` boxes over MultiZilla or start downloads.
- `allow="..."` stays empty: no camera, microphone, location, clipboard or full screen.
- The frame only fills its own box. It cannot draw over the rest of the window, so it cannot
  imitate MultiZilla's dialogs (no clickjacking). Its tab or panel always shows the plugin's
  name and icon, drawn by MultiZilla.

**Where the code comes from.**

- Only from the plugin's own folder, through a separate scheme that Rust serves
  (`mzplugin://<id>/…`, on Windows `http://mzplugin.localhost/<id>/…`). Each plugin is its own
  path with its own CSP; nothing outside the folder (`..`, links) is served.
- The CSP of every response: `default-src 'none'; script-src 'self'; style-src 'self'
  'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'none';
  frame-ancestors <MultiZilla's own origin>`. So: no code from the internet, no `eval`, no
  inline `<script>`, no `fetch` or WebSocket of its own. What a reviewer saw in the folder is
  what runs.
- MultiZilla's own CSP gets `frame-src` for this scheme only.
- Tauri's capabilities name MultiZilla's own origin only, so the plugin scheme can call no
  command, even if a future Tauri version were to put its IPC script into frames. A test
  checks this: a frame from the plugin scheme that calls `invoke` gets a refusal.

**How it talks to MultiZilla.**

- `postMessage` with a small library (`mz.js`, served by MultiZilla at
  `mzplugin://<id>/_mz.js`): `mz.call(method, params)` → promise, `mz.on(event, fn)`.
- MultiZilla checks every message: `event.source` must be that plugin's own frame, the
  message must match a schema, and the method must be in the list below. Anything else is
  dropped and logged once.
- Every method maps to a permission of 12, checked in MultiZilla, not in the frame:

| Method | Needs |
|---|---|
| `theme()` → the theme's variables; event `theme` when it changes | nothing |
| `settings()` / `set_setting(key, value)`: its own settings | nothing |
| `storage.get/set/remove`: its own small store, at most 1 MB, in `data_dir` | nothing |
| `ask(method, params)`: a request to its own process (the program of the plugin) | nothing |
| `context()`: the chat in front, its title and network | nothing |
| `messages(chat, n)`, events `message` | `read` |
| `send(chat, text)` | `send` (and the confirmation of 12) |
| `chats()` | `chats` |
| `fetch(url, init)`: done by Rust, only to the hosts in `"internet": ["api.deepl.com"]` of `plugin.json`, shown in the activation question | `internet` |
| `open_url(url)`: http(s) only, asks first | nothing |

- No method gives tokens, sessions, file paths or other plugins' data. Text it sends back is
  shown as text, never as HTML in MultiZilla's page.
- Limits: 100 calls per second, messages at most 1 MB, 10 seconds per call. A frame that keeps
  breaking them is unloaded and the user is told which plugin it was.

**Stability.** A frame that throws, hangs or uses too much memory takes only itself down:
MultiZilla shows *{plugin} stopped working* in its box, with *Reload*. A frame with no visible
tab is unloaded after 5 minutes, so a forgotten plugin page does not keep running.

**plugin.json:**

```json
"contributes": {
  "webviews": [
    { "id": "stats", "title": "Statistics", "entry": "web/stats.html", "where": "tab" }
  ]
},
"permissions": ["chats", "internet"],
"internet": ["api.example.org"]
```

`where` is `tab` or `panel`. The entry is a file in the plugin's folder.

**Review.** In the catalogue ([addons-catalog.md](addons-catalog.md)), a plugin with
`webviews` gets the same review as any plugin; the CSP guarantees that the reviewed files are
the only code that runs, so minified code without its source is refused.

## 13. Themes

### 13.1 Now

- Colours are CSS variables in `src/app.css:3-43`, one block per scheme: `default`, `dark`,
  `light`. `data-scheme` on `<html>` chooses one.
- `store.applyLook()` (`store.svelte.ts:1041`) maps the stored names `Standaard`, `Donker`,
  `Licht` (names that 0.4 still writes) to these three.
- The choice is fixed in four places: `Prefs.svelte:207`, `Wizard.svelte:113`, `/motif` and
  `/scheme` in `commands.ts:195`, and `applyLook`.
- Fonts: `data-font` with four fixed families (`app.css:52-55`), size via `--font-size`.
- About 50 colours are written directly in components (13.4), so a theme does not reach them.

### 13.2 A theme file

A theme is a JSON file. It lives in `%APPDATA%\MultiZilla\themes\<id>.json`, in `themes` next to
`multizilla.exe`, or in a plugin (`contributes.themes`).

```json
{
  "id": "solarized-dark",
  "name": "Solarized dark",
  "author": "Someone",
  "base": "dark",
  "vars": {
    "--bg": "#002b36", "--fg": "#839496", "--accent": "#268bd2",
    "--p0": "#dc322f", "--p1": "#268bd2"
  },
  "fonts": { "ui": "Segoe UI", "chat": "Cascadia Mono", "size": 13 },
  "css": "solarized-dark.css",
  "l10n": { "nl": { "Solarized dark": "Solarized donker" } }
}
```

| Field | Meaning |
|---|---|
| `id` | Unique, as plugin ids. `default`, `dark`, `light` and `auto` are reserved for the built-in ones. |
| `name` | Shown in the choice list |
| `base` | `light` or `dark`: every variable the theme leaves out comes from this built-in theme, and it sets `color-scheme` (scroll bars, form controls, date pickers) |
| `vars` | Only the variables of 13.3. Values must be colours (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`, `hsla()`, `transparent`) or, for `--radius` and `--shadow`, lengths and shadow lists. Anything else, a `url(…)` for example, is refused. |
| `fonts` | `ui` and `chat`: font family names (letters, digits, spaces, `-`), with MultiZilla's emoji font always put in front. `size`: the default text size. The user's own choices in Preferences win. |
| `css` | Optional extra CSS (13.6) |

### 13.3 Variables

The existing ones, grouped and documented, become the theme interface:

| Group | Variables |
|---|---|
| Window | `--bg`, `--fg`, `--sep`, `--panel`, `--strip`, `--accent`, `--select`, `--error`, `--link` |
| Chat text | `--nickcol`, `--nick-self`, `--info`, `--join`, `--part`, `--time`, `--quote`, `--hilite` |
| Name colours | `--p0` … `--p8` |
| Header | `--header-bg`, `--header-lab`, `--header-val` |
| Tabs | `--tabbar`, `--tab`, `--tab-sel`, `--tab-fg`, `--activity`, `--attention` |
| Chat list | `--list-bg`, `--list-fg`, `--list-off` |
| Input | `--input-bg`, `--input-fg` |

New, to replace the colours written directly in the components:

| New variable | Light / dark | Replaces |
|---|---|---|
| `--online` | `#2ea043` / `#3fb950` | `AddAccount.svelte:385`, `Avatar.svelte:30`, `Members.svelte:79`, `Prefs.svelte:474`, `StatusBar.svelte:29`, `MessageList.svelte:594` |
| `--danger`, `--on-danger` | `#c62828`, `#fff` | `AskBar.svelte:29`, `StatusBar.svelte:31`, `App.svelte:314` |
| `--spell` | `#e02020` | `InputLine.svelte:435`, `437-438` |
| `--on-accent` | `#fff` | `Avatar.svelte:27`, `Sidebar.svelte:247`, `Topics.svelte:36` |
| `--shadow` | `0 4px 14px rgba(0,0,0,.2)` | `ContextMenu.svelte:47`, `DropList.svelte:56`, `Menubar.svelte:220`, `MessageList.svelte:605` |
| `--overlay-dim`, `--overlay-shadow` | `rgba(0,0,0,.3)` | `Overlay.svelte:22-23`, `App.svelte:314` |
| `--drop-target` | `color-mix(in srgb, var(--accent) 18%, transparent)` | `App.svelte:316` |
| `--map-me`, `--map-other` | `#1f5fbf`, `#777` | `FriendsMap.svelte:96-97` |
| `--radius` | `3px` | the `border-radius` values in `app.css` and components |

These stay fixed on purpose, because they sit on top of photos and video and must stay readable
whatever the theme: the viewer (`Viewer.svelte:102-114`), the play and duration labels over
media (`MessageList.svelte:572-576`, `SharedMedia.svelte:98`) and the white QR background
(`TgLogin.svelte:148`). A comment in each file says why.

`src/lib/theme-vars.ts` lists every variable with its group and a description. Preferences,
validation and the theme editor (13.7) read from there, and a test checks that every
`var(--…)` in `src/` is in that list.

### 13.4 Choosing a theme

- Built-in themes become theme files in `src/themes/` (`default.json`, `dark.json`,
  `light.json`), loaded with the rest. `app.css` keeps only the default values on `:root`, so
  the window looks right even before a theme is applied.
- **`auto`** follows Windows: `light`/`default` or `dark` through
  `matchMedia("(prefers-color-scheme: dark)")`, changing live. Two settings say which theme
  `auto` uses for light and for dark (`theme_light`, `theme_dark`).
- **Config.** `scheme` gets theme ids, built-in and custom alike; there is no separate key.
  `applyLook` still reads the values that 0.4 writes (`Standaard`→`default`, `Donker`→`dark`,
  `Licht`→`light`) and writes the new value at the next save. The old Python version is gone and
  needs no compatibility.
- **Applying.** `applyLook()` sets `root.dataset.scheme = theme.base` (for the `color-scheme`
  rule) and every variable with `root.style.setProperty`. Removing the previous theme's
  variables first avoids leftovers.
- **Lists.** Preferences › General, the wizard and `/motif` list all themes, built-in first and then
  alphabetically, with a small colour preview (bg, fg, accent, three name colours) next to each name.
- **Live editing.** Rust watches the themes folder with the same watcher as plugins (section 10).
  A changed file of the active theme is applied straight away, which is handy while making one.
- **Errors.** A theme with refused values still loads, without those values. The problems are
  listed in Preferences under the choice list with the file name.

### 13.5 Rust

- `src-tauri/src/themes.rs`: `discover() -> (Vec<Theme>, Vec<String>)`, folders as for plugins,
  plus `contributes.themes` of the plugins (paths relative to the plugin folder).
- Validation of `vars` and `fonts` in Rust (one place, tested), with the variable list from
  `theme-vars.ts` generated into a Rust constant by `build.rs`, or written down twice with a test
  that compares them. The second is simpler.
- Commands `themes_list` and `themes_folder`. An event `themes-changed` from the watcher.

### 13.6 Extra CSS

Variables cover colours, fonts, corners and shadows. Some people will want more (wider tabs,
other spacing). `css` allows that, with rules:

- The file is read by Rust, at most 64 KB, and put in a `<style id="theme-css">` element.
- Refused: `@import`, `url(` (pictures and fonts from outside would let a theme track when
  MultiZilla is used), `expression(`, `behavior:`, `-moz-binding`, `javascript:`, and `</style`.
  A theme with any of these loads without its CSS, and the problem is shown.
- The CSP keeps `style-src 'self' 'unsafe-inline'`, so nothing changes there. `img-src` and
  `font-src` don't allow outside addresses, so even a missed `url()` loads nothing.
- Class names in MultiZilla are not a stable interface. The documentation says so: CSS that
  works today may break in the next version, and variables will not.

### 13.7 Making a theme

- Preferences › General › *Edit theme…* opens a view with every variable of 13.3, grouped, each
  with a colour picker, and a live preview in the window itself.
- *Save as…* writes `<id>.json` into the themes folder. *Open the themes folder* is next to it.
- `docs/themes.md` (new, for users and theme makers) gives the format, the variables with a
  screenshot that marks where each one shows, and one example theme in `themes/example.json` in
  the repository.

## 14. Emoticon sets

### 14.1 Now

- One set is built in: emesene's, in `public/emoticons/emesene` (an SVG and a PNG per picture,
  and `Emoticons.plist`, emesene's Adium-style list of text smileys such as `:)`).
- Which emoji get which picture is written in the code: `FILES` in `src/lib/emoticons.ts`.
  The text smileys come from the plist, loaded once by `loadSmileys()`.
- `emoticons` in config.json is `system` or `emesene`, chosen in View › Emoticons
  (`Menubar.svelte:103-104`) and Preferences (`Prefs.svelte:226`).
- Emoji without a picture in the set stay system emoji. A message of only 1 to 3 emoji is shown
  large, with pictures or without.

### 14.2 A set

A set is a folder with `set.json` and its pictures. It lives in
`%APPDATA%\MultiZilla\emoticons\<id>\`, in `emoticons\<id>\` next to `multizilla.exe`, or in a
plugin (`contributes.emoticons`, a path to the set's folder relative to the plugin folder).

```json
{
  "id": "tango",
  "name": "Tango smileys",
  "author": "Someone",
  "license": "CC BY-SA 3.0",
  "version": "1.0",
  "size": 24,
  "emoticons": [
    { "file": "smile.svg", "emoji": ["😀", "😃", "🙂"], "text": [":)", ":-)"] },
    { "file": "heart.png", "emoji": ["❤", "💖"], "text": ["<3"] },
    { "file": "party.gif", "emoji": ["🥳"] }
  ],
  "l10n": { "nl": { "Tango smileys": "Tango-smileys" } }
}
```

| Field | Meaning |
|---|---|
| `id` | Unique, lower case, as theme ids. `system` is reserved, `emesene` is the built-in set. |
| `name`, `author`, `license`, `version` | Shown in the choice list and on the set's line in Preferences. `license` is required: sets are often taken from other projects, and the user should see under what terms. |
| `size` | The size in pixels the pictures were drawn for. Pictures are shown at the text height; `size` only decides whether a PNG is sharp enough (14.4). |
| `emoticons` | One entry per picture. `file` is a file in the set's folder. `emoji`: the emoji it replaces. `text`: the text smileys it replaces. At least one of the two. |
| `l10n` | Translations of `name`, as for themes and plugins (section 11). |

**Adium sets work as they are.** A folder with an `Emoticons.plist` and no `set.json` (an
`.AdiumEmoticonset`, the format emesene, Adium and Pidgin's themes use) is read as a set: each
`Equivalents` string that is a single emoji goes to `emoji`, the rest to `text`. `id` is the
folder name, `name` the folder name without `.AdiumEmoticonset`. Because the plist has no
license field, such a set shows *license unknown* until a `set.json` is added. This makes the
many existing sets usable by copying a folder.

**Matching** is what `emoticons.ts` does now:

- Emoji are matched per cluster (a pictograph with its modifiers and joined parts). The set's
  key is tried first as written, then without skin tone and `U+FE0F`, so `👍🏽` uses the
  picture of `👍` when the set has no picture of its own for it. Flags and joined emoji
  (`👨‍👩‍👧`) can have a picture of their own.
- Text smileys only count as a word of their own (not inside `a:b` or a link), longest first,
  as today. A smiley is 1 to 16 characters without spaces.
- Not in links (as today) and, new, not in code blocks and inline code, so `:)` in a piece of
  code stays as written. Never in what the user types: the input line stays plain text.
- **Only the display changes.** What is sent is always the emoji or the text: other people
  see what their own app shows. A set never makes MultiZilla send a picture.

### 14.3 Checks

Sets have no code, but they are files from strangers, shown in every chat. Rust checks them
when it reads the set (`emoticons.rs`, 14.5), so the interface only ever gets a clean list:

- `file` is a plain file name in the set's folder: no `/`, `\`, `..`, no link that points
  outside the folder (checked with the real path).
- Allowed: `.svg`, `.png`, `.webp`, `.gif`. Animated GIF and WebP are allowed; the
  *Reduce motion* setting of Windows (`prefers-reduced-motion`) shows them still.
- At most 256 KB per picture, 4 MB and 2000 pictures per set. Larger sets load the pictures
  that fit and report the rest.
- SVG: refused when it contains `<script`, `<foreignObject`, `on…=` attributes, or an `href`
  that is not a `#` fragment in the same file. The pictures are shown with `<img>`, where
  scripts never run and nothing from outside loads, so this is a second line, and it keeps a
  set that would be unsafe elsewhere out of the catalogue.
- Two pictures for the same emoji or smiley: the first wins, and the second is reported.
- A set with problems still loads, without what was refused. The problems are listed in
  Preferences under the choice list with the file name, as for themes (13.4).

### 14.4 Showing the pictures

- A set from outside the program's own files cannot be loaded with a normal URL. Rust serves
  it with a URI scheme of its own, `emoticon://<set>/<file>`, that answers only for files that
  are in the checked list of that set, with the right content type and
  `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'` for SVG. The CSP of
  the window gets `img-src emoticon:` (on Windows: `http://emoticon.localhost`).
- The built-in emesene set stays in `public/emoticons/emesene` and gets a `set.json`, written
  once from `FILES` and the plist. `FILES` leaves `emoticons.ts`, which becomes generic:
  `loadSet(id)` builds the emoji and smiley maps from the list Rust gives (`emoticon_set`).
- A PNG whose `size` is smaller than it is shown (large emoji-only messages, a high-DPI
  screen) looks soft. That is accepted, and Preferences says *best at small sizes* for such a
  set; SVG and larger PNGs avoid it.
- Pictures get `alt` (the emoji or smiley they replace) and `title` (same), so copying the
  text of a message copies the emoji, not nothing, and a screen reader reads it.

### 14.5 Choosing a set, and Rust

- `emoticons` in config.json takes the set's id. `system` (no pictures) and `emesene` keep
  their meaning, so nothing changes for people who already chose one.
- View › Emoticons becomes a submenu with *System emoji* and then every set, by name. The
  choice in Preferences › General lists the same, each with five of its pictures as preview,
  and *Open the emoticons folder*.
- When the chosen set is gone (removed, or its plugin is off), MultiZilla shows system emoji
  and says so in Preferences; the setting stays, so the set comes back with its plugin.
- `src-tauri/src/emoticons.rs`: `discover() -> (Vec<Set>, Vec<String>)` over the three places,
  with the checks of 14.3, tested. Commands `emoticon_sets` (id, name, author, license, five
  preview files, problems) and `emoticon_set` (the full list of one set). The watcher of
  section 10 also watches the emoticons folder, and a change to the active set reloads it
  (event `emoticons-changed`).
- `docs/themes.md` (13.7) gets a part about emoticon sets: the format, the Adium shortcut,
  and the checks, with the emesene `set.json` as example.

## 15. Order of work

Each step works on its own, has its tests, and goes in `CHANGELOG.md` when users notice it.

| # | Step | Main files | Tests |
|---|---|---|---|
| 1 | **Theme variables**: replace the colours of 13.3, add `theme-vars.ts` and the test that every `var(--…)` is listed | components, `app.css`, `src/lib/theme-vars.ts` | vitest |
| 2 | **Theme files**: `themes.rs`, built-in themes as JSON, `applyLook`, choice lists, `auto`, config migration, watcher | `themes.rs`, `store.svelte.ts`, `Prefs`, `Wizard`, `commands.ts` | cargo test (validation), vitest (migration) |
| 3 | **Theme editor** and `docs/themes.md` | new view in Prefs | |
| 3a | **Emoticon sets** (section 14): `emoticons.rs`, the `emoticon://` scheme, emesene as `set.json`, Adium sets, generic `emoticons.ts`, choice lists | `emoticons.rs`, `lib.rs`, `src/lib/emoticons.ts`, `Menubar`, `Prefs`, `tauri.conf.json` | cargo test (checks, Adium import, paths), vitest (matching) |
| 4 | **Fix plugin photos** (8.3: photo via Rust) | `plugins.rs` | cargo test |
| 5 | **Ask before a new plugin runs** (10.1): `origin`, `enabled()` default, `plugin_decide`, the dialog with *Activate and add an account*; the permissions line follows in step 16 | `plugins.rs`, `lib.rs`, `src/lib/newplugins.ts`, `store.svelte.ts`, `Prefs.svelte`, `Wizard.svelte` | cargo test (`enabled()` per origin), vitest (`pending()`) |
| 6 | **plugin.json v2** in Rust: `api`, `network`, `contributes`, `l10n`, validation, `describe()` | `plugins.rs`, `contrib.rs` | cargo test |
| 7 | **`when`** parser | `when.ts` | vitest, many cases |
| 8 | **`contrib.svelte.ts`**: registry, `menu()`, `invoke`, `runResult`, `pt()` | `src/lib/` | vitest with a fake plugin |
| 9 | **Commands and context menus** (4.1, 4.2 without menubar/tray) | `commands.ts`, `MessageList`, `Sidebar`, `Tabs`, `Members`, `InputLine`, `ContextMenu` (submenus) | vitest; demo plugin |
| 10 | **Menu bar, *Plugins* menu, keys, tray** | `Menubar`, `App.svelte`, `lib.rs` | |
| 11 | **Buttons, status bar, `ui_state`** | `ChatHeader`, `InputLine`, `MessageList`, `StatusBar` | |
| 12 | **Settings**: new field types, `settings` notification, extra pages | `Prefs.svelte`, `plugins.rs` | |
| 13 | **Views** (section 6) | `PluginView.svelte`, `ViewNode.svelte`, `App.svelte`, `Tabs.svelte` | vitest for the node renderer |
| 14 | **Network protocol** (section 8): message fields, markdown, media via `download`, `send_files`, events, `ask` | `plugins.rs`, `format.rs`, `lib.rs` | cargo test per field |
| 15 | **Capabilities** (section 9), one menu at a time | everywhere `net === "tg"` | |
| 16 | **Hooks** and **permissions** (sections 7, 12) | `hooks.rs`, `lib.rs`, `telegram.rs`, `discord.rs` | cargo test (timeouts, order) |
| 17 | **Rescan, watcher, problems page, developer mode** (section 10) | `plugins.rs`, `Prefs` | |
| 17a | **Sandboxed web views** (12.1): the scheme, CSP, `mz.js`, the checked message channel, limits; the test that the frame cannot `invoke` | `plugins.rs`, `webviews.rs`, `PluginFrame.svelte`, `tauri.conf.json`, capabilities | cargo test (paths, CSP), vitest (message checks), a manual test with a hostile example plugin |
| 18 | **Examples and docs**: `plugins/echo` gets a command, a message menu item, a status bar item and a view; a second example `plugins/translate-demo` (not a network, uses hooks); `docs/plugins/README.md` grows a section per contribution point | `plugins/`, `docs/` | manual, with the demo mode |
| 19 | **Catalogue** of themes, emoticon sets and plugins on GitHub Pages, with a cached, signed index: its own plan, [addons-catalog.md](addons-catalog.md) | `addons.rs`, `Addons.svelte`, a separate repository | see that plan |

Steps 1–5 (and 3a) are independent of the rest and can start at once. Step 5 changes what happens today
(plugins no longer start by themselves), so it should come first among the plugin steps. Steps
6–8 are the foundation of all plugin contributions. After step 9 a plugin can already add
commands and menu items, which covers most of what people will want.
