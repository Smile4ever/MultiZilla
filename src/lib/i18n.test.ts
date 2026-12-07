import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { parsePo } from "./i18n.svelte";

describe("parsePo", () => {
  it("reads single and multi-line entries, skips empty and fuzzy ones", () => {
    const po = [
      'msgid ""', 'msgstr ""', '"Content-Type: text/plain; charset=UTF-8\\n"', "",
      'msgid "Hello"', 'msgstr "Hallo"', "",
      'msgid ""', '"Two "', '"lines\\n"', 'msgstr ""', '"Twee "', '"regels\\n"', "",
      'msgid "Empty"', 'msgstr ""', "",
      "#, fuzzy", 'msgid "Fuzzy"', 'msgstr "Wazig"', "",
      'msgid "Say \\"hi\\""', 'msgstr "Zeg \\"hoi\\""',
    ].join("\n");
    const m = parsePo(po);
    expect(m.get("Hello")).toBe("Hallo");
    expect(m.get("Two lines\n")).toBe("Twee regels\n");
    expect(m.has("Empty")).toBe(false);
    expect(m.has("Fuzzy")).toBe(false);
    expect(m.get('Say "hi"')).toBe('Zeg "hoi"');
  });

  it("reads the Dutch catalogue", () => {
    const m = parsePo(readFileSync("locale/nl.po", "utf8"));
    expect(m.size).toBeGreaterThan(150);
    expect(m.get("Find a friend or group")).toBe("Zoek vriend of groep");
    expect(m.get("&Edit")).toBe("&Bewerken");
  });
});
