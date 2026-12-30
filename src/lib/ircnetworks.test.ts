import { describe, expect, it } from "vitest";
import { ircId, keepChannel, removedChannels } from "./ircnetworks";

describe("ircId", () => {
  it("is the server part of a chat key, as irc.rs makes it", () => {
    expect(ircId("Libera Chat", "irc.libera.chat")).toBe("libera-chat");
    expect(ircId("", "irc.oftc.net")).toBe("irc-oftc-net");
    expect(ircId("  ", " irc.rizon.net ")).toBe("irc-rizon-net");
    expect(ircId("#Été!", "x")).toBe("t");
  });
});

describe("channels in the settings", () => {
  const servers = [{ name: "Libera", host: "irc.libera.chat", channels: ["#Rust", "#a[b]"] }, { name: "", host: "irc.oftc.net" }];

  it("keeps or drops a channel you leave", () => {
    expect(keepChannel(servers, "libera", "#rust", true)).toBe(servers);
    expect(keepChannel(servers, "libera", "#rust", false)[0].channels).toEqual(["#a[b]"]);
    expect(keepChannel(servers, "libera", "#A{B}", false)[0].channels).toEqual(["#Rust"]);
    expect(keepChannel(servers, "irc-oftc-net", "#new", true)[1].channels).toEqual(["#new"]);
    expect(keepChannel(servers, "irc-oftc-net", "#new", false)).toBe(servers);
    expect(keepChannel(servers, "gone", "#new", true)).toBe(servers);
  });

  it("finds the open chats of channels taken out", () => {
    const chats = [
      { key: "irc:libera/#rust", title: "#rust" },
      { key: "irc:libera/#rust-nl", title: "#rust-nl" }, // joined by hand: stays
      { key: "irc:irc-oftc-net/#rust", title: "#rust" },
      { key: "tg:1", title: "#rust" },
    ];
    const after = [{ ...servers[0], channels: ["#a[b]"] }, servers[1]];
    expect(removedChannels(servers, after, chats).map((c) => c.key)).toEqual(["irc:libera/#rust"]);
    expect(removedChannels(servers, servers, chats)).toEqual([]);
  });
});
