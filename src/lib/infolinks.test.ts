import { describe, expect, it } from "vitest";
import { infoLine } from "./infolinks";

const names = { tg: "Telegram", dc: "Discord", irc: "IRC", matrix: "Matrix" };

describe("channels in info lines", () => {
  it("finds IRC channels and the server", () => {
    const l = infoLine("IRC: Libera: #rust ##rust Forwarding to another channel", names);
    expect(l.net).toBe("irc");
    expect(l.server).toBe("Libera");
    expect(l.parts.filter((p) => p.channel).map((p) => p.channel)).toEqual(["#rust", "##rust"]);
    expect(l.parts.map((p) => p.text).join("")).toBe("IRC: Libera: #rust ##rust Forwarding to another channel");
  });

  it("finds Matrix rooms", () => {
    const l = infoLine("Matrix: invited to Rust: /join !abc:matrix.org", names);
    expect(l.net).toBe("matrix");
    expect(l.parts.find((p) => p.channel)?.channel).toBe("!abc:matrix.org");
  });

  it("leaves other lines alone", () => {
    expect(infoLine("Telegram: connected #1", names).parts).toEqual([{ text: "Telegram: connected #1" }]);
    expect(infoLine("Plain line", names).net).toBeNull();
  });
});
