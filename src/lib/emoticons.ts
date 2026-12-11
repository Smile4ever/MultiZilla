// emesene emoticons (Preferences › Appearance): emoji and text smileys such as :) and :D become
// the classic emesene pictures; emoji without one stay system emoji. Also: a message of
// only 1 to 3 emoji is shown large.

const FILES: Record<string, string> = {
  "face-smile": "😀😃😄😊🙂☺", "face-laugh": "😁😆😂🤣😅", "face-wink": "😉",
  "face-crying": "😢😭", "face-sad": "☹🙁😞😔", "face-angry": "😠😡🤬", "face-cool": "😎",
  "face-angel": "😇", "face-devilish": "😈👿", "face-embarrassed": "😳", "face-glasses": "🤓",
  "face-kiss": "😘😗😚😙💋", "face-plain": "😐😑", "face-raspberry": "😛😜😝🤪",
  "face-rolling": "🙄", "face-sarcastic": "😏", "face-sick": "🤢🤮🤒😷",
  "face-surprise": "😮😯😲😱", "face-teeth": "😬", "face-tired": "😴😪🥱",
  "face-uncertain": "😕", "face-worried": "😟😥😰", "face-zipped": "🤐", "face-party": "🥳🎉",
  good: "👍", bad: "👎", love: "❤♥💖💗💓❣", "love-over": "💔", hugleft: "🤗",
  hifive: "🙌", secret: "🤫", airplane: "✈🛫", beer: "🍺🍻", bomb: "💣",
  cake: "🎂🍰", camera: "📷📸", car: "🚗", cat: "🐱🐈", cigarette: "🚬",
  clock: "🕐⏰", clown: "🤡", coffee: "☕", coins: "💰🪙", computer: "💻",
  console: "🎮", cow: "🐮🐄", dog: "🐶🐕", drink: "🍸🍹", ghost: "👻", goat: "🐐",
  island: "🏝🌴", lamp: "💡", mail: "✉📧", mobile: "📱", moon: "🌙", music: "🎵🎶",
  phone: "☎📞", pizza: "🍕", plate: "🍽", present: "🎁", rain: "🌧", umbrella: "☂☔",
  rainbow: "🌈", rose: "🌹", "rose-dead": "🥀", sheep: "🐑", snail: "🐌",
  soccerball: "⚽", star: "⭐🌟", sun: "☀🌞", turtle: "🐢", tv: "📺", video: "🎥🎬",
  bunny: "🐰🐇", bat: "🦇", c10ud: "☁", bowl: "🍜🥣", boy: "👦♂", girl: "👧♀", can: "🥫",
};

const FOR: Map<string, string> = new Map();
for (const [file, chars] of Object.entries(FILES)) for (const c of chars) FOR.set(c, file);

const BASE = "/emoticons/emesene/";
let smileys: Map<string, string> | null = null; // ":)" (HTML-escaped) → file
let smileyRe: RegExp | null = null;

const escHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const escRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Text smileys from emesene's Emoticons.plist, loaded once. */
export async function loadSmileys(): Promise<void> {
  if (smileys) return;
  smileys = new Map();
  try {
    const xml = await (await fetch(`${BASE}Emoticons.plist`)).text();
    const doc = new DOMParser().parseFromString(xml, "application/xml");
    const top = doc.querySelector("plist > dict > dict");
    if (!top) return;
    const kids = Array.from(top.children);
    for (let i = 0; i + 1 < kids.length; i += 2) {
      const file = kids[i].textContent?.replace(/\.png$/, "") ?? "";
      for (const s of Array.from(kids[i + 1].querySelectorAll("array > string"))) {
        if (s.textContent) smileys.set(escHtml(s.textContent), file);
      }
    }
    const keys = [...smileys.keys()].sort((a, b) => b.length - a.length).map(escRe);
    // only as a separate word: not inside a link or text such as "a:b"
    if (keys.length) smileyRe = new RegExp(`(?<!\\S)(${keys.join("|")})(?!\\S)`, "g");
  } catch {
    /* no smileys: emoji still work */
  }
}

// one emoji "cluster": a pictograph with its modifiers and joined parts
const EMOJI = /\p{Extended_Pictographic}(?:️|\p{Emoji_Modifier})?(?:‍\p{Extended_Pictographic}(?:️|\p{Emoji_Modifier})?)*|[\u{1F1E6}-\u{1F1FF}]{2}/gu;

function img(file: string, alt: string): string {
  return `<img class="emo" src="${BASE}${file}.svg" alt="${alt}" draggable="false">`;
}

/** HTML of a message with emesene emoticons, outside tags and links. */
export function emesene(html: string): string {
  if (!html) return html;
  let inLink = false;
  return html
    .split(/(<[^>]+>)/)
    .map((part) => {
      if (part.startsWith("<")) {
        const low = part.slice(0, 3).toLowerCase();
        if (low.startsWith("<a ") || low === "<a>") inLink = true;
        else if (low.startsWith("</a")) inLink = false;
        return part;
      }
      let p = part.replace(EMOJI, (e) => {
        const base = e.replace(/[️\u{1F3FB}-\u{1F3FF}]/gu, "");
        const file = FOR.get(base);
        return file ? img(file, e) : e;
      });
      if (smileyRe && smileys && !inLink) p = p.replace(smileyRe, (s) => img(smileys!.get(s) ?? "", s));
      return p;
    })
    .join("");
}

/** A message of only 1 to 3 emoji (and spaces): shown large. */
export function onlyEmoji(text: string): boolean {
  const s = (text ?? "").trim();
  if (!s || s.length > 40) return false;
  const found = s.match(EMOJI) ?? [];
  return found.length > 0 && found.length <= 3 && s.replace(EMOJI, "").replace(/[\s️‍]/g, "") === "";
}

/** What you type: <3 becomes a red heart ❤️ and </3 a broken one 💔 (as a word of its own). */
export function textHearts(text: string): string {
  return text.replace(/(?<!\S)<\/3(?!\S)/g, "💔").replace(/(?<!\S)<3+(?!\S)/g, "❤️");
}
