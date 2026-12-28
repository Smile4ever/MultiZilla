import { describe, expect, it } from "vitest";
import { hasMessageLink, linkToCopy } from "./links";

describe("links of the message menu", () => {
  const none = () => false;
  it("offers a message link only where one exists", () => {
    expect(hasMessageLink("tg:-1001234567890", none)).toBe(true);
    expect(hasMessageLink("tg-2:-1001234567890~f5", none)).toBe(true);
    expect(hasMessageLink("tg:123456789", none)).toBe(false); // a person
    expect(hasMessageLink("tg:-4567890123", none)).toBe(false); // a basic group
    expect(hasMessageLink("tg:-2000001234567", none)).toBe(false); // a secret chat
    expect(hasMessageLink("dc:42", none)).toBe(true);
    expect(hasMessageLink("irc:Libera:#rust", none)).toBe(false);
    expect(hasMessageLink("own:1", (_n, what) => what === "message_link")).toBe(true);
  });
  it("copies the pressed link, or the only one", () => {
    expect(linkToCopy("https://a.org/", ["https://a.org/", "https://b.org/"])).toBe("https://a.org/");
    expect(linkToCopy(null, ["https://a.org/", "https://a.org/"])).toBe("https://a.org/");
    expect(linkToCopy(null, ["https://a.org/", "https://b.org/"])).toBeNull();
    expect(linkToCopy(null, [])).toBeNull();
    expect(linkToCopy("mailto:me@a.org", [])).toBe("me@a.org");
  });
});
