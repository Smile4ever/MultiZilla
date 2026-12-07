// Demo mode (multizilla --demo): made-up chats and messages, without an account or a
// connection. A good way to try MultiZilla out, and what the screenshots show.
import type { Chat, Message, Media } from "./api";

const now = () => Math.floor(Date.now() / 1000);

function chat(key: string, title: string, kind: Chat["kind"], extra: Partial<Chat> = {}): Chat {
  const [net, id] = key.split(":");
  return {
    key, net: net as Chat["net"], id, title, kind, username: null, user_id: kind === "private" ? id : null, unread: 0, mentions: 0,
    muted: false, pinned: false, pin_order: 0, archived: false, rank: now(), last_text: "", photo: null, contact: true,
    friend: kind === "private", online: false, server: null, folders: [], can_send: true, draft: "", forum: false, stories: false,
    guild: null, ...extra,
  };
}

let seq = 1000;
export function msg(chatKey: string, sender: string, text: string, ago: number, extra: Partial<Message> = {}): Message {
  return {
    chat: chatKey, id: String(seq++), date: now() - ago, sender_id: sender, sender, out: sender === "Me", kind: "msg",
    html: text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/\n/g, "<br>"), text, media: [], reply: null,
    reactions: [], edited: false, pinned: false, mentioned: false, forwarded: null, read: true, album: null, poll: null,
    buttons: [], comments: null, scheduled: null, thread: null, ...extra,
  };
}

const voice: Media = { kind: "voice", name: "", size: 21000, width: 0, height: 0, duration: 7, preview: null, path: null, file: null, mime: "audio/ogg",
  waveform: [2, 5, 9, 14, 20, 26, 22, 17, 12, 18, 25, 30, 24, 16, 10, 6, 12, 19, 27, 21, 13, 8, 4, 2] };

// a made-up photo: a sunset over the Leie
const sunset = "data:image/svg+xml;base64," + btoa(`<svg xmlns="http://www.w3.org/2000/svg" width="640" height="420"><defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ff9a5a"/><stop offset="1" stop-color="#6a4c93"/></linearGradient></defs><rect width="640" height="420" fill="url(#s)"/><circle cx="320" cy="250" r="70" fill="#ffd27a"/><rect y="270" width="640" height="150" fill="#2b3a67"/><path d="M0 270 L120 200 L210 260 L330 180 L460 255 L560 210 L640 250 L640 270 Z" fill="#3c2f5c"/></svg>`);
const photo: Media = { kind: "photo", name: "", size: 182000, width: 640, height: 420, duration: 0, preview: sunset, path: sunset, file: null, mime: "image/jpeg", waveform: null };

export const CHATS: Chat[] = [
  chat("tg:1", "Anna Peeters", "private", { online: true, unread: 2, rank: now() - 60 }),
  chat("tg:2", "Bert", "private", { rank: now() - 3600, pinned: true }),
  chat("tg:3", "Céline", "private", { rank: now() - 86400 * 3, stories: true }),
  chat("tg:4", "Weekend in Ghent", "group", { rank: now() - 600, unread: 5, mentions: 1 }),
  chat("tg:5", "Cycling club", "group", { rank: now() - 7200, muted: true, unread: 12 }),
  chat("tg:6", "Tech news", "channel", { rank: now() - 1800, can_send: false }),
  chat("tg:7", "Old classmates", "group", { rank: now() - 86400 * 40, archived: true }),
  chat("dc:11", "Dries", "private", { friend: true, rank: now() - 900, online: true }),
  chat("dc:12", "Gaming › #general", "group", { server: "Gaming", guild: "g1", rank: now() - 300, unread: 3 }),
  chat("dc:13", "Gaming › #screenshots", "group", { server: "Gaming", guild: "g1", rank: now() - 5000 }),
];

export function messages(key: string): Message[] {
  switch (key) {
    case "tg:1":
      return [
        msg(key, "Anna Peeters", "Hi! Are you coming on Saturday? 🎉", 7200),
        msg(key, "Me", "Sure, what time?", 7000),
        msg(key, "Anna Peeters", "Around 8. Bring something to drink :)", 6900, { reactions: [{ emoji: "👍", count: 1, mine: true }] }),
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
        msg(key, "Céline", "Train arrives at 10:12 in Gent-Sint-Pieters", 8000),
        msg(key, "Dries", "I'll be there by bike", 7900),
        p,
        msg(key, "Céline", "@Me can you book the table?", 600, { mentioned: true }),
      ];
    }
    case "tg:6":
      return [
        msg(key, "Tech news", "A new version of your favourite chat client is out: tabs, a sidebar and ChatZilla columns.", 3600, { comments: 12, reactions: [{ emoji: "🔥", count: 48, mine: false }] }),
        msg(key, "Tech news", "Rust 1.100 released with faster builds.", 1800, { comments: 3 }),
      ];
    case "dc:12":
      return [
        msg(key, "Dries", "anyone up for a game tonight?", 1200),
        msg(key, "Lotte", "yes! after 9", 1100, { reactions: [{ emoji: "😂", count: 2, mine: false }] }),
        msg(key, "Me", "count me in", 300),
      ];
    case "tg:3":
      return [
        msg(key, "Céline", "Look at this, from the bridge in Ghent 😍", 90000, { media: [photo] }),
        msg(key, "Me", "Wow, beautiful!", 89000),
      ];
    default:
      return [msg(key, CHATS.find((c) => c.key === key)?.title ?? "?", "Hello! 👋", 5000), msg(key, "Me", "Hi there", 4800)];
  }
}

const replies = ["😄", "Sounds good!", "Haha, sure", "Let me check and get back to you.", "👍", "Nice!"];
export function reply(key: string): Message {
  const c = CHATS.find((x) => x.key === key);
  const who = c?.kind === "private" ? c.title : "Bert";
  return msg(key, who, replies[Math.floor(Math.random() * replies.length)], 0);
}
