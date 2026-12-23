import { describe, expect, it } from "vitest";
import type { Chat } from "./api";
import { byServer, channelName, DAY, isRare, type RareRule } from "./chatlist";

const chat = (key: string, extra: Partial<Chat> = {}) =>
  ({ key, net: "dc", title: key, kind: "group", sent: 0, rank: 0, unread: 0, mentions: 0, archived: false, muted: false, pinned: false, guild: null, server: null, photo: null, ...extra }) as Chat;
const now = 1000 * DAY;
const rule = (extra: Partial<RareRule> = {}): RareRule => ({ days: 28, since: 0, now, usage: {}, open: new Set(), ...extra });

describe("rarely read", () => {
  it("is a group not opened or written in for the number of days", () => {
    expect(isRare(chat("a"), rule())).toBe(true);
    expect(isRare(chat("a"), rule({ usage: { a: { score: 1, at: now - 3 * DAY } } }))).toBe(false);
    expect(isRare(chat("a"), rule({ usage: { a: { score: 1, at: now - 40 * DAY } } }))).toBe(true);
    expect(isRare(chat("a", { sent: (now - 2 * DAY) / 1000 }), rule())).toBe(false);
  });

  it("waits the number of days after MultiZilla started keeping track", () => {
    expect(isRare(chat("a"), rule({ since: now - 5 * DAY }))).toBe(false);
    expect(isRare(chat("a"), rule({ since: now - 30 * DAY }))).toBe(true);
  });

  it("never takes people, pinned or open chats, mentions, or when switched off", () => {
    expect(isRare(chat("p", { kind: "private" }), rule())).toBe(false);
    expect(isRare(chat("a", { pinned: true }), rule())).toBe(false);
    expect(isRare(chat("a", { mentions: 1 }), rule())).toBe(false);
    expect(isRare(chat("a", { archived: true }), rule())).toBe(false);
    expect(isRare(chat("a"), rule({ open: new Set(["a"]) }))).toBe(false);
    expect(isRare(chat("a"), rule({ days: 0 }))).toBe(false);
  });

  it("doesn't count a chat taken out of the most used list as used", () => {
    expect(isRare(chat("a"), rule({ usage: { a: { score: 0, at: now, hidden: true } } }))).toBe(true);
  });
});

describe("by server", () => {
  it("puts the channels of a server together, where its first channel was", () => {
    const list = [
      chat("x1", { guild: "x", server: "X", unread: 2 }),
      chat("solo"),
      chat("y1", { guild: "y", server: "Y" }),
      chat("x2", { guild: "x", server: "X", unread: 3, muted: true, mentions: 1 }),
    ];
    const rows = byServer(list);
    expect(rows.map((r) => (r.kind === "chat" ? r.chat.key : `[${r.id}]`))).toEqual(["[x]", "solo", "y1"]);
    const x = rows[0];
    expect(x.kind === "server" && [x.name, x.chats.length, x.unread, x.mentions]).toEqual(["X", 2, 2, 1]);
  });

  it("keeps the same server apart on two Discord accounts", () => {
    const list = [
      chat("dc:1", { guild: "x", server: "X" }),
      chat("dc-2:1", { net: "dc-2", guild: "x", server: "X" }),
      chat("dc:2", { guild: "x", server: "X" }),
      chat("dc-2:2", { net: "dc-2", guild: "x", server: "X" }),
    ];
    const rows = byServer(list);
    expect(rows.map((r) => (r.kind === "server" ? [r.id, r.net, r.guild, r.chats.length] : null))).toEqual([["x", "dc", "x", 2], ["dc-2/x", "dc-2", "x", 2]]);
  });

  it("shows the channel's own name under its server", () => {
    expect(channelName(chat("a", { title: "Rust › #general", guild: "g" }))).toBe("#general");
    expect(channelName(chat("a", { title: "Someone" }))).toBe("Someone");
  });
});
