import { describe, expect, it } from "vitest";
import { fileNet, isTg, netName, netOfKey } from "./api";

describe("Telegram networks (one per account)", () => {
  it("knows a Telegram network", () => {
    expect(isTg("tg")).toBe(true);
    expect(isTg("tg-2")).toBe(true);
    expect(isTg("tg-12")).toBe(true);
    expect(isTg("tgx")).toBe(false);
    expect(isTg("tg-")).toBe(false);
    expect(isTg("matrix-2")).toBe(false);
    expect(isTg(null)).toBe(false);
  });

  it("names every account", () => {
    expect(netName.tg).toBe("Telegram");
    expect(netName["tg-2"]).toBe("Telegram 2");
    expect(netName.dc).toBe("Discord");
  });

  it("finds the account of a file and of a chat", () => {
    expect(fileNet("123")).toBe("tg");
    expect(fileNet("tg-3:123")).toBe("tg-3");
    expect(netOfKey("tg-2:-100123")).toBe("tg-2");
  });
});
