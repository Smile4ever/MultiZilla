// Google Contacts: importing an export (Google CSV or vCard), linking contacts to your
// Telegram friends (by phone number, otherwise by a name that occurs only once), and
// the addresses for the friends map. Kept in contacts.json / geocache.json.
import { t } from "./i18n.svelte";

export interface Contact {
  name: string;
  phones: string[];
  emails: string[];
  addresses: { label: string; text: string }[];
  birthday: string;
  org: string;
  note: string;
}

const blank = (): Contact => ({ name: "", phones: [], emails: [], addresses: [], birthday: "", org: "", note: "" });

export const fold = (s: string) => (s ?? "").normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().split(/\s+/).filter(Boolean).join(" ");
export const digits = (p: string | null | undefined) => (p ?? "").replace(/\D/g, "");

/** 19900412, 1990-04-12 → 12/04/1990; --0412 → 12/04. */
export function prettyBirthday(v: string): string {
  const s = (v ?? "").trim();
  let m = /^(\d{4})-?(\d{2})-?(\d{2})(?:T.*)?$/.exec(s);
  if (m) return `${m[3]}/${m[2]}/${m[1]}`;
  m = /^--(\d{2})-?(\d{2})$/.exec(s);
  if (m) return `${m[2]}/${m[1]}`;
  return s;
}

/** CSV with quotes, commas and line breaks inside fields. */
export function csvRows(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [], cell = "", quoted = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quoted) {
      if (ch === '"' && text[i + 1] === '"') { cell += '"'; i++; }
      else if (ch === '"') quoted = false;
      else cell += ch;
    } else if (ch === '"') quoted = true;
    else if (ch === ",") { row.push(cell); cell = ""; }
    else if (ch === "\n" || ch === "\r") {
      if (ch === "\r" && text[i + 1] === "\n") i++;
      row.push(cell); cell = "";
      if (row.some((x) => x !== "")) rows.push(row);
      row = [];
    } else cell += ch;
  }
  row.push(cell);
  if (row.some((x) => x !== "")) rows.push(row);
  return rows;
}

const multi = (v: string) => (v ?? "").split(":::").map((x) => x.trim()).filter(Boolean);

export function parseCsv(text: string): Contact[] {
  const [head, ...rows] = csvRows(text.replace(/^﻿/, ""));
  if (!head) return [];
  const out: Contact[] = [];
  for (const r of rows) {
    const row: Record<string, string> = {};
    head.forEach((h, i) => (row[h.trim()] = (r[i] ?? "").trim()));
    const c = blank();
    const first = row["First Name"] || row["Given Name"] || "";
    const middle = row["Middle Name"] || row["Additional Name"] || "";
    const last = row["Last Name"] || row["Family Name"] || "";
    c.name = row["Name"] || [first, middle, last].filter(Boolean).join(" ");
    c.org = row["Organization Name"] || row["Organization 1 - Name"] || row["Company"] || "";
    c.birthday = row["Birthday"] || "";
    c.note = row["Notes"] || "";
    const addr: Record<string, Record<string, string>> = {};
    for (const [k, v] of Object.entries(row)) {
      if (!v) continue;
      const m = /^(Phone|E-mail|Address) (\d+) - (.+)$/.exec(k);
      if (!m) continue;
      const [, kind, n, field] = m;
      if (kind === "Phone" && field === "Value") c.phones.push(...multi(v));
      else if (kind === "E-mail" && field === "Value") c.emails.push(...multi(v));
      else if (kind === "Address") (addr[n] ??= {})[field] = v;
    }
    for (const n of Object.keys(addr).sort((a, b) => Number(a) - Number(b))) {
      const a = addr[n];
      const text = a["Formatted"] || [a["Street"], a["Extended Address"], `${a["Postal Code"] ?? ""} ${a["City"] ?? ""}`.trim(), a["Region"], a["Country"]].filter(Boolean).join(", ");
      for (const one of multi(text)) c.addresses.push({ label: (a["Label"] ?? "").replace(/^\*\s*/, ""), text: one.replace(/\n/g, ", ") });
    }
    if (c.name || c.phones.length || c.emails.length) out.push(c);
  }
  return out;
}

const unescape = (v: string) => v.replace(/\\([\\,;nN])/g, (_m, c) => (c === "n" || c === "N" ? "\n" : c));
const splitUnescaped = (v: string, sep: string) => v.split(new RegExp(`(?<!\\\\)${sep}`)).map(unescape);

export function parseVcard(text: string): Contact[] {
  const out: Contact[] = [];
  let c: (Contact & { groups?: Record<string, string> }) | null = null;
  const pending: { group: string; idx: number }[] = [];
  for (const line of text.replace(/\r?\n[ \t]/g, "").split(/\r?\n/)) {
    const colon = line.indexOf(":");
    if (colon < 0) continue;
    const head = line.slice(0, colon), value = line.slice(colon + 1);
    const parts = head.split(";");
    let prop = parts[0], group = "";
    if (prop.includes(".")) [group, prop] = prop.split(".", 2) as [string, string];
    prop = prop.toUpperCase();
    const params: Record<string, string> = {};
    for (const p of parts.slice(1)) { const [k, v = ""] = p.split("="); params[k.toUpperCase()] = v; }
    if (prop === "BEGIN" && value.trim().toUpperCase() === "VCARD") { c = { ...blank(), groups: {} }; pending.length = 0; }
    else if (prop === "END" && c) {
      for (const p of pending) if (!c.addresses[p.idx].label && c.groups![p.group]) c.addresses[p.idx].label = c.groups![p.group];
      delete c.groups;
      if (c.name || c.phones.length || c.emails.length) out.push(c);
      c = null;
    } else if (!c) continue;
    else if (prop === "FN") c.name = unescape(value).trim();
    else if (prop === "N" && !c.name) {
      const n = [...splitUnescaped(value, ";"), "", "", "", "", ""];
      c.name = [n[3], n[1], n[2], n[0], n[4]].filter(Boolean).join(" ").trim();
    } else if (prop === "TEL") c.phones.push(value.trim());
    else if (prop === "EMAIL") c.emails.push(value.trim());
    else if (prop === "ADR") {
      const f = [...splitUnescaped(value, ";"), "", "", "", "", "", "", ""];
      const street = [f[2], f[1]].filter((x) => x.trim()).join(", ");
      const txt = [street, `${f[5]} ${f[3]}`.trim(), f[4], f[6]].map((x) => x.trim()).filter(Boolean).join(", ").replace(/\n/g, ", ");
      const type = (params["TYPE"] ?? "").split(",")[0].toLowerCase();
      c.addresses.push({ label: type === "home" ? t("Home") : type === "work" ? t("Work") : "", text: txt });
      if (group) pending.push({ group, idx: c.addresses.length - 1 });
    } else if (prop === "X-ABLABEL" && group) c.groups![group] = unescape(value).replace(/^[_$!<]+|[_$!>]+$/g, "");
    else if (prop === "BDAY") c.birthday = value.trim();
    else if (prop === "ORG") c.org = splitUnescaped(value, ";")[0].trim();
    else if (prop === "NOTE") c.note = unescape(value).trim();
  }
  return out;
}

export function parseContacts(text: string): Contact[] {
  return /BEGIN:VCARD/i.test(text) ? parseVcard(text) : parseCsv(text);
}

/** chat key → contact: by phone (last 9 digits, so +32 470… and 0470… match), otherwise by
 *  a name that occurs only once. `people`: private chats with their phone numbers. */
export function matchContacts(contacts: Contact[], people: { key: string; title: string; phone: string | null }[]): Record<string, Contact> {
  const byPhone = new Map<string, Contact>(), byName = new Map<string, Contact[]>();
  for (const c of contacts) {
    for (const p of c.phones) { const d = digits(p); if (d.length >= 8 && !byPhone.has(d.slice(-9))) byPhone.set(d.slice(-9), c); }
    if (c.name) { const k = fold(c.name); byName.set(k, [...(byName.get(k) ?? []), c]); }
  }
  const out: Record<string, Contact> = {};
  for (const p of people) {
    const d = digits(p.phone);
    let c = d.length >= 8 ? byPhone.get(d.slice(-9)) : undefined;
    if (!c) {
      const hits = byName.get(fold(p.title)) ?? [];
      if (hits.length === 1) c = hits[0];
    }
    if (c) out[p.key] = c;
  }
  return out;
}
