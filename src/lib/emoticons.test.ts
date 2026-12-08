import { describe, expect, it } from "vitest";
import { textHearts } from "./emoticons";

describe("textHearts", () => {
  it("turns <3 and </3 into hearts", () => {
    expect(textHearts("<3")).toBe("❤️");
    expect(textHearts("love you <3 <333")).toBe("love you ❤️ ❤️");
    expect(textHearts("oh </3")).toBe("oh 💔");
  });
  it("leaves <3 inside other text alone", () => {
    expect(textHearts("a<3b")).toBe("a<3b");
    expect(textHearts("x <3.5")).toBe("x <3.5");
  });
});
