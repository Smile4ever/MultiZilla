// Translations: the .po files in locale/ are read as they are (no build step).
// English is the source language; t("…") returns the translation or the English text.
// Each language is a chunk of its own, loaded when it is chosen: not all of them (about
// 1 MB) at every start.
const files = import.meta.glob<string>("../../locale/*.po", { query: "?raw", import: "default" });
const catalogs: Record<string, () => Promise<string>> = Object.fromEntries(
  Object.entries(files).map(([path, load]) => [path.replace(/^.*\/(\w+)\.po$/, "$1"), load]),
);

/** Reads a .po file: msgid -> msgstr (empty and fuzzy translations are skipped). */
export function parsePo(text: string): Map<string, string> {
  const out = new Map<string, string>();
  const unq = (s: string) =>
    s.replace(/\\(n|t|"|\\)/g, (_m, c) => ({ n: "\n", t: "\t", '"': '"', "\\": "\\" })[c as "n"] ?? c);
  const blocks = text.replace(/\r\n/g, "\n").split(/\n\s*\n/);
  for (const block of blocks) {
    if (/^#,.*\bfuzzy\b/m.test(block)) continue;
    let id = "", str = "", cur: "id" | "str" | null = null;
    for (const line of block.split("\n")) {
      let m;
      if ((m = line.match(/^msgid "(.*)"$/))) { cur = "id"; id = unq(m[1]); }
      else if ((m = line.match(/^msgstr "(.*)"$/))) { cur = "str"; str = unq(m[1]); }
      else if ((m = line.match(/^"(.*)"$/)) && cur) {
        if (cur === "id") id += unq(m[1]); else str += unq(m[1]);
      }
    }
    if (id && str) out.set(id, str);
  }
  return out;
}

// $state: every text shown with t() changes along when you choose another language
const current = $state({ language: "en", table: new Map<string, string>() });

export function language(): string {
  return current.language;
}

/** "auto" follows the system language; without a translation it stays English. The texts
 * change once its file is loaded (a moment); store.init waits for that, so the window never
 * starts in English first. */
export async function setLanguage(code: string): Promise<void> {
  const turn = ++asked;
  const sys = (navigator.language || "en").slice(0, 2).toLowerCase();
  const want = code === "auto" ? sys : code;
  const lang = catalogs[want] ? want : "en";
  let table = new Map<string, string>();
  if (lang !== "en") {
    try {
      table = parsePo(await catalogs[lang]());
    } catch (e) {
      console.error(`locale/${lang}.po: ${e}`);
    }
  }
  // chosen twice quickly: the last choice wins, not the last file to arrive
  if (turn !== asked) return;
  current.language = lang;
  current.table = table;
  document.documentElement.lang = lang;
}

/** how often setLanguage was called: only the newest call takes effect */
let asked = 0;

/** The translation of an English text, with {name} placeholders filled in. */
export function t(text: string, vars?: Record<string, string | number>): string {
  let s = current.table.get(text) ?? text;
  if (vars) s = s.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? String(vars[k]) : m));
  return s;
}

/** Labels with & (mnemonics from the Python version): the & goes, the letter stays. */
export function label(text: string, vars?: Record<string, string | number>): string {
  return t(text, vars).replace(/&(?=\S)/g, "");
}

export const languages: [string, string][] = [
  ["auto", /* i18n */ "Automatic"],
  ["de", "Deutsch"],
  ["en", "English"],
  ["es", "Español"],
  ["fr", "Français"],
  ["it", "Italiano"],
  ["nl", "Nederlands"],
  ["pl", "Polski"],
  ["pt", "Português"],
  ["tr", "Türkçe"],
  ["ru", "Русский"],
  ["zh", "中文（简体）"],
];
