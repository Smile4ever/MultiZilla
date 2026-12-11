import { describe, expect, it } from "vitest";
import { actionName, errText, notInDemo } from "./actions";

describe("errors that say what could not be done", () => {
  it("names the action from Rust's JSON error", () => {
    const e = JSON.stringify({ text: "{action} is not possible on {net}.", vars: { action: "edit", net: "IRC" } });
    expect(errText(e)).toBe("Editing a message is not possible on IRC.");
    expect(errText(new Error(e))).toBe("Editing a message is not possible on IRC.");
  });

  it("shows an action it doesn't know as it is", () => {
    expect(actionName("frobnicate")).toBe("“frobnicate”");
  });

  it("leaves plain errors alone", () => {
    expect(errText("Error: Not logged in.")).toBe("Not logged in.");
    expect(errText("{not json")).toBe("{not json");
    expect(errText("FRESH_RESET_AUTHORISATION_FORBIDDEN")).toMatch(/24 hours/);
    expect(errText("USER_ALREADY_PARTICIPANT")).toBe("That person is already in the group.");
    expect(errText("Error: 400: USER_ALREADY_PARTICIPANT")).toBe("That person is already in the group.");
    expect(errText("Too Many Requests: retry after 42")).toBe("Telegram asks to wait 42 seconds before trying again.");
  });

  it("says what demo mode can't do", () => {
    expect(errText(notInDemo("tg_remove_account"))).toBe("Removing a Telegram account is not possible in demo mode: it only has made-up chats.");
  });
});
