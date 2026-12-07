import { describe, expect, it } from "vitest";
import { parseCoords, parseDuration, parsePoll, parseWhen, stalkRegex } from "./cmdparse";

describe("durations", () => {
  it("reads units in English and Dutch", () => {
    expect(parseDuration("30m")).toBe(1800);
    expect(parseDuration("+2h")).toBe(7200);
    expect(parseDuration("8u")).toBe(28800);
    expect(parseDuration("2 dagen")).toBe(172800);
    expect(parseDuration("15")).toBe(900);
    expect(parseDuration("forever")).toBeNull();
    expect(() => parseDuration("soon")).toThrow();
  });
});

describe("times", () => {
  const now = new Date(2026, 11, 7, 14, 0, 0);
  it("relative, clock, tomorrow and dates", () => {
    expect(parseWhen("+30m hi", now)[0].getTime()).toBe(now.getTime() + 1800_000);
    expect(parseWhen("+30m hi", now)[1]).toBe("hi");
    const [d1] = parseWhen("18:30 text", now);
    expect([d1.getDate(), d1.getHours(), d1.getMinutes()]).toEqual([7, 18, 30]);
    const [d2] = parseWhen("9:00 early", now);
    expect(d2.getDate()).toBe(8); // passed today: tomorrow
    const [d3, rest] = parseWhen("morgen 9u30 koffie", now);
    expect([d3.getDate(), d3.getHours(), d3.getMinutes(), rest]).toEqual([8, 9, 30, "koffie"]);
    const [d4] = parseWhen("24/12 18:00 x", now);
    expect([d4.getMonth(), d4.getDate(), d4.getFullYear()]).toEqual([11, 24, 2026]);
    const [d5] = parseWhen("1/3 8:00 x", now);
    expect(d5.getFullYear()).toBe(2027);
    expect(() => parseWhen("later", now)).toThrow();
  });
});

describe("polls", () => {
  it("options, flags and quizzes", () => {
    expect(parsePoll("Pizza? | yes | no")).toEqual({ question: "Pizza?", options: ["yes", "no"], multiple: false, correct: null, anonymous: true });
    const p = parsePoll("-m -o Which? | a | b | c");
    expect([p.multiple, p.anonymous, p.options.length]).toEqual([true, false, 3]);
    expect(parsePoll("2+2? | 3 | *4").correct).toBe(1);
    expect(() => parsePoll("only | one")).toThrow();
    expect(() => parsePoll("-m q | *a | b")).toThrow();
  });
});

describe("coordinates and keywords", () => {
  it("coordinates", () => {
    expect(parseCoords("51.05, 3.72")).toEqual([51.05, 3.72]);
    expect(parseCoords("51,05 3,72")).toEqual([51.05, 3.72]);
    expect(parseCoords("Brussels")).toBeNull();
    expect(parseCoords("95, 3")).toBeNull();
  });
  it("whole words only", () => {
    const r = stalkRegex(["bike", "ice cream"])!;
    expect(r.test("New Bike!")).toBe(true);
    expect(r.test("bikes")).toBe(false);
    expect(r.test("some ice  cream")).toBe(true);
    expect(stalkRegex([" "])).toBeNull();
  });
});
