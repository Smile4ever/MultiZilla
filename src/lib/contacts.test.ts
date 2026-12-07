import { describe, expect, it } from "vitest";
import { csvRows, matchContacts, parseCsv, parseVcard, prettyBirthday } from "./contacts";

describe("Google contacts", () => {
  it("reads Google CSV with quotes and several values", () => {
    const csv = 'First Name,Last Name,Phone 1 - Value,Address 1 - Formatted,Birthday\n' +
      'Anna,Peeters,+32 470 12 34 56 ::: 03 123 45 67,"Kerkstraat 1\n2000 Antwerpen",1990-04-12\n';
    const [c] = parseCsv(csv);
    expect(c.name).toBe("Anna Peeters");
    expect(c.phones).toEqual(["+32 470 12 34 56", "03 123 45 67"]);
    expect(c.addresses[0].text).toBe("Kerkstraat 1, 2000 Antwerpen");
    expect(prettyBirthday(c.birthday)).toBe("12/04/1990");
    expect(csvRows('a,"b ""q""",c')).toEqual([["a", 'b "q"', "c"]]);
  });

  it("reads vCards", () => {
    const v = "BEGIN:VCARD\r\nFN:Bert\r\nTEL;TYPE=cell:0470 11 22 33\r\nitem1.ADR:;;Stationsplein 2;Gent;;9000;België\r\nitem1.X-ABLabel:_$!<Work>!$_\r\nBDAY:--0412\r\nEND:VCARD\r\n";
    const [c] = parseVcard(v);
    expect(c.name).toBe("Bert");
    expect(c.addresses[0]).toEqual({ label: "Work", text: "Stationsplein 2, 9000 Gent, België" });
    expect(prettyBirthday(c.birthday)).toBe("12/04");
  });

  it("links by phone, then by a unique name", () => {
    const cs = parseCsv("Name,Phone 1 - Value\nAnna,+32470123456\nBert,\nBert,\nCéline,\n");
    const m = matchContacts(cs, [
      { key: "tg:1", title: "Someone", phone: "+32 0470123456" },
      { key: "tg:2", title: "Bert", phone: null },
      { key: "tg:3", title: "celine", phone: null },
    ]);
    expect(m["tg:1"].name).toBe("Anna");
    expect(m["tg:2"]).toBeUndefined();
    expect(m["tg:3"].name).toBe("Céline");
  });
});
