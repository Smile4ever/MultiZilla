import { describe, expect, it } from "vitest";
import { ircId } from "./ircnetworks";

describe("ircId", () => {
  it("is the server part of a chat key, as irc.rs makes it", () => {
    expect(ircId("Libera Chat", "irc.libera.chat")).toBe("libera-chat");
    expect(ircId("", "irc.oftc.net")).toBe("irc-oftc-net");
    expect(ircId("  ", " irc.rizon.net ")).toBe("irc-rizon-net");
    expect(ircId("#Été!", "x")).toBe("t");
  });
});
