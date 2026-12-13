import { describe, expect, it } from "vitest";
import { hostMatches, parseIrcLink } from "./irclink";

describe("parseIrcLink", () => {
  it("reads a channel", () => {
    expect(parseIrcLink("irc://irc.libera.chat/#rust")).toEqual({ host: "irc.libera.chat", port: 6697, tls: true, target: "#rust", isNick: false, key: "" });
    expect(parseIrcLink("irc://irc.libera.chat/rust")?.target).toBe("#rust");
    expect(parseIrcLink("ircs://Irc.Libera.Chat:6697/%23rust")).toMatchObject({ host: "irc.libera.chat", port: 6697, tls: true, target: "#rust" });
  });
  it("knows plain ports, keys and nicks", () => {
    expect(parseIrcLink("irc://irc.example.org:6667/#x")).toMatchObject({ port: 6667, tls: false });
    expect(parseIrcLink("irc://irc.example.org/#secret?key=hunter2")?.key).toBe("hunter2");
    expect(parseIrcLink("irc://irc.example.org/#secret,needkey")?.target).toBe("#secret");
    expect(parseIrcLink("irc://irc.example.org/bob,isnick")).toMatchObject({ target: "bob", isNick: true });
    expect(parseIrcLink("irc://irc.example.org")).toMatchObject({ target: "" });
  });
  it("refuses other links", () => {
    expect(parseIrcLink("https://example.org/#x")).toBeNull();
    expect(parseIrcLink("irc://")).toBeNull();
  });
  it("matches a host in a list", () => {
    expect(hostMatches("a.example.org, b.example.org", "B.example.org")).toBe(true);
    expect(hostMatches("a.example.org", "example.org")).toBe(false);
  });
});
