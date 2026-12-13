import { describe, expect, it } from "vitest";
import type { Message } from "./api";
import { mergeNewest, olderOnly, renamed } from "./catchup";

const msg = (id: string, date: number, extra: Partial<Message> = {}): Message =>
  ({ id, date, chat: "dc:1", kind: "msg", text: id, ...extra }) as Message;
const ids = (l: Message[]) => l.map((m) => m.id);

describe("mergeNewest", () => {
  it("adds what came while away after what is shown", () => {
    const r = mergeNewest([msg("1", 1), msg("2", 2)], [msg("2", 2), msg("3", 3), msg("4", 4)], true);
    expect(ids(r!.list)).toEqual(["1", "2", "3", "4"]);
    expect(r!.replaced).toBe(false);
  });

  it("nothing new: no change", () => {
    expect(mergeNewest([msg("1", 1), msg("2", 2)], [msg("1", 1), msg("2", 2)], false)).toBeNull();
    expect(mergeNewest([msg("1", 1)], [], false)).toBeNull();
  });

  it("takes the fresher copy of a message it has", () => {
    const r = mergeNewest([msg("1", 1), msg("2", 2, { text: "old" })], [msg("2", 2, { text: "edited" }), msg("3", 3)], true);
    expect(r!.list[1].text).toBe("edited");
  });

  it("a gap it can't fill: the newest page replaces the list, MultiZilla's own lines stay", () => {
    const info = msg("i123", 5, { kind: "info" });
    const r = mergeNewest([msg("1", 1), info], [msg("8", 8), msg("9", 9)], true);
    expect(ids(r!.list)).toEqual(["i123", "8", "9"]);
    expect(r!.replaced).toBe(true);
  });

  it("no gap when the page is the whole history", () => {
    const r = mergeNewest([msg("1", 1)], [msg("8", 8), msg("9", 9)], false);
    expect(ids(r!.list)).toEqual(["1", "8", "9"]);
  });

  it("a chat that couldn't load yet gets the page", () => {
    const r = mergeNewest([msg("5", 5)].slice(1), [msg("8", 8), msg("9", 9)], true);
    expect(ids(r!.list)).toEqual(["8", "9"]);
    expect(r!.replaced).toBe(true);
  });
});

describe("another id for the same message (IRC chathistory)", () => {
  const me = { sender_id: "me" };
  it("takes the network's copy instead of showing it twice, reactions and replies kept", () => {
    const shown = [
      msg("101", 100, { ...me, text: "ok", reactions: [{ emoji: "👍", count: 1, mine: false }] } as Partial<Message>),
      msg("102", 101, { ...me, text: "ok" }),
      msg("103", 103, { sender_id: "bob", text: "fine", reply: { id: "101", sender: "me", snippet: "ok" } }),
    ];
    const net = [msg("a1", 98, { ...me, text: "ok" }), msg("a2", 99, { ...me, text: "ok" }), msg("a3", 104, { sender_id: "bob", text: "new" })];
    const r = mergeNewest(shown, net, true)!;
    expect(ids(r.list)).toEqual(["a1", "a2", "103", "a3"]);
    expect(r.list[0].reactions).toHaveLength(1);
    expect(r.list[2].reply?.id).toBe("a1");
    expect(renamed(shown, [])).toBe(shown);
  });

  it("older messages it already shows under another id are left out", () => {
    const shown = [msg("105", 105, { ...me, text: "hi" })];
    expect(ids(olderOnly(shown, [msg("a0", 50, me), msg("a5", 104, { ...me, text: "hi" })]))).toEqual(["a0"]);
  });
});
