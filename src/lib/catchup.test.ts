import { describe, expect, it } from "vitest";
import type { Message } from "./api";
import { mergeNewest } from "./catchup";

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
