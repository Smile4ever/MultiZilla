// Translations: the .po files in locale/ are read as they are (no build step).
// English is the source language; t("…") returns the translation or the English text.
import nlPo from "../../locale/nl.po?raw";

const catalogs: Record<string, string> = { nl: nlPo };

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

/** "auto" follows the system language; without a translation it stays English. */
export function setLanguage(code: string) {
  const sys = (navigator.language || "en").slice(0, 2).toLowerCase();
  const want = code === "auto" ? sys : code;
  current.language = catalogs[want] ? want : "en";
  current.table = current.language === "en" ? new Map() : parsePo(catalogs[current.language]);
  document.documentElement.lang = current.language;
}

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
  ["en", "English"],
  ["nl", "Nederlands"],
];
