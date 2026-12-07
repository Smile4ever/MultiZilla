// Arguments of /commands: times, durations, polls, coordinates, keywords — as in the
// Python version (cmdparse.py). Both English and Dutch words are accepted.
import { t } from "./i18n.svelte";

const UNITS: Record<string, number> = {
  m: 60, min: 60, mins: 60, minute: 60, minutes: 60, minuut: 60, minuten: 60,
  u: 3600, h: 3600, hour: 3600, hours: 3600, uur: 3600,
  d: 86400, day: 86400, days: 86400, dag: 86400, dagen: 86400,
  w: 604800, week: 604800, weeks: 604800, weken: 604800,
};
const unitAlt = Object.keys(UNITS).sort((a, b) => b.length - a.length).join("|");
const DUR = new RegExp(`^\\+?(\\d+)\\s*(${unitAlt})?$`, "i");
const TOMORROW: Record<string, number> = { morgen: 1, tomorrow: 1, overmorgen: 2 };

/** "30m", "+2h", "8u", "2d", "1w" → seconds; "forever" → null. A bare number is minutes. */
export function parseDuration(text: string): number | null {
  const s = (text ?? "").trim().toLowerCase();
  if (["altijd", "forever", "always", "voorgoed", "∞"].includes(s)) return null;
  const m = DUR.exec(s);
  if (!m) throw new Error(t("Unknown duration: {text}", { text }));
  return Number(m[1]) * UNITS[(m[2] ?? "m").toLowerCase()];
}

function hm(s: string): [number, number] | null {
  const m = /^(\d{1,2})[:.hu](\d{2})$/.exec(s) ?? /^(\d{1,2})(?:u|h)$/.exec(s);
  if (!m) return null;
  const h = Number(m[1]), mi = m[2] ? Number(m[2]) : 0;
  if (h > 23 || mi > 59) throw new Error(t("Invalid time: {text}", { text: s }));
  return [h, mi];
}

/** When a scheduled message goes out: "+30m", "18:30", "tomorrow 9:00", "24/12 18:00",
 *  "24/12/2027 18:00". Returns [date, rest of the text]. */
export function parseWhen(text: string, now = new Date()): [Date, string] {
  const words = (text ?? "").split(/\s+/).filter(Boolean);
  if (!words.length) throw new Error(t("Give a time, e.g. 18:30, +30m or 24/12 9:00."));
  const first = words[0].toLowerCase();
  if (first.startsWith("+")) {
    const secs = parseDuration(first) ?? 0;
    return [new Date(now.getTime() + secs * 1000), words.slice(1).join(" ")];
  }
  if (first in TOMORROW && words.length > 1 && hm(words[1].toLowerCase())) {
    const [h, mi] = hm(words[1].toLowerCase())!;
    const d = new Date(now);
    d.setDate(d.getDate() + TOMORROW[first]);
    d.setHours(h, mi, 0, 0);
    return [d, words.slice(2).join(" ")];
  }
  const time = hm(first);
  if (time) {
    const d = new Date(now);
    d.setHours(time[0], time[1], 0, 0);
    if (d <= now) d.setDate(d.getDate() + 1);
    return [d, words.slice(1).join(" ")];
  }
  const m = /^(\d{1,2})[/-](\d{1,2})(?:[/-](\d{2,4}))?$/.exec(first);
  if (m && words.length > 1 && hm(words[1].toLowerCase())) {
    let y = m[3] ? Number(m[3]) : now.getFullYear();
    if (y < 100) y += 2000;
    const [h, mi] = hm(words[1].toLowerCase())!;
    let d = new Date(y, Number(m[2]) - 1, Number(m[1]), h, mi);
    if (!m[3] && d <= now) d = new Date(y + 1, Number(m[2]) - 1, Number(m[1]), h, mi);
    return [d, words.slice(2).join(" ")];
  }
  throw new Error(t("Unknown time: {text}. E.g. 18:30, +30m, tomorrow 9:00 or 24/12 18:00.", { text: words[0] }));
}

export interface PollSpec { question: string; options: string[]; multiple: boolean; correct: number | null; anonymous: boolean }

/** "-m -o Question? | option 1 | *option 2": -m multiple answers, -o public, * = the right
 *  answer of a quiz. */
export function parsePoll(text: string): PollSpec {
  let s = (text ?? "").trim();
  let multiple = false, anonymous = true;
  for (;;) {
    const m = /^-(m|o)\s+/.exec(s);
    if (!m) break;
    if (m[1] === "m") multiple = true;
    else anonymous = false;
    s = s.slice(m[0].length);
  }
  const parts = s.split("|").map((p) => p.trim());
  if (parts.length < 3 || !parts[0]) throw new Error(t("Usage: /poll Question? | option 1 | option 2 [| …]"));
  const options = parts.slice(1).filter(Boolean);
  if (options.length < 2 || options.length > 12) throw new Error(t("A poll has 2 to 12 options."));
  let correct: number | null = null;
  options.forEach((o, i) => {
    if (o.startsWith("*")) {
      if (correct !== null) throw new Error(t("A quiz has one correct answer (one option with *)."));
      correct = i;
      options[i] = o.slice(1).trim();
    }
  });
  if (correct !== null && multiple) throw new Error(t("A quiz can't have multiple answers."));
  return { question: parts[0], options, multiple, correct, anonymous };
}

/** "51.05, 3.72" or "51.05 3.72" → [lat, lon], or null. */
export function parseCoords(text: string): [number, number] | null {
  const m = /^\s*(-?\d+(?:[.,]\d+)?)\s*[,; ]\s*(-?\d+(?:[.,]\d+)?)\s*$/.exec(text ?? "");
  if (!m) return null;
  const lat = Number(m[1].replace(",", ".")), lon = Number(m[2].replace(",", "."));
  if (!(lat >= -90 && lat <= 90 && lon >= -180 && lon <= 180)) return null;
  return [lat, lon];
}

const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Keywords as separate words, case-insensitive: "bike" finds "Bike!" but not "bikes". */
export function stalkRegex(words: string[]): RegExp | null {
  const list = [...new Set(words.map((w) => w.trim()).filter(Boolean))].sort((a, b) => b.length - a.length);
  if (!list.length) return null;
  const alt = list.map((w) => w.split(/\s+/).map(esc).join("\\s+")).join("|");
  return new RegExp(`(?<![\\p{L}\\p{N}_])(?:${alt})(?![\\p{L}\\p{N}_])`, "iu");
}
