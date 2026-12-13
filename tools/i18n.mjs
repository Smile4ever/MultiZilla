#!/usr/bin/env node
// Collects every t("…") and label("…") text from src/, and tr!("…") from the Rust code
// (src-tauri/src/, crates/mz-core/src/, plugins/*/src/), and the description and setting
// labels in the plugin.json of MultiZilla's own plugins
// and brings locale/multizilla.pot and every locale/<lang>.po up to date.
// Existing translations stay; new texts get an empty msgstr; translations no longer used
// are kept as #~ entries. Usage: npm run i18n   (add --check to fail when a translation is missing)
import { readFileSync, writeFileSync, readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { ownPlugins } from "./own-plugins.mjs";

const root = new URL("..", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1");
const check = process.argv.includes("--check");

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, out);
    else if (/\.(svelte|ts|js|rs)$/.test(name) && !/\.test\.ts$/.test(name)) out.push(p);
  }
  return out;
}

// t("…"), label("…"), tr!("…") and /* i18n */ "…" (for texts kept in arrays)
const call = /(?:\b(?:t|label)\(|\btr!\(|\/\*\s*i18n\s*\*\/\s*)\s*(["'])((?:\\.|(?!\1).)*)\1/g;
const unq = (s) => s.replace(/\\(.)/g, (_m, c) => ({ n: "\n", t: "\t" })[c] ?? c);

const found = new Map(); // msgid -> Set of "file:line"
// every plugin folder of the repository (tools/own-plugins.mjs), not a list by name
const own = ownPlugins().map((p) => p.name);
for (const dir of ["src", "src-tauri/src", "crates/mz-core/src", ...own.map((p) => `plugins/${p}/src`)]) {
  for (const file of walk(join(root, dir))) {
    const text = readFileSync(file, "utf8");
    // Rust: only tr!("…") (its own t() builds HTML tags)
    const re = file.endsWith(".rs") ? /\btr!\(\s*(")((?:\\.|(?!\1).)*)\1/g : call;
    for (const m of text.matchAll(re)) {
      const id = unq(m[2]);
      if (!id) continue;
      const line = text.slice(0, m.index).split("\n").length;
      if (!found.has(id)) found.set(id, new Set());
      found.get(id).add(`${relative(root, file).replace(/\\/g, "/")}:${line}`);
    }
  }
}
// plugin.json: shown through t() in Preferences and the wizard
for (const p of own) {
  const file = join(root, "plugins", p, "plugin.json");
  const m = JSON.parse(readFileSync(file, "utf8"));
  // a help text without a space is an example ("@name:matrix.org"), not a sentence
  const sentence = (x) => (typeof x === "string" && x.includes(" ") ? x : undefined);
  const login = m.login ?? {};
  const texts = [
    m.description,
    ...(m.settings ?? []).flatMap((f) => [f.label, sentence(f.help), sentence(f.invalid)]),
    login.summary, login.intro, login.note,
    ...(login.ways ?? []).flatMap((w) => [w.label, w.help]),
    ...(m.rooms?.servers ?? []).map((x) => sentence(x.about)),
  ];
  for (const id of texts.filter(Boolean)) {
    if (!found.has(id)) found.set(id, new Set());
    found.get(id).add(`plugins/${p}/plugin.json`);
  }
}

const esc = (s) => s.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, "\\n").replace(/\t/g, "\\t");
function field(key, s) {
  if (s.length < 70 && !s.includes("\n")) return `${key} "${esc(s)}"\n`;
  const parts = s.split(/(?<=\n)|(?<= )(?=\S)/);
  const lines = [];
  let cur = "";
  for (const p of parts) {
    if (cur && (cur + p).length > 70) { lines.push(cur); cur = ""; }
    cur += p;
    if (p.endsWith("\n")) { lines.push(cur); cur = ""; }
  }
  if (cur) lines.push(cur);
  return `${key} ""\n` + lines.map((l) => `"${esc(l)}"\n`).join("");
}

function parse(text) {
  const out = new Map();
  const u = (s) => s.replace(/\\(n|t|"|\\)/g, (_m, c) => ({ n: "\n", t: "\t", '"': '"', "\\": "\\" })[c]);
  for (const block of text.replace(/\r\n/g, "\n").split(/\n\s*\n/)) {
    let id = null, str = "", cur = null;
    const fuzzy = /^#,.*\bfuzzy\b/m.test(block);
    for (let line of block.split("\n")) {
      line = line.replace(/^#~ /, "");
      let m;
      if ((m = line.match(/^msgid "(.*)"$/))) { cur = "id"; id = u(m[1]); }
      else if ((m = line.match(/^msgstr "(.*)"$/))) { cur = "str"; str = u(m[1]); }
      else if ((m = line.match(/^"(.*)"$/)) && cur) { if (cur === "id") id += u(m[1]); else str += u(m[1]); }
    }
    if (id) out.set(id, { str, fuzzy });
  }
  return out;
}

const ids = [...found.keys()].sort((a, b) => a.localeCompare(b));
const header = (lang) =>
  `# Translations of MultiZilla${lang ? ` into ${lang}` : ""}.\n` +
  "# This file is distributed under the same license as MultiZilla (GPL-3.0-or-later).\n" +
  'msgid ""\nmsgstr ""\n"Project-Id-Version: MultiZilla\\n"\n' +
  (lang ? `"Language: ${lang}\\n"\n` : "") +
  '"MIME-Version: 1.0\\n"\n"Content-Type: text/plain; charset=UTF-8\\n"\n"Content-Transfer-Encoding: 8bit\\n"\n';
const where = (id) => `#: ${[...found.get(id)].join(" ")}\n`;

let pot = header("");
for (const id of ids) pot += "\n" + where(id) + field("msgid", id) + 'msgstr ""\n';
writeFileSync(join(root, "locale/multizilla.pot"), pot);

let missing = 0;
for (const name of readdirSync(join(root, "locale"))) {
  if (!name.endsWith(".po")) continue;
  const lang = name.slice(0, -3);
  const path = join(root, "locale", name);
  const old = parse(readFileSync(path, "utf8"));
  let po = header(lang);
  const todo = [];
  for (const id of ids) {
    const prev = old.get(id);
    if (!prev?.str || prev.fuzzy) todo.push(id);
    po += "\n" + where(id) + (prev?.fuzzy ? "#, fuzzy\n" : "") + field("msgid", id) + field("msgstr", prev?.str ?? "");
  }
  // Texts no longer used keep their translation as #~ (they come back when the text does)
  const obsolete = [...old].filter(([id, v]) => v.str && !found.has(id)).sort(([a], [b]) => a.localeCompare(b));
  for (const [id, v] of obsolete) {
    po += "\n" + (field("msgid", id) + field("msgstr", v.str)).replace(/^/gm, "#~ ").replace(/#~ $/, "");
  }
  writeFileSync(path, po);
  missing += todo.length;
  console.log(`${name}: ${ids.length} texts, ${todo.length} without translation`);
  for (const id of todo) console.log(`  - ${JSON.stringify(id)}`);
}
console.log(`multizilla.pot: ${ids.length} texts`);
if (check && missing) process.exit(1);
