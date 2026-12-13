#!/usr/bin/env node
// Screenshots for the README (docs/screenshots/*.png), in demo mode: made-up chats only.
// Runs the built interface (dist/, so `npm run build` first) in a headless Chromium through
// Playwright; the Rust side is replaced by a small stand-in (TAURI below), so no account,
// network or Tauri build is needed.
//
//   npm run build
//   npm i --no-save playwright && npx playwright install chromium     (once)
//   node tools/screenshots.mjs
//   node tools/screenshots.mjs --lang nl --only chat,dark      (Dutch, two of them)
//   OUT=somewhere node tools/screenshots.mjs --size 412x860 --only chat,private   (a phone)
//
// Set CHROME=/path/to/chrome to use an installed Chrome instead of Playwright's Chromium.
import { createServer } from "node:http";
import { readFile, mkdir } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { chromium } from "playwright";

const root = new URL("..", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1");
const dist = join(root, "dist");
const out = process.env.OUT ?? join(root, "docs", "screenshots");
const arg = (name, dflt) => { const i = process.argv.indexOf(name); return i > 0 ? process.argv[i + 1] : dflt; };
const lang = arg("--lang", "en");
const only = arg("--only", "")?.split(",").filter(Boolean) ?? [];
const { version } = JSON.parse(await readFile(join(root, "package.json"), "utf8"));

// --------------------------------------------------------------- the stand-in for Rust

// Runs in the page before MultiZilla starts: answers every command, so the interface comes
// up in demo mode. Window, tray and notification commands just do nothing.
function TAURI({ lang, version }) {
  const callbacks = {};
  let next = 1;
  const state = {
    config: { language: lang, scheme: "Standaard", font_size: 10, emoticons: "emesene", show_header: true, notify: true, show_members: false },
    is_new: false, networks: ["tg", "dc"], has_token: true, has_keys: true,
    identity: { tg: null, dc: null }, chats: [], settings_dir: "C:\\Users\\me\\AppData\\Roaming\\MultiZilla",
    demo: true, stream_port: null, language_arg: lang, version, build_time: "2026-12-07 12:00", engine: "WebView2",
    // the plugins MultiZilla finds next to itself (the wizard offers Matrix from this list)
    plugins: { folder: "C:\\Users\\me\\AppData\\Roaming\\MultiZilla\\plugins", problems: [], plugins: [{
      id: "matrix", name: "Matrix", version, builtin: false, origin: "installed", dir: "", account_of: null,
      description: "Matrix: Element, matrix.org and every other homeserver. Rooms without end-to-end encryption.",
      settings: [
        { key: "user", label: "Matrix ID", type: "text", default: "", help: "@name:matrix.org" },
        { key: "password", label: "Password (only to log in)", type: "password", default: "" },
        { key: "homeserver", label: "Homeserver (optional)", type: "text", default: "" },
        { key: "sso", label: "Log in via the browser (GitHub, Google, Apple, …)", type: "checkbox", default: false },
      ],
      values: {}, enabled: true, running: true, connected: true, text: "connected", decided: true, new: false,
    }] },
  };
  const answers = {
    get_state: () => state,
    set_config: ({ values }) => { Object.assign(state.config, values); return null; },
    store_get: () => null,
    identity: () => ({ name: "Me", username: "me", phone: "+32 470 00 00 00", email: null, id: "0" }),
    log_path: () => null,
    spell_languages: () => [],
    act: () => null,
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback(cb, once) {
      const id = next++;
      callbacks[id] = (x) => { if (once) delete callbacks[id]; return cb?.(x); };
      return id;
    },
    unregisterCallback(id) { delete callbacks[id]; },
    convertFileSrc: (p) => p,
    async invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") return next++;
      const f = answers[cmd];
      return f ? f(args) : null;
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
}

// --------------------------------------------------------------- the shots

// --size 412x860: a phone (the narrow layout below 700 pixels); the README's are 1100x720
const [W, H] = (arg("--size", "1100x720") ?? "1100x720").split("x").map(Number);

// Each shot starts from a fresh window; `go` brings it to the right place.
const click = (page, text) => page.getByText(text, { exact: true }).first().click();
const menu = async (page, top, item) => { await click(page, top); await click(page, item); };
// on a phone the list closes after choosing a chat: ☰ opens it again
const open = async (page, title) => {
  if (!(await page.locator(".sidebar").isVisible())) await page.locator("button.tolist").click();
  await page.locator(".sidebar button.row").filter({ hasText: title }).first().click();
};
const message = (page, text) => page.locator(".messages .row").filter({ hasText: text }).first();

const shots = {
  // a group chat: poll, mention, join marker (the README's first picture)
  chat: async (p) => { await open(p, "Anna Peeters"); await open(p, "Weekend in Ghent"); },
  // the same in the dark scheme
  dark: async (p) => {
    await p.evaluate(() => (document.documentElement.dataset.scheme = "dark"));
    await open(p, "Anna Peeters"); await open(p, "Weekend in Ghent");
  },
  // a private chat with a voice message, the pointer on a message: the hover bar
  private: async (p) => {
    await open(p, "Anna Peeters");
    await message(p, "Bring something to drink").hover();
  },
  // the photo viewer
  viewer: async (p) => { await open(p, "Céline"); await p.locator(".messages button.media").first().click(); },
  // the emoji, sticker and GIF picker
  picker: async (p) => { await open(p, "Anna Peeters"); await p.keyboard.press("Control+e"); },
  // Ctrl+J
  open: async (p) => { await p.keyboard.press("Control+j"); await p.getByPlaceholder("Name of a friend, group or channel").fill("an"); },
  // Preferences › Accounts
  prefs: async (p) => { await p.keyboard.press("Control+,"); },
  // a new group or channel, with the explanation of both
  newgroup: async (p) => { await menu(p, "Chat", "New group…"); },
  // the settings wizard
  wizard: async (p) => { await menu(p, "MultiZilla", "Settings wizard…"); },
};

// --------------------------------------------------------------- run

const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png", ".json": "application/json", ".plist": "application/xml" };
const server = createServer(async (req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^([/\\])+/, "") || "index.html";
  try {
    const body = await readFile(join(dist, path));
    res.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream" }).end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(0);
const url = `http://127.0.0.1:${server.address().port}/`;

await mkdir(out, { recursive: true });
const browser = await chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME } : {});
let failed = 0;
try {
  for (const [name, go] of Object.entries(shots)) {
    if (only.length && !only.includes(name)) continue;
    const page = await browser.newPage({ viewport: { width: W, height: H }, deviceScaleFactor: 1 });
    page.on("pageerror", (e) => console.warn(`  ${name}: ${e.message}`));
    await page.addInitScript(TAURI, { lang, version });
    await page.goto(url);
    await page.locator(".sidebar").waitFor();
    try {
      await go(page);
      await page.waitForTimeout(500);
      await page.screenshot({ path: join(out, `${name}.png`) });
      console.log(`${name}.png`);
    } catch (e) {
      failed++;
      console.error(`${name}: ${e.message.split("\n")[0]}`);
    }
    await page.close();
  }
} finally {
  await browser.close();
  server.close();
}
process.exit(failed ? 1 : 0);
