import { describe, expect, it } from "vitest";
import { nickColour, size, stamp } from "./time";

describe("time and names", () => {
  it("formats timestamps like the Python version", () => {
    const d = new Date();
    d.setHours(14, 3, 27, 0);
    const unix = Math.floor(d.getTime() / 1000);
    expect(stamp(unix, "uur")).toBe("14:03");
    expect(stamp(unix, "seconden")).toBe("14:03:27");
    expect(stamp(unix, "datum")).toMatch(/^\d\d\/\d\d 14:03$/);
  });
  it("gives the same name the same colour", () => {
    expect(nickColour("42", "Jan", false)).toBe(nickColour("42", "Other name", false));
    expect(nickColour("42", "Jan", true)).toBe("var(--nick-self)");
  });
  it("shows sizes", () => {
    expect(size(512)).toBe("512 B");
    expect(size(2048)).toBe("2 KB");
    expect(size(3 * 1024 * 1024)).toBe("3.0 MB");
  });
});
