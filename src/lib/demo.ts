// Demo mode (multizilla --demo): made-up chats and messages, without an account or a
// connection. A good way to try MultiZilla out, and what the screenshots show.
//
// `backend` stands in for the Rust side: api.ts sends every command here instead of to
// Rust, and the answers and events have the same shape as the real ones, so the rest of the
// interface works as with a real account. Nothing is sent anywhere and nothing is kept.
import type { Chat, ChatInfo, Media, Member, Message, NetId } from "./api";
import { notInDemo } from "./actions";

const now = () => Math.floor(Date.now() / 1000);

function chat(key: string, title: string, kind: Chat["kind"], extra: Partial<Chat> = {}): Chat {
  const [net, id] = key.split(":");
  return {
    key, net: net as Chat["net"], id, title, kind, username: null, user_id: kind === "private" || kind === "bot" ? id : null, unread: 0, mentions: 0,
    muted: false, pinned: false, pin_order: 0, archived: false, rank: now(), sent: 0, last_text: "", photo: null, contact: true,
    friend: kind === "private", online: false, server: null, folders: [], can_send: true, draft: "", forum: false, stories: false,
    guild: null, ...extra,
  };
}

const escape = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** Plain text to HTML as the networks deliver it: links, and the formatting you can type. */
function html(text: string): string {
  return escape(text)
    .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2">$1</a>')
    .replace(/(^|[\s(])(https?:\/\/[^\s<]+)/g, '$1<a href="$2">$2</a>')
    .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
    .replace(/__(.+?)__/g, "<i>$1</i>")
    .replace(/~~(.+?)~~/g, "<s>$1</s>")
    .replace(/\|\|(.+?)\|\|/g, '<span class="spoiler">$1</span>')
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\n/g, "<br>");
}

let seq = 1000;
export function msg(chatKey: string, sender: string, text: string, ago: number, extra: Partial<Message> = {}): Message {
  return {
    chat: chatKey, id: String(seq++), date: now() - ago, sender_id: sender === "Me" ? "0" : sender, sender, out: sender === "Me", kind: "msg",
    html: html(text), text, media: [], reply: null,
    reactions: [], edited: false, pinned: false, mentioned: false, forwarded: null, read: true, album: null, poll: null,
    buttons: [], comments: null, scheduled: null, thread: null, ...extra,
  };
}

const svg = (body: string, w = 640, h = 420) => "data:image/svg+xml;base64," + btoa(unescape(encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}">${body}</svg>`)));

const voice: Media = { kind: "voice", name: "", size: 21000, width: 0, height: 0, duration: 7, preview: null, path: null, file: null, mime: "audio/ogg",
  waveform: [2, 5, 9, 14, 20, 26, 22, 17, 12, 18, 25, 30, 24, 16, 10, 6, 12, 19, 27, 21, 13, 8, 4, 2] };

// made-up photos: a sunset over the Leie, and the belfry
const sunset = svg(`<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ff9a5a"/><stop offset="1" stop-color="#6a4c93"/></linearGradient></defs><rect width="640" height="420" fill="url(#s)"/><circle cx="320" cy="250" r="70" fill="#ffd27a"/><rect y="270" width="640" height="150" fill="#2b3a67"/><path d="M0 270 L120 200 L210 260 L330 180 L460 255 L560 210 L640 250 L640 270 Z" fill="#3c2f5c"/>`);
const belfry = svg(`<rect width="420" height="560" fill="#9cc9ea"/><rect x="150" y="160" width="120" height="400" fill="#8a7f72"/><polygon points="150,160 210,40 270,160" fill="#4d6b5c"/><rect x="190" y="220" width="40" height="60" fill="#3b342d"/><rect x="0" y="470" width="420" height="90" fill="#6f655a"/>`, 420, 560);
const photo = (path: string, w: number, h: number): Media => ({ kind: "photo", name: "", size: 182000, width: w, height: h, duration: 0, preview: path, path, file: null, mime: "image/jpeg", waveform: null });

// stickers and GIFs: big emoji and a little animation, drawn here
const stickerOf = (e: string) => svg(`<text x="50%" y="56%" font-size="150" text-anchor="middle" dominant-baseline="middle">${e}</text>`, 200, 200);
const STICKERS = ["😺", "🐸", "🦊", "🐼", "🐙", "🦄", "🐢", "🐝"].map((emoji, i) => ({ file: 9000 + i, emoji, width: 200, height: 200, path: stickerOf(emoji) }));
const gifOf = (color: string) => svg(`<rect width="320" height="200" fill="${color}"/><circle cx="60" cy="100" r="30" fill="#fff"><animate attributeName="cx" values="60;260;60" dur="2s" repeatCount="indefinite"/></circle>`, 320, 200);
const GIFS = ["#e76f51", "#2a9d8f", "#264653", "#e9c46a", "#8338ec", "#3a86ff"].map((c, i) => ({ file: 9100 + i, width: 320, height: 200, duration: 2, thumb: gifOf(c), preview: gifOf(c) }));

export const CHATS: Chat[] = [
  chat("tg:1", "Anna Peeters", "private", { online: true, unread: 2, rank: now() - 60, username: "annap" }),
  chat("tg:2", "Bert", "private", { rank: now() - 3600, pinned: true }),
  chat("tg:3", "Céline", "private", { rank: now() - 86400 * 3, stories: true }),
  chat("tg:4", "Weekend in Ghent", "group", { rank: now() - 600, unread: 5, mentions: 1 }),
  chat("tg:5", "Cycling club", "group", { rank: now() - 7200, muted: true, unread: 12 }),
  chat("tg:6", "Tech news", "channel", { rank: now() - 1800, can_send: false, stories: true, username: "technews" }),
  chat("tg:7", "Old classmates", "group", { rank: now() - 86400 * 40, archived: true }),
  chat("tg:8", "Book club", "group", { rank: now() - 86400, forum: true }),
  chat("tg:9", "WeatherBot", "bot", { rank: now() - 86400 * 2, friend: false, username: "weatherbot" }),
  chat("dc:11", "Dries", "private", { friend: true, rank: now() - 900, online: true }),
  chat("dc:12", "Gaming › #general", "group", { server: "Gaming", guild: "g1", rank: now() - 300, unread: 3 }),
  chat("dc:13", "Gaming › #screenshots", "group", { server: "Gaming", guild: "g1", rank: now() - 5000 }),
  // IRC: chats are "irc:<server>/<channel or nick>", as the IRC plugin makes them
  chat("irc:libera/#multizilla", "#multizilla", "group", { server: "Libera.Chat", rank: now() - 240, unread: 4, mentions: 1 }),
  chat("irc:libera/#rust", "#rust", "group", { server: "Libera.Chat", rank: now() - 3000, unread: 21, muted: true }),
  chat("irc:libera/bram", "bram", "private", { server: "Libera.Chat", username: "bram", rank: now() - 1500, friend: false }),
  chat("irc:oftc/#debian-nl", "#debian-nl", "group", { server: "OFTC", rank: now() - 86400 }),
  // Matrix: rooms are "matrix:<room id>"; a direct chat is a private chat
  chat("matrix:!svelte:matrix.org", "Svelte Society", "group", { username: "#svelte:matrix.org", rank: now() - 2400, unread: 2 }),
  chat("matrix:!dm-hanne:matrix.org", "Hanne", "private", { username: "@hanne:matrix.org", rank: now() - 5400, online: true }),
];

const TOPIC = "ChanServ set the topic: MultiZilla — Telegram, Discord, IRC and Matrix in one window";

export function messages(key: string): Message[] {
  switch (key) {
    case "tg:1":
      return [
        msg(key, "Anna Peeters", "Hi! Are you coming on Saturday? 🎉", 7200),
        msg(key, "Me", "Sure, what time?", 7000),
        msg(key, "Anna Peeters", "Around 8. Bring something to drink :)", 6900, { reactions: [{ emoji: "👍", count: 1, mine: true }] }),
        msg(key, "Anna Peeters", "The address is on the map: https://www.openstreetmap.org/#map=17/51.0543/3.7174", 6800),
        msg(key, "Anna Peeters", "", 120, { media: [voice] }),
        msg(key, "Anna Peeters", "And don't forget the cake 😄", 60),
      ];
    case "tg:4": {
      const p = msg(key, "Bert", "📊 Where do we eat?", 4000, {
        poll: { question: "Where do we eat?", total: 7, multiple: false, anonymous: true, quiz: false, closed: false,
          options: [{ id: "0", text: "Pizza", votes: 4, percent: 57, chosen: true, correct: false }, { id: "1", text: "Sushi", votes: 2, percent: 29, chosen: false, correct: false }, { id: "2", text: "Fries", votes: 1, percent: 14, chosen: false, correct: false }] },
      });
      return [
        msg(key, "Bert", "", 9000, { kind: "join", text: "Céline" }),
        msg(key, "Céline", "Train arrives at 10:12 in Gent-Sint-Pieters", 8000, { pinned: true }),
        msg(key, "Dries", "I'll be there by bike", 7900),
        p,
        msg(key, "Céline", "@Me can you book the table?", 600, { mentioned: true }),
      ];
    }
    case "tg:6":
      return [
        msg(key, "Tech news", "A new version of your favourite chat client is out: tabs, a sidebar and ChatZilla columns.", 3600, { comments: 2, reactions: [{ emoji: "🔥", count: 48, mine: false }] }),
        msg(key, "Tech news", "Rust 1.100 released with faster builds.", 1800, { comments: 0 }),
      ];
    case "tg:9":
      return [
        msg(key, "Me", "/weather Ghent", 86400 * 2 + 60),
        msg(key, "WeatherBot", "Ghent: 7 °C, light rain 🌧️\nTomorrow: 9 °C, cloudy", 86400 * 2, {
          buttons: [[{ text: "🔄 Refresh", kind: "callback", data: "refresh" }, { text: "📅 5 days", kind: "callback", data: "week" }], [{ text: "Open the forecast", kind: "url", data: "https://www.meteo.be" }]],
        }),
      ];
    case "dc:12":
      return [
        msg(key, "Dries", "anyone up for a game tonight?", 1200),
        msg(key, "Lotte", "yes! after 9", 1100, { reactions: [{ emoji: "😂", count: 2, mine: false }] }),
        msg(key, "Me", "count me in", 300),
      ];
    case "dc:13":
      return [msg(key, "Lotte", "new high score 🏆", 5000, { media: [photo(sunset, 640, 420)] })];
    // IRC: joins, parts, the topic and /me actions ("* nick …", as the IRC plugin shows them)
    case "irc:libera/#multizilla":
      return [
        msg(key, "ChanServ", "", 7300, { kind: "service", text: TOPIC, html: TOPIC }),
        msg(key, "Me", "", 7200, { kind: "join", text: "Me" }),
        msg(key, "wouter", "morning all", 7000),
        msg(key, "kaat", "o/", 6900),
        msg(key, "wouter", "* wouter is trying the new tab bar", 6000),
        msg(key, "kaat", "does the members list show ops with an @ now?", 3000),
        msg(key, "wouter", "yes, look on the right", 2950),
        msg(key, "tim", "", 2000, { kind: "join", text: "tim" }),
        msg(key, "tim", "hi! is this the place to ask about the Windows build?", 1900),
        msg(key, "kaat", "Me: you did the build script, right?", 240, { mentioned: true }),
        msg(key, "lurker42", "", 200, { kind: "part", text: "lurker42" }),
      ];
    case "irc:libera/#rust":
      return [
        msg(key, "ferris", "anyone know why my borrow checker hates me today", 4000),
        msg(key, "crab_fan", "show us the code, use a paste site", 3900),
        msg(key, "ferris", "* ferris adds a .clone() and moves on", 3000),
      ];
    case "irc:libera/bram":
      return [
        msg(key, "bram", "hey, saw your question in #multizilla", 1600),
        msg(key, "bram", "TLS on port 6697 works fine for me with Libera", 1550),
        msg(key, "Me", "thanks, I'll try that", 1500),
      ];
    case "irc:oftc/#debian-nl":
      return [
        msg(key, "joost", "", 90000, { kind: "join", text: "joost" }),
        msg(key, "joost", "upgraded to trixie yesterday, no problems so far", 89000),
        msg(key, "els", "nice! anything odd with the new kernel?", 86400),
      ];
    // Matrix
    case "matrix:!svelte:matrix.org":
      return [
        msg(key, "Pieter", "Runes make the stores so much simpler", 9000),
        msg(key, "Ines", "$state in a class is my favourite part", 8800, { reactions: [{ emoji: "💯", count: 3, mine: false }] }),
        msg(key, "Pieter", "* Pieter rewrites everything again", 2600),
        msg(key, "Ines", "Check the docs: https://svelte.dev/docs", 2400),
      ];
    case "matrix:!dm-hanne:matrix.org":
      return [
        msg(key, "Hanne", "Found you on Matrix too 😄", 6000),
        msg(key, "Me", "Yes, all in the same window now", 5500),
        msg(key, "Hanne", "Handy! See you at the book club", 5400),
      ];
    case "tg:3":
      return [
        msg(key, "Céline", "Look at this, from the bridge in Ghent 😍", 90000, { media: [photo(sunset, 640, 420)] }),
        msg(key, "Céline", "And the belfry", 89900, { media: [photo(belfry, 420, 560)] }),
        msg(key, "Me", "Wow, beautiful!", 89000),
      ];
    default: {
      const [base, thread] = key.split("~");
      if (thread?.startsWith("f")) return [msg(key, "Hanne", TOPICS.find((x) => x.key === key)?.last ?? "Hello! 👋", 7000), msg(key, "Me", "I'm on page 120", 6000)];
      if (thread?.startsWith("t")) return [msg(key, "Jonas", "Finally! I've been waiting for this.", 3000), msg(key, "Lotte", "Does it run on Linux too?", 2000)];
      return [msg(key, CHATS.find((c) => c.key === base)?.title ?? "?", "Hello! 👋", 5000), msg(key, "Me", "Hi there", 4800)];
    }
  }
}

const TOPICS = [
  { key: "tg:8~f1", name: "General", unread: 0, closed: false, pinned: true, last: "Next meeting: Thursday at 8" },
  { key: "tg:8~f2", name: "The Name of the Rose", unread: 3, closed: false, pinned: false, last: "Who is the murderer, do you think?" },
  { key: "tg:8~f3", name: "Suggestions", unread: 0, closed: true, pinned: false, last: "Something by Hella Haasse?" },
];

const replies = ["😄", "Sounds good!", "Haha, sure", "Let me check and get back to you.", "👍", "Nice!"];
const pick = <T>(l: T[]) => l[Math.floor(Math.random() * l.length)];

// --------------------------------------------------------------- the stand-in backend

type Emit = (event: string, payload: unknown) => void;
type Args = Record<string, any>;


const PEOPLE: Record<string, { name: string; username?: string; phone?: string; bio?: string; online?: boolean }> = {
  "1": { name: "Anna Peeters", username: "annap", phone: "+32 470 12 34 56", bio: "Cake first, questions later 🍰", online: true },
  "2": { name: "Bert", phone: "+32 476 98 76 54", bio: "Organiser of things" },
  "3": { name: "Céline", username: "celine_g", bio: "Photos of Ghent 📷" },
  "9": { name: "WeatherBot", username: "weatherbot", bio: "Weather for any town: /weather <town>" },
  "11": { name: "Dries", username: "dries", online: true },
  "20": { name: "Lotte", username: "lotte", online: true },
  "21": { name: "Jonas", username: "jonas" },
  "22": { name: "Hanne", username: "hanne" },
  // IRC (a nick is its own id) and Matrix (the Matrix ID)
  bram: { name: "bram", username: "bram", bio: "bram@192.0.2.33 · Libera.Chat", online: true },
  wouter: { name: "wouter", username: "wouter", bio: "wouter@203.0.113.8 · Libera.Chat", online: true },
  kaat: { name: "kaat", username: "kaat", online: true },
  "@pieter:matrix.org": { name: "Pieter", username: "@pieter:matrix.org", online: true },
  "@ines:matrix.org": { name: "Ines", username: "@ines:matrix.org" },
  "!dm-hanne:matrix.org": { name: "Hanne", username: "@hanne:matrix.org", bio: "Book club 📚", online: true },
};

/** IRC members: "nick:role" (role member when left out); a nick is its own user id. */
const nicks = (list: string): Member[] => list.split(" ").map((x) => {
  const [n, role = "member"] = x.split(":");
  return { user: n === "Me" ? "0" : n, name: n, role, online: true, username: n };
});

export function backend(emit: Emit) {
  const chats: Record<string, Chat> = Object.fromEntries(CHATS.map((c) => [c.key, { ...c }]));
  const msgs: Record<string, Message[]> = {};
  const scheduled: Record<string, Message[]> = {};
  const store: Record<string, unknown> = {};
  const descriptions: Record<string, string> = {
    "tg:4": "Planning the weekend in Ghent: trains, food and where to sleep.",
    "tg:5": "Sunday rides, 60–90 km. Helmets on!",
    "tg:6": "Short news about software and the web.",
    "tg:8": "One book a month. Spoilers only in the book's own topic.",
    "irc:libera/#multizilla": "MultiZilla — Telegram, Discord, IRC and Matrix in one window",
    "irc:libera/#rust": "Rust programming language | be nice | use a paste site for code",
    "irc:oftc/#debian-nl": "Debian for Dutch speakers",
    "matrix:!svelte:matrix.org": "Talk about Svelte and SvelteKit",
  };
  const members: Record<string, Member[]> = {
    "tg:4": [
      { user: "0", name: "Me", role: "owner", online: true }, { user: "2", name: "Bert", role: "admin", online: false },
      { user: "3", name: "Céline", role: "member", online: false }, { user: "11", name: "Dries", role: "member", online: true },
      { user: "1", name: "Anna Peeters", role: "member", online: true, username: "annap" },
    ],
    "tg:5": [{ user: "2", name: "Bert", role: "owner", online: false }, { user: "0", name: "Me", role: "member", online: true }, { user: "21", name: "Jonas", role: "member", online: false }],
    "tg:8": [{ user: "22", name: "Hanne", role: "owner", online: false }, { user: "0", name: "Me", role: "admin", online: true }, { user: "20", name: "Lotte", role: "member", online: true }],
    "dc:12": [{ user: "11", name: "Dries", role: "owner", online: true }, { user: "20", name: "Lotte", role: "member", online: true }, { user: "0", name: "Me", role: "member", online: true }],
    // IRC: ops (@) are admins; a nick is its own user id
    "irc:libera/#multizilla": nicks("ChanServ:owner wouter:admin kaat tim bram Me"),
    "irc:libera/#rust": nicks("ferris:admin crab_fan Me"),
    "irc:oftc/#debian-nl": nicks("joost:admin els Me"),
    "matrix:!svelte:matrix.org": [
      { user: "@pieter:matrix.org", name: "Pieter", role: "owner", online: true, username: "@pieter:matrix.org" },
      { user: "@ines:matrix.org", name: "Ines", role: "admin", online: false, username: "@ines:matrix.org" },
      { user: "0", name: "Me", role: "member", online: true },
    ],
  };
  const me = {
    tg: { first: "Me", last: "", username: "me", bio: "Trying out MultiZilla", photo: null as string | null, phone: "+32 470 00 00 00" },
    dc: { name: "Me", username: "me", bio: "Trying out MultiZilla", photo: null as string | null, email: "me@example.org" },
  };
  const privacy: Record<string, { level: string; exceptions: number }> = {
    status: { level: "contacts", exceptions: 0 }, photo: { level: "everybody", exceptions: 0 }, phone: { level: "nobody", exceptions: 1 },
    forwards: { level: "everybody", exceptions: 0 }, bio: { level: "everybody", exceptions: 0 }, birthdate: { level: "contacts", exceptions: 0 },
    invites: { level: "contacts", exceptions: 0 }, calls: { level: "contacts", exceptions: 0 }, voice: { level: "everybody", exceptions: 0 },
    find_by_phone: { level: "contacts", exceptions: 0 },
  };
  let sessions = [
    { id: "1", current: true, app: "MultiZilla 0.5.0", device: "Desktop", location: "Ghent, Belgium", ip: "192.0.2.10", active: now() },
    { id: "2", current: false, app: "Telegram Android 11.5", device: "Pixel 8", location: "Ghent, Belgium", ip: "192.0.2.24", active: now() - 3600 * 5 },
    { id: "3", current: false, app: "Telegram Web K", device: "Firefox", location: "Brussels, Belgium", ip: "198.51.100.7", active: now() - 86400 * 9 },
  ];
  let blocked: Record<NetId, { user: string; name: string }[]> = { tg: [{ user: "30", name: "Spam Sam" }], dc: [], irc: [], matrix: [] };
  let nextChat = 100;

  const clone = <T>(x: T): T => structuredClone(x);
  const list = (key: string) => (msgs[key] ??= messages(key));
  const find = (key: string, id: string) => list(key).find((m) => m.id === id);
  const update = (...cs: Chat[]) => emit("chats", { net: cs[0].net, chats: cs.map(clone) });
  const fail = (text: string): never => { throw new Error(text); };
  const need = (key: string | null) => (key && chats[key.split("~")[0]] ? key : fail(/* i18n */ "Open a chat first: this only works in a chat."));
  const keyOfUser = (user: string, net: NetId = "tg") => {
    const k = `${net}:${user}`;
    if (!chats[k]) {
      const p = PEOPLE[user] ?? { name: `User ${user}` };
      chats[k] = chat(k, p.name, "private", { username: p.username ?? null, online: !!p.online, rank: now() });
      update(chats[k]);
    }
    return k;
  };
  const findChat = (q: string): string => {
    const s = q.replace(/^@/, "").toLowerCase();
    const c = Object.values(chats).find((x) => x.title.toLowerCase() === s || x.username === s)
      ?? Object.values(chats).find((x) => x.title.toLowerCase().includes(s));
    if (c) return c.key;
    const p = Object.entries(PEOPLE).find(([, x]) => x.name.toLowerCase().includes(s) || x.username === s);
    return p ? keyOfUser(p[0]) : fail(`Nobody found for ${q}.`);
  };
  const whois = (user: string) => {
    const p = PEOPLE[user] ?? { name: user === "0" ? "Me" : `User ${user}` };
    return { user, name: p.name, username: p.username ?? null, phone: p.phone ?? null, bio: p.bio ?? null, online: !!p.online,
      seen: p.online ? "" : "last seen recently", photo: null, birthdate: user === "1" ? "14/03" : null, common: 2, bot: user === "9",
      contact: ["1", "2", "3"].includes(user), blocked: false };
  };

  /** A message of yours: added, returned, and answered a little later in private chats and groups. */
  function post(key: string, m: Message, answer = true): Message {
    list(key).push(m);
    const base = key.split("~")[0];
    const c = chats[base];
    if (c) { c.rank = m.date; c.last_text = m.text || m.media[0]?.kind || ""; update(c); }
    if (answer && c && c.kind !== "channel" && m.out) {
      const who = c.kind === "private" || c.kind === "bot" ? c.title : pick(["Bert", "Céline", "Lotte", "Dries"]);
      if (c.kind === "private") setTimeout(() => emit("read-out", { chat: key, upto: m.id }), 900);
      setTimeout(() => emit("typing", { chat: key, name: who, typing: true }), 1000);
      setTimeout(() => {
        const r = msg(key, who, c.kind === "bot" ? "Try /weather <town>, or the buttons above." : pick(replies), 0, { reply: c.kind === "private" ? null : { id: m.id, sender: "Me", snippet: m.text.slice(0, 60) } });
        list(key).push(r);
        emit("message", { msg: clone(r) });
      }, 2500 + Math.random() * 1500);
    }
    return clone(m);
  }
  const mine = (key: string, text: string, extra: Partial<Message> = {}) => msg(key, "Me", text, 0, { read: false, ...extra });
  const replyOf = (key: string, id: unknown) => {
    const r = typeof id === "string" ? find(key, id) : null;
    return r ? { id: r.id, sender: r.sender, snippet: (r.text || r.media[0]?.kind || "").slice(0, 60) } : null;
  };
  const found = (ms: Message[]) => ({ messages: clone(ms), next: null, total: ms.length });
  const allMessages = (net: NetId | null) => {
    for (const k of Object.keys(chats)) list(k);
    return Object.entries(msgs).filter(([k]) => !net || k.startsWith(net + ":")).flatMap(([, l]) => l);
  };

  function info(key: string): ChatInfo {
    const base = key.split("~")[0];
    const c = chats[base];
    const pinned = clone([...list(key)].reverse().find((m) => m.pinned) ?? null);
    if (!c) return {};
    if (c.kind === "private" || c.kind === "bot") {
      // the header shows "online" from the chat list; here, like Rust, the rest of /whois
      const { online: _online, ...w } = whois(c.net === "irc" ? c.id.split("/")[1] : c.id);
      return { ...w, pinned };
    }
    const ms = members[base] ?? [];
    return {
      members: c.kind === "channel" ? 1284 : ms.length || 23, online: ms.filter((m) => m.online).length || undefined,
      admins: ms.filter((m) => m.role === "owner" || m.role === "admin").length || undefined, description: descriptions[base] ?? null,
      link: c.net === "tg" ? `https://t.me/${c.username ?? "+demo" + c.id}` : c.net === "matrix" && c.username ? `https://matrix.to/#/${c.username}` : null, role: ms.find((m) => m.user === "0")?.role ?? "member",
      can_members: c.kind !== "channel", pinned,
    };
  }

  // ------------------------------------------------ the actions (act)

  const acts: Record<string, (chat: string | null, a: Args, net: NetId) => unknown> = {
    draft: (k, a) => { if (k && chats[k]) chats[k].draft = String(a.text ?? ""); return null; },
    info: (k) => info(need(k)),
    members: (k, a) => {
      const q = String(a.query ?? "").toLowerCase();
      return clone((members[need(k).split("~")[0]] ?? []).filter((m) => !q || m.name.toLowerCase().includes(q)));
    },
    files: (k, a) => (a.paths as string[]).map((p, i) => {
      const name = p.split(/[\\/]/).pop() ?? p;
      const image = /\.(png|jpe?g|gif|webp|bmp)$/i.test(name) && !a.as_file;
      const md: Media = { kind: image ? "photo" : "file", name, size: 0, width: image ? 640 : 0, height: image ? 420 : 0, duration: 0, preview: null, path: p, file: null, mime: null, waveform: null };
      return post(need(k), mine(k!, i === 0 ? String(a.caption ?? "") : "", { media: [md], reply: replyOf(k!, a.reply) }), i === 0);
    }),
    voice: (k, a) => post(need(k), mine(k!, "", { media: [{ ...voice, path: a.path, duration: a.duration, waveform: a.waveform }], reply: replyOf(k!, a.reply) })),
    sticker: (k, a) => {
      const s = STICKERS.find((x) => x.file === a.file) ?? STICKERS[0];
      return post(need(k), mine(k!, "", { media: [{ kind: "sticker", name: s.emoji, size: 0, width: 200, height: 200, duration: 0, preview: s.path, path: s.path, file: null, mime: "image/svg+xml", waveform: null }] }));
    },
    gif: (k, a) => {
      const g = GIFS.find((x) => x.file === a.file) ?? GIFS[0];
      return post(need(k), mine(k!, "", { media: [{ kind: "gif", name: "", size: 0, width: g.width, height: g.height, duration: 2, preview: g.preview, path: g.preview, file: null, mime: "image/svg+xml", waveform: null }] }));
    },
    location: (k, a) => {
      const text = `${Number(a.lat).toFixed(5)}, ${Number(a.lon).toFixed(5)}`;
      const url = `https://www.openstreetmap.org/?mlat=${a.lat}&mlon=${a.lon}#map=16/${a.lat}/${a.lon}`;
      return post(need(k), mine(k!, text, { html: `📍 <a href="${url}">${text}</a>`, media: [{ kind: "location", name: "", size: 0, width: 0, height: 0, duration: 0, preview: null, path: null, file: null, mime: null, waveform: null }] }));
    },
    contact: (k, a) => {
      const text = `${a.first ?? ""} ${a.last ?? ""} ${a.phone ?? ""}`.replace(/\s+/g, " ").trim();
      return post(need(k), mine(k!, text, { html: `👤 ${escape(text)}` }));
    },
    poll: (k, a) => {
      const options = (a.options as string[]).map((text, i) => ({ id: String(i), text, votes: 0, percent: 0, chosen: false, correct: a.correct === i }));
      return post(need(k), mine(k!, `📊 ${a.question}`, { poll: { question: a.question, options, total: 0, multiple: !!a.multiple, anonymous: a.anonymous !== false, quiz: a.correct != null, closed: false } }), false);
    },
    vote: (k, a) => {
      const m = find(need(k), String(a.id));
      const p = m?.poll ?? fail(/* i18n */ "That message has no poll.");
      const chosen = (a.options as (string | number)[]).map(String);
      for (const o of p.options) {
        if (o.chosen && !chosen.includes(o.id)) { o.votes--; p.total--; }
        if (!o.chosen && chosen.includes(o.id)) { o.votes++; p.total++; }
        o.chosen = chosen.includes(o.id);
      }
      for (const o of p.options) o.percent = p.total ? Math.round((o.votes / p.total) * 100) : 0;
      emit("message-edit", { msg: clone(m!) });
      return null;
    },
    stop_poll: (k, a) => {
      const m = find(need(k), String(a.id));
      if (m?.poll) { m.poll.closed = true; emit("message-edit", { msg: clone(m) }); }
      return null;
    },
    button: (k, a) => {
      if (a.data === "refresh") return { text: "Ghent: 7 °C, still raining 🌧️", alert: false, url: "" };
      if (a.data === "week") return { text: "Mon 9° · Tue 11° · Wed 8° · Thu 6° · Fri 10°", alert: true, url: "" };
      return { text: "", alert: false, url: "" };
    },
    forward: (k, a) => {
      const to = String(a.to).includes(":") ? String(a.to) : `${need(k).slice(0, 2)}:${a.to}`;
      for (const id of a.ids as string[]) {
        const m = find(k!, id);
        if (!m || !chats[to]) continue;
        const f = msg(to, "Me", m.text, 0, { html: m.html, media: clone(m.media), forwarded: m.sender });
        list(to).push(f);
        emit("message", { msg: clone(f) });
      }
      return null;
    },
    link: (k, a) => `https://t.me/${chats[need(k).split("~")[0]]?.username ?? "c/" + k!.split(":")[1]}/${a.id}`,
    schedule: (k, a) => {
      (scheduled[need(k)] ??= []).push(msg(k!, "Me", String(a.text), 0, { date: Number(a.date), scheduled: Number(a.date) }));
      return true;
    },
    scheduled: (k) => clone(scheduled[need(k)] ?? []),
    send_now: (k, a) => {
      const l = scheduled[need(k)] ?? [];
      const i = l.findIndex((m) => m.id === a.id);
      if (i < 0) fail(/* i18n */ "That message is no longer there.");
      const [m] = l.splice(i, 1);
      emit("message", { msg: post(k!, { ...m, date: now(), scheduled: null }) });
      return null;
    },
    around: (k) => ({ messages: clone(list(need(k))), more: false }),
    search: (k, a, net) => {
      const q = String(a.query ?? "").toLowerCase();
      const pool = k ? list(k) : allMessages(net);
      return found(pool.filter((m) => m.kind === "msg" && (m.text.toLowerCase().includes(q) || m.sender.toLowerCase().includes(q))));
    },
    shared: (k, a) => {
      const l = list(need(k));
      const has = (m: Message, kinds: string[]) => m.media.some((md) => kinds.includes(md.kind));
      const pickers: Record<string, (m: Message) => boolean> = {
        media: (m) => has(m, ["photo", "video"]), files: (m) => has(m, ["file"]), links: (m) => /https?:\/\//.test(m.text),
        music: (m) => has(m, ["audio"]), voice: (m) => has(m, ["voice", "video_note"]), gifs: (m) => has(m, ["gif"]),
      };
      return found(l.filter(pickers[String(a.kind)] ?? (() => false)).reverse());
    },
    archive: (k, a) => { const c = chats[need(k)]; c.archived = !!a.on; update(c); return null; },
    read_mentions: () => null,
    topics: (k) => (chats[need(k)]?.forum ? clone(TOPICS) : []),
    comments: (k, a) => `${need(k)}~t${a.id}`,
    leave: () => null,
    delete_chat: () => null,
    new_group: (_k, a) => {
      const key = `tg:${nextChat++}`;
      chats[key] = chat(key, String(a.title), a.channel ? "channel" : "group", { rank: now() });
      members[key] = [{ user: "0", name: "Me", role: "owner", online: true }, ...((a.users as string[]) ?? []).map((u) => ({ user: u, name: PEOPLE[u]?.name ?? u, role: "member", online: !!PEOPLE[u]?.online }))];
      if (a.description) descriptions[key] = String(a.description);
      msgs[key] = [msg(key, "Me", "", 0, { kind: "service", text: a.channel ? "Channel created" : "Group created", html: a.channel ? "Channel created" : "Group created" })];
      update(chats[key]);
      return key;
    },
    invite: (k, a) => {
      const key = need(k);
      for (const n of a.names as string[]) {
        const who = chats[findChat(n)];
        (members[key] ??= []).push({ user: who.id, name: who.title, role: "member", online: who.online });
        const j = msg(key, "Me", "", 0, { kind: "join", text: who.title });
        list(key).push(j);
        emit("message", { msg: clone(j) });
      }
      return 0;
    },
    title: (k, a) => { const c = chats[need(k)]; c.title = String(a.text); update(c); return null; },
    topic: (k, a) => { descriptions[need(k)] = String(a.text); return null; },
    invite_link: (k) => `https://t.me/+demo${need(k).split(":")[1]}`,
    find: (_k, a) => findChat(String(a.query)),
    open_user: (_k, a, net) => keyOfUser(String(a.user), net),
    directory: (_k, a) => {
      const q = String(a.query ?? "").trim().replace(/^@/, "").toLowerCase();
      const all = [
        { id: "@rustlang", name: "Rust Programming Language", topic: "", members: 18234 },
        { id: "@svelte_news", name: "Svelte news", topic: "", members: 4120 },
        { id: "@ghentcyclists", name: "Ghent cyclists", topic: "", members: 312 },
      ];
      const rooms = q.length < 2 ? [] : all.filter((r) => r.name.toLowerCase().includes(q) || r.id.includes(q));
      return { rooms, total: rooms.length };
    },
    join_check: (_k, a) => ({ title: String(a.target).replace(/^.*[/@+]/, ""), members: 312, description: "A made-up channel to try joining.", member: false, key: null }),
    join: (_k, a) => {
      const key = `tg:${nextChat++}`;
      chats[key] = chat(key, String(a.target).replace(/^.*[/@+]/, "") || "New channel", "channel", { rank: now(), can_send: false });
      update(chats[key]);
      return key;
    },
    add_contact: (_k, a) => {
      const id = String(nextChat++);
      PEOPLE[id] = { name: `${a.first} ${a.last ?? ""}`.trim(), phone: String(a.phone) };
      return keyOfUser(id);
    },
    whois: (k, a) => {
      if (a.user) return whois(String(a.user));
      if (a.query) return whois(chats[findChat(String(a.query))].id);
      return whois(chats[need(k).split("~")[0]].id);
    },
    contacts: () => Object.entries(PEOPLE).filter(([, p]) => p.phone).map(([user, p]) => ({ user, name: p.name, first: p.name.split(" ")[0], last: p.name.split(" ").slice(1).join(" "), phone: p.phone!.replace(/\s/g, "") })),
    me_full: (_k, _a, net) => clone(me[net === "dc" ? "dc" : "tg"]),
    set_name: (_k, a, net) => {
      if (net === "tg") { me.tg.first = String(a.first); me.tg.last = String(a.last ?? ""); } else me.dc.name = String(a.name);
      emit("me", { net, identity: identity(net) });
      return null;
    },
    set_username: (_k, a) => { me.tg.username = String(a.username).replace(/^@/, ""); emit("me", { net: "tg", identity: identity("tg") }); return null; },
    set_bio: (_k, a, net) => { me[net === "dc" ? "dc" : "tg"].bio = String(a.bio); return null; },
    set_photo: (_k, a) => { me.tg.photo = String(a.path); return null; },
    privacy: () => clone(privacy),
    privacy_set: (_k, a) => { privacy[a.setting].level = String(a.level); return null; },
    sessions: () => clone(sessions),
    terminate: (_k, a) => { sessions = sessions.filter((s) => s.id !== a.id); return null; },
    blocked: (_k, _a, net) => clone(blocked[net]),
    block: (k, a, net) => {
      const user = a.user ? String(a.user) : chats[need(k)].id;
      blocked[net] = blocked[net].filter((b) => b.user !== user);
      if (a.on) blocked[net].push({ user, name: PEOPLE[user]?.name ?? chats[`${net}:${user}`]?.title ?? user });
      return null;
    },
    sticker_sets: () => [{ id: "animals", title: "Animals", thumb: STICKERS[0].path }],
    sticker_set: () => clone(STICKERS),
    gifs: () => clone(GIFS),
    stories: () => [
      { chat: "tg:3", title: "Céline", photo: null, unseen: true, stories: [{ id: 1, date: now() - 3600 }, { id: 2, date: now() - 1800 }] },
      { chat: "tg:6", title: "Tech news", photo: null, unseen: false, stories: [{ id: 3, date: now() - 7200 }] },
    ],
    story: (_k, a) => ({ id: a.id, date: now() - 1800, caption: ["Morning on the Graslei ☀️", "The belfry from below", "MultiZilla 0.4 is out!"][Number(a.id) - 1] ?? "",
      media: { kind: "photo", path: Number(a.id) === 2 ? belfry : sunset, width: Number(a.id) === 2 ? 420 : 640, height: Number(a.id) === 2 ? 560 : 420 } }),
    file: () => ({ path: null, size: 0, done: 0 }),
    stream: () => null,
    cancel_download: () => null,
  };
  for (const op of ["kick", "ban", "unban", "op", "deop"]) {
    acts[op] = (k, a) => {
      const key = need(k).split("~")[0];
      const user = a.user ? String(a.user) : chats[findChat(String(a.query))].id;
      const l = (members[key] ??= []);
      const m = l.find((x) => x.user === user);
      if (op === "kick") members[key] = l.filter((x) => x.user !== user);
      else if (m) m.role = { ban: "banned", unban: "member", op: "admin", deop: "member" }[op]!;
      if (op === "kick" || op === "ban") emit("message", { msg: post(key, msg(key, "Me", "", 0, { kind: "part", text: m?.name ?? user }), false) });
      return null;
    };
  }

  function identity(net: NetId) {
    return net === "tg"
      ? { name: `${me.tg.first} ${me.tg.last}`.trim(), username: me.tg.username, phone: me.tg.phone, email: null, id: "0" }
      : { name: me.dc.name, username: me.dc.username, phone: null, email: me.dc.email, id: "0" };
  }

  // ------------------------------------------------ the commands

  const commands: Record<string, (a: Args) => unknown> = {
    // the networks are "connected" already; logging in or out, adding an account and
    // Discord's own window need a real account (notInDemo, shown as an error)
    start_networks: () => null,
    tg_start: () => null,
    dc_start: () => null,
    identity: (a) => identity(a.net),
    open_chat: (a) => ({ messages: clone(list(a.chat)), more: false }),
    load_older: () => ({ messages: [], more: false }),
    close_chat: () => null,
    send_text: (a) => post(need(a.chat), mine(a.chat, a.text, { reply: replyOf(a.chat, a.replyTo) })),
    edit_text: (a) => {
      const m = find(need(a.chat), a.id) ?? fail(/* i18n */ "That message is no longer there.");
      Object.assign(m, { text: a.text, html: html(a.text), edited: true });
      return clone(m);
    },
    delete_messages: (a) => {
      msgs[a.chat] = list(a.chat).filter((m) => !a.ids.includes(m.id));
      emit("message-delete", { chat: a.chat, ids: a.ids });
      return null;
    },
    react: (a) => {
      const m = find(need(a.chat), a.id);
      if (m) {
        const same = (e: string) => e.replace(/️/g, "") === String(a.emoji).replace(/️/g, "");
        const r = m.reactions.find((x) => same(x.emoji));
        if (r) { r.count += a.add ? 1 : -1; r.mine = !!a.add; if (r.count <= 0) m.reactions = m.reactions.filter((x) => x !== r); }
        else if (a.add) m.reactions.push({ emoji: a.emoji, count: 1, mine: true });
      }
      emit("reaction", { chat: a.chat, id: a.id, emoji: a.emoji, delta: a.add ? 1 : -1, mine: true });
      return null;
    },
    mark_read: (a) => { const c = chats[a.chat]; if (c) { c.unread = 0; c.mentions = 0; } return null; },
    typing: () => null,
    set_pinned: (a) => { const c = chats[need(a.chat)]; c.pinned = !!a.pinned; update(c); return null; },
    set_muted: (a) => { const c = chats[need(a.chat)]; c.muted = a.seconds > 0; update(c); return null; },
    pin_message: (a) => { const m = find(need(a.chat), a.id); if (m) m.pinned = !!a.pin; return null; },
    download: () => null,
    store_get: (a) => clone(store[a.name] ?? null),
    store_set: (a) => { store[a.name] = clone(a.value); return null; },
    geocode: () => [51.0543, 3.7174],
    act: (a) => {
      const f = acts[a.op] ?? fail(notInDemo(a.op));
      const net: NetId = a.net ?? (a.chat ? a.chat.slice(0, 2) : "tg");
      return f(a.chat ?? null, a.args ?? {}, net);
    },
  };

  /** One command, as Rust would answer it (async; errors as rejected promises). */
  return async (cmd: string, args: Args = {}): Promise<unknown> => {
    const f = commands[cmd] ?? fail(notInDemo(cmd));
    return f(args);
  };
}
