# Plan: a catalogue of add-ons and themes

Status: design, nothing built yet. It comes after theme files (step 2 of
[plugin-ui-and-themes.md](plugin-ui-and-themes.md)), *ask before a new plugin runs* (step 5) and
`plugin.json` version 2 (step 6), because it installs exactly those things.

The goal: in *Preferences › Add-ons*, browse themes and plugins that others made, install one
with a click, and hear when there is a newer version. There is no server of our own:
the catalogue is a GitHub repository published with GitHub Pages.

## Contents

1. [The catalogue repository](#1-the-catalogue-repository)
2. [index.json](#2-indexjson)
3. [Trust and checks](#3-trust-and-checks)
4. [Caching](#4-caching)
5. [In MultiZilla](#5-in-multizilla)
6. [Installing, updating, removing](#6-installing-updating-removing)
7. [Privacy](#7-privacy)
8. [Order of work](#8-order-of-work)
9. [Open questions](#9-open-questions)

## 1. The catalogue repository

A separate public repository, `Smile4ever/MultiZilla-addons`:

```
themes/
  solarized-dark/
    theme.json          the theme itself (format: plugin-ui-and-themes.md, 13.2)
    theme.css           optional extra CSS (13.6)
    preview.png         screenshot, at most 200 KB, 800 × 500
plugins/
  translate/
    addon.json          where the plugin is and what it is (section 2)
    preview.png
tools/
  build-index.mjs       builds site/index.json from the folders, and checks them
  schema/               JSON schemas of theme.json and addon.json
site/                   what GitHub Pages publishes (built by CI, not committed)
.github/workflows/      check on every pull request, publish on main
```

- **Themes live in the repository itself.** They are small JSON and CSS without code, and
  MultiZilla checks them anyway (13.2, 13.6).
- **Plugins do not.** They are programs, with a build per platform, and GitHub Pages allows at
  most 100 MB per file and 1 GB per site. `addon.json` points to the author's own GitHub
  release and pins each file with its SHA-256 hash.
- **Adding or updating** is a pull request. CI checks it (section 3); merging it is the
  approval. A new version of a plugin is a pull request that changes `version`, the URLs and
  the hashes.
- **Pages** publishes `site/`: `index.json`, `index.json.sig`, the previews and themes, and a
  plain HTML page that lists everything for people browsing on the web.

Example `plugins/translate/addon.json`:

```json
{
  "id": "translate",
  "name": "Translate",
  "version": "1.2.0",
  "description": "Translates messages with DeepL.",
  "author": "Someone",
  "homepage": "https://github.com/someone/mz-translate",
  "license": "MIT",
  "min_version": "0.6.0",
  "api": 2,
  "network": false,
  "permissions": ["read_messages", "internet"],
  "files": {
    "windows-x64": { "url": "https://github.com/someone/mz-translate/releases/download/1.2.0/translate-windows-x64.zip", "sha256": "…", "size": 1830212 },
    "macos-arm64": { "url": "…", "sha256": "…", "size": 1702334 },
    "linux-x64":   { "url": "…", "sha256": "…", "size": 1755120 }
  }
}
```

A zip holds the plugin's folder as it goes into the plugins folder (`plugin.json` and its
program). A plugin without a build for your platform is shown greyed out, with the reason.

## 2. index.json

`tools/build-index.mjs` turns all folders into one file:

```json
{
  "format": 1,
  "generated": "2027-02-01T10:00:00Z",
  "serial": 42,
  "themes": [
    { "id": "solarized-dark", "name": "Solarized dark", "version": "1.0.1", "author": "Someone",
      "base": "dark", "min_version": "0.6.0",
      "files": { "theme.json": "sha256…", "theme.css": "sha256…" },
      "preview": "themes/solarized-dark/preview.png", "colors": ["#002b36", "#839496", "#268bd2"] }
  ],
  "plugins": [ { "…": "addon.json as above, plus", "preview": "plugins/translate/preview.png" } ]
}
```

- `format`: MultiZilla refuses a higher format it does not know, and keeps its cached copy.
- `serial`: goes up by one with every publication. MultiZilla never accepts an index with a lower
  serial than the one it has, so an old (signed) index cannot be replayed to hide an update.
- `colors`: the swatches for the list, so it needs no preview image to look right.
- The file stays small (a few KB per hundred items). Descriptions are plain text, at most
  300 characters.

## 3. Trust and checks

A plugin is a program that runs with the user's rights. What protects users:

1. **Review.** A pull request is merged only after a look at the plugin's source (linked from
   `homepage`). The CI below checks form, not intent.
2. **Pinned hashes.** MultiZilla installs a file only when its SHA-256 matches the index. A
   release that the author changes later no longer matches and is refused.
3. **A signed index.** CI signs `index.json` with minisign (`index.json.sig`); the public key
   is compiled into MultiZilla. If someone takes over the repository or Pages, they cannot get
   MultiZilla to install anything else, because the hashes are in the signed file. The
   private key is a GitHub Actions secret of the repository; a second key, kept offline, is
   also compiled in, for when the first must be replaced.
4. **Asking before it runs** (step 5 of the plugin plan) still applies after installing, with
   the permissions from `addon.json` shown (step 16). An installed plugin is marked
   *from the catalogue* (`origin: "catalogue"`).
5. **Withdrawing.** A plugin removed from the index for a reason gets an entry in
   `"withdrawn": [{"id": "…", "versions": ["1.2.0"], "reason": "…"}]`. MultiZilla stops that
   plugin, tells the user why, and offers to remove it.

The CI of the catalogue (on every pull request):

- `theme.json` and `addon.json` against their schema; ids unique, lower case, not reserved.
- Themes: the same checks as MultiZilla's own (variables, colour values, refused CSS), from a
  shared list so the two cannot drift apart.
- Plugins: downloads every file, checks hash and size, opens the zip, checks `plugin.json`
  (same `id`, `version` and `api` as `addon.json`), and refuses files outside one folder.
- `version` must go up compared with `main`.
- Previews: PNG, size and dimensions.

## 4. Caching

The index is fetched only when it may have changed, and never blocks the window.

**Where.** In MultiZilla's cache folder (`%LOCALAPPDATA%\org.itsafeature.MultiZilla\cache\addons\`
on Windows, the platform's cache folder elsewhere), not in `%APPDATA%\MultiZilla`: everything in
it can be fetched again.

```
cache/addons/
  index.json          the last valid index (signature checked)
  index.json.sig
  meta.json           { "etag": "…", "last_modified": "…", "fetched": 1738404000, "serial": 42 }
  previews/<sha256>.png
```

**When it is fetched.**

| Situation | What happens |
|---|---|
| *Add-ons* page opened, cache younger than 6 hours | The cached index is shown. No request. |
| *Add-ons* page opened, cache older | The cached index is shown at once; a conditional request runs in the background, and the list updates if something changed. |
| No cache yet | A request; the page shows *Loading the catalogue…* meanwhile. |
| Update check (on by default once an add-on is installed from the catalogue) | At most once every 24 hours, 2 minutes after start, never during the start itself. Usually a `304`: a few hundred bytes. |
| *Check now* button | A conditional request, whatever the age of the cache. |
| Offline or an error | The cached index stays in use, with *Catalogue of {date}; could not be updated: {reason}*. |

**Conditional requests.** GitHub Pages sends `ETag` and `Last-Modified`. MultiZilla stores
them and sends `If-None-Match` / `If-Modified-Since`; an unchanged index answers
`304 Not Modified` without a body, and only `fetched` in `meta.json` is updated. Pages itself
caches for 10 minutes (`Cache-Control: max-age=600`), so a newly merged add-on can take that
long to show; that is fine.

**Validity.** A new index replaces the cache only when its signature is right, its `format` is
known and its `serial` is not lower. Otherwise the old one stays and the problem is logged. The
cached copy is checked again when it is read, so a file changed on disk is not trusted either.

**Previews** are stored under their hash (from the index), so an unchanged picture is never
fetched twice and a changed one gets a new name. They are fetched only when they scroll into
view. Previews no longer in the index are removed when the cache passes 20 MB.

**Downloads** of plugins and themes are not cached beyond the installation: once installed,
the plugin folder is the copy.

## 5. In MultiZilla

**Rust** (`src-tauri/src/addons.rs`, new):

- `addons_index(force: bool) -> Index`: the cache logic of section 4, with `reqwest` (already a
  dependency), a 15-second timeout and a size limit of 2 MB.
- `addons_preview(id) -> path`: the cached picture, fetched if needed; shown through
  `convertFileSrc`, so the CSP needs no outside `img-src`.
- `addons_install(id)`, `addons_update(id)`, `addons_remove(id)`: section 6.
- Events `addons-progress` (`{id, done, size}`) and `addons-updates` (`{ids}`).
- Signature check with the `minisign-verify` crate (small, no other dependencies).

**Interface:**

- *Preferences › Add-ons*, with tabs *Themes*, *Plugins* and *Installed*. A search box, cards
  with preview, name, author, version and a button: *Install*, *Update*, *Installed* or
  *Not for this computer*.
- A theme can be tried before installing: *Preview* applies it until you leave the page.
- A dot on *Add-ons* in Preferences, and a line in the *MultiZilla* tab, when updates are
  available. No pop-ups.
- Settings: `addons_check` (check for updates by itself; default **on**, but it only runs while
  at least one add-on from the catalogue is installed, see section 7), and the catalogue address
  (`addons_url`, for testing a fork).

## 6. Installing, updating, removing

**Install.**

1. Download to a temporary folder, with progress.
2. Check size and SHA-256 against the index. Wrong: stop, delete, say what went wrong.
3. Unpack the zip, refusing paths with `..`, absolute paths and links.
4. Check `plugin.json` again (id, version, api, `min_version`).
5. Move the folder into the plugins folder (`%APPDATA%\MultiZilla\plugins\<id>`) or the theme
   into the themes folder in one step (rename), so a half installation never exists.
6. The plugin follows the normal path: *ask before it runs* (step 5).

**Update.** As install, into a new folder; the running plugin is stopped, the folders swapped,
and the plugin started again. Its settings are kept (they are stored apart from its folder).
If the new version fails to start, the old folder is put back and the user is told.

**Remove.** Stop, delete the folder; its settings stay unless the user also chooses *Forget its
settings*. Add-ons that the user put in the folder by hand are listed as *installed by hand*
and are never updated or removed by the catalogue.

## 7. Privacy

- Every request to Pages shows the user's IP address to GitHub. Someone who never installs an
  add-on never contacts the catalogue, unless they open *Add-ons* or press *Check now*.
- Someone who installs an add-on from the catalogue chose it, and wants to hear about fixes:
  from then on MultiZilla checks for updates by itself, at most once a day (section 4).
  The *Add-ons* page says so next to the setting, and it can be switched off there.
- No identifiers, no telemetry, no download counts: the request is a plain `GET` with the
  `User-Agent` `MultiZilla/<version>`.
- Themes may not load anything from outside (13.6), so an installed theme causes no requests.

## 8. Order of work

| # | Step | Where | Tests |
|---|---|---|---|
| 1 | The catalogue repository: folders, schemas, `build-index.mjs`, CI that checks and publishes, one example theme and the echo plugin as example | `MultiZilla-addons` | CI on its own pull requests |
| 2 | Signing: key pair, signing in CI, public keys in MultiZilla | both | cargo test with a test key |
| 3 | `addons.rs`: fetch, cache, conditional requests, signature, serial | `src-tauri/src/addons.rs` | cargo test against a local HTTP server (`304`, wrong signature, lower serial, offline) |
| 4 | *Add-ons* page with themes: list, preview, install, remove | `Prefs.svelte`, new `Addons.svelte` | vitest for the list logic |
| 5 | Plugins: download, hash, unpack, install, update with rollback | `addons.rs` | cargo test (zip with `..`, wrong hash, failed start) |
| 6 | Update check and withdrawn add-ons | `addons.rs`, `store.svelte.ts` | |
| 7 | Docs: `docs/addons.md` for users, the catalogue's README for authors (how to submit) | `docs/`, `MultiZilla-addons` | |

Themes (step 4) are useful on their own and carry the least risk, so they ship first.

## 9. Open questions

- Who reviews pull requests besides Geoffrey, once there are many?
- Plugins in a script language (Python, Node) need that runtime on the computer. List them
  with a *needs Python 3.10* note, or allow only self-contained programs?
- Signed builds of plugins (Windows SmartScreen, macOS Gatekeeper): a plugin from the
  catalogue is started by MultiZilla, not by the user, so this matters less, but macOS may
  still block an unsigned binary. Check before step 5.
- Emoticon sets ([plugin-ui-and-themes.md](plugin-ui-and-themes.md), section 14) are files
  without code, like themes, and fit the same mechanism: an `emoticons/<id>/` folder with
  `set.json`, the pictures and a hash per file. In the repository itself like themes (a set
  of 100 SVGs is about 1 MB, so many sets make Pages slow to clone), or as a download pinned
  by hash like plugins?
