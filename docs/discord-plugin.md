# Plan: Discord as a plugin (MultiZilla 0.5)

Status: planned for 0.5, nothing built yet. In 0.4 Discord is built into MultiZilla.

The goal is to move Discord out of MultiZilla's core into a real plugin in
`plugins/discord`. Its own logic stays in Rust, as a separate program. MultiZilla only provides
the hidden discord.com window. This makes the plugin system carry a full network, and the
plugins folder then holds a real plugin, not only the example.

## Why

- Discord is the most fragile part of MultiZilla, because the Discord web app changes without
  warning. As a plugin, a crash on the Discord side doesn't take MultiZilla down. The plugin
  restarts from Preferences, and `agent.js` can be fixed without rebuilding MultiZilla.
- The core gets simpler. Every command in `lib.rs` has a `Net::Dc` branch, and the interface
  checks `net === "dc"` in about 75 places.
- The protocol extensions that Discord needs (rich messages, media, account actions) are
  useful to every plugin.

## Where Discord lives now

| Where | What |
|---|---|
| `src-tauri/src/discord.rs` (~860 lines) | The hidden discord.com window with `discord_agent.js`; converting Discord data to `Chat` and `Message` |
| `src-tauri/src/discord_more.rs` (~490 lines) | About 45 `act` operations: files, search, polls, kick/ban, whois, blocking, scheduling… |
| `src-tauri/src/format.rs` | `dc_html` and `dc_plain`: Discord markdown and mentions |
| `src-tauri/src/lib.rs` | `App.dc`, a `Net::Dc` branch in every command, plus `dc_start`, `dc_logout`, `dc_show` and `dc_event` |
| `capabilities/discord.json`, CSP in `tauri.conf.json` | A fixed IPC permission for discord.com; the Discord CDN in `img-src` and `media-src` |
| Interface | `store` (`identity`, `ready` and `netState` have a fixed key `dc`), the Discord-server filter in the sidebar, the Discord page in Preferences (log in, log out, show window), `AccountExtras`, invite links in `commands.ts`, Whois, wizard, demo |

## Options that were considered

| | Approach | Verdict |
|---|---|---|
| A | **Built-in plugin**, like IRC and Matrix: Discord speaks the plugin protocol over channels, still compiled in | Least work, but not a real plugin. Useful as an intermediate step. |
| B | **Webview plugin in JS**: `plugin.json` names a URL and a script, and the agent speaks the protocol itself | Files only, but about 1350 lines of Rust would have to be ported to JS. |
| C | **Own gateway client** (websocket and REST with the token, no browser) | Rejected: a higher risk that Discord blocks the account, and the login with captcha or QR would have to be rebuilt. |
| D | **Rust compiled to WASM** inside the page | Rejected: all state is lost whenever discord.com reloads, and it is harder to debug. |
| **E** | **Rust program plus a window provided by MultiZilla** | **Chosen.** |

## The chosen design

```
plugins/discord/
  plugin.json              "command": ["multizilla-discord.exe"],
                           "webview": ["https://discord.com/*"]
  multizilla-discord.exe   the current Discord logic, with stdin/stdout instead of AppHandle
  agent.js                 the current discord_agent.js
```

The plugin asks MultiZilla for a window, and MultiZilla passes on what the agent in that window
reports. All of these are one-way messages, so the protocol gets no requests from the plugin
that wait for an answer. Commands to the agent already carry a request id (`rid`) that comes
back in its events, and the plugin keeps that bookkeeping, as `discord.rs` does now.

```json
plugin → {"event": "webview_open", "url": "https://discord.com/app", "script": "agent.js", "visible": false, "title": "Discord – MultiZilla"}
plugin → {"event": "webview_eval", "js": "window.__mzcmd({...})"}
plugin → {"event": "webview_show"}
plugin → {"event": "webview_hide"}
plugin → {"event": "webview_close"}
host   → {"method": "webview_message", "params": {"payload": "..."}}
host   → {"method": "webview_closed"}
```

- `script` is a file in the plugin's folder. The plugin can also pass `init` with extra script
  that runs first, such as `window.__mztoken = "…"`.
- `webview_message` is what `dc_event` is now, and `webview_eval` replaces `window.eval` on
  the Discord window.

### What the host checks

- MultiZilla only opens URLs that match a pattern in the manifest's `webview` field. The
  window may not navigate to other origins.
- Each plugin gets at most one window, labelled `plugin-<id>`.
- The IPC permission is added at runtime with Tauri 2's `Manager::add_capability`, scoped to
  that window label, the `webview` URLs and one command: `plugin_webview_event`. This replaces
  the fixed `capabilities/discord.json`. **Check first** that runtime capabilities with
  `remote` URLs work as expected on Windows (WebView2) and Linux (WebKitGTK).
- The window is created from an async task, never from a synchronous command, because of the
  Windows deadlock (see CLAUDE.md).
- Closing the window with its close button only hides it. The window is closed for real when
  the plugin stops, crashes or sends `webview_close`.
- A plugin that asks for a window is shown as such in Preferences › Plugins ("opens
  discord.com in a hidden window"). A window gives a website access to one IPC command, which
  is no more than a plugin program can already do, but the user should know.

## Protocol extensions that Discord needs

These come first, because every plugin benefits from them and the existing plugins (echo,
Matrix) can test them.

1. **Rich messages**, as optional fields in *Message* (see `docs/plugins.md`):
   - `media`: a list of `{kind, url, name, size, width, height, thumb, duration}`
   - `reactions`: a list of `{emoji, count, mine}`
   - `reply`: `{id, sender, snippet}`
   - `forwarded`, `pinned`, `poll`, `buttons`, `album`, `thread`
   - embeds, as media of their own kind or as a quoted block
2. **Formatting without HTML from the plugin.** A message may carry `"format": "markdown"`
   with mentions already resolved to names. MultiZilla turns it into safe HTML with
   `format.rs`, generalising today's `dc_html` and `md_entities`, so a plugin can never put
   markup or scripts in the window.
3. **Media from any https host.** The CSP now lists only the Discord CDN. Plugin media goes
   through a proxy: Rust downloads it to a cache folder and the interface shows it through
   `asset:`. The CSP then no longer needs Discord's domains.
4. **Account actions** on a plugin's page in Preferences: buttons the manifest declares (or
   that a plugin reports in an event) that send an `act`, such as `login`, `logout` and
   `show_window`. "Show window" can also be a standard button for every plugin with
   `webview`.
5. **Capabilities.** A plugin says which features it has (`servers`, `whois`, `search`,
   `polls`, `files`, `invites`, `scheduled`…), in `plugin.json` or with an event at start. The
   interface shows or hides features based on these instead of `net === "dc"`.
6. **Grouping by server.** The sidebar's server filter uses the existing chat field `server`
   for every plugin. Discord's guild filter (`dc:g:<id>`) becomes the general
   `net:<id>:s:<server>`.

## Steps

1. **Tidy up (can be done in 0.4).** Commit `plugins/echo` and `docs/plugins.md`. Ship
   `plugins/` next to `multizilla.exe` through `bundle.resources`. Show the built-in plugins
   (IRC, Matrix) on the Plugins page too.
2. **Extend the protocol** (the section above), tested with echo and Matrix.
3. **Decouple the interface from `dc`**: capabilities, server grouping, plugin account pages,
   Whois and commands in `commands.ts`.
4. **Discord as a built-in plugin** (option A, an intermediate step): `discord.rs` speaks the
   protocol, and `Net::Dc` disappears from `lib.rs`. This shows the gaps in the protocol
   while everything is still in one program.
5. **Windows for plugins** in `plugins.rs`: the `webview` field, the `webview_*` messages,
   runtime capabilities, and closing on stop or crash. Test this with a small test plugin.
6. **Move Discord out**:
   - A cargo workspace with a small shared crate (`model.rs`, `format.rs`) used by
     MultiZilla and by `multizilla-discord`.
   - `AppHandle`, `emit` and `WebviewWindowBuilder` become lines on stdout, `on_event` is fed
     from `webview_message`, and `discord_agent.js` becomes `plugins/discord/agent.js`.
   - `tools\build.bat` builds the second program and copies the folder to `plugins\discord`
     next to `multizilla.exe`. The installer includes it.
   - Remove `discord.rs`, `discord_more.rs`, `capabilities/discord.json` and the Discord
     entries in the CSP from the core.

## Compatibility

- **Chat keys.** Pins, open tabs and `config.json` (shared with the old Python version) use
  `dc:<channel id>`. The plugin keeps the id `dc`. `RESERVED` in `plugins.rs` then allows `dc`
  for this plugin, and nothing has to be migrated.
- **Login.** On its first start the plugin copies `discord.token` from the settings folder to
  its own `data_dir`, and leaves the original in place for the Python version.
- **Settings.** `networks` in `config.json` containing `dc` keeps meaning "start Discord".
- **Without the plugin.** If the `plugins\discord` folder is missing, MultiZilla works
  without Discord. The wizard then doesn't offer Discord, instead of failing.

## Open questions

- Does `add_capability` with `remote` URLs work the same on WebView2 and WebKitGTK? (Step 5
  starts by testing this.)
- Can the plugin's window share the WebView2 profile of today's Discord window, so that users
  stay logged in after the move? Otherwise everyone logs in to Discord once more.
- Does voice and video through Discord's own window (TODO item 11) keep working when the
  window belongs to a plugin? It should, because the page is the same.
- Telegram could later follow the same pattern (TDLib in a program of its own), but that is a
  separate decision.
