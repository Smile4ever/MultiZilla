import { describe, expect, it } from "vitest";
import type { Chat } from "./api";
import { bump, decayed, frequent, HALF_LIFE, pruned, type Use } from "./frequent";

const chat = (key: string, extra: Partial<Chat> = {}) => ({ key, net: "tg", title: key, sent: 0, rank: 0, archived: false, muted: false, ...extra }) as Chat;
const now = 1_000 * HALF_LIFE;

describe("frequent chats", () => {
  it("halves a score every half-life", () => {
    expect(decayed({ score: 8, at: now - 2 * HALF_LIFE }, now)).toBeCloseTo(2);
    expect(bump({ score: 4, at: now - HALF_LIFE }, now)).toEqual({ score: 3, at: now });
    expect(bump(undefined, now)).toEqual({ score: 1, at: now });
  });

  it("puts recent use above old use", () => {
    const usage: Record<string, Use> = {
      old: { score: 10, at: now - 5 * HALF_LIFE }, // ~0.31 now
      new: { score: 2, at: now },
    };
    expect(frequent([chat("old"), chat("new")], usage, 5, now).map((c) => c.key)).toEqual(["new", "old"]);
  });

  it("fills up with chats you wrote in, then the latest active ones", () => {
    const chats = [chat("a", { rank: 5 }), chat("b", { sent: 9 }), chat("c", { rank: 7 }), chat("d", { rank: 9, archived: true }), chat("e", { rank: 1 })];
    const usage = { e: { score: 1, at: now } };
    expect(frequent(chats, usage, 4, now).map((c) => c.key)).toEqual(["e", "b", "c", "a"]);
  });

  it("leaves out a chat taken out by hand, until it is used again", () => {
    const usage: Record<string, Use> = { a: { score: 0, at: now, hidden: true } };
    expect(frequent([chat("a", { sent: 5 }), chat("b")], usage, 5, now).map((c) => c.key)).toEqual(["b"]);
    usage.a = bump(usage.a, now);
    expect(frequent([chat("a"), chat("b")], usage, 5, now)[0].key).toBe("a");
  });

  it("forgets chats unused for months, not those taken out", () => {
    const usage: Record<string, Use> = {
      gone: { score: 1, at: now - 20 * HALF_LIFE },
      kept: { score: 1, at: now - HALF_LIFE },
      out: { score: 0, at: now - 20 * HALF_LIFE, hidden: true },
    };
    expect(Object.keys(pruned(usage, now)).sort()).toEqual(["kept", "out"]);
  });
});
