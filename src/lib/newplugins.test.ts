import { describe, expect, it } from "vitest";
import type { PluginInfo } from "./api";
import { needsAccount, pending, pluginsConfig } from "./newplugins";

const plugin = (id: string, more: Partial<PluginInfo> = {}): PluginInfo => ({
  id, name: id, version: "1.0", description: "", dir: `C:/plugins/${id}`, builtin: false, account_of: null,
  settings: [], values: {}, enabled: false, running: false, connected: false, text: "",
  origin: "user", decided: false, new: true, type: "network", commands: [], watch_messages: false, ...more,
});

describe("pending", () => {
  it("asks only about undecided plugins from the settings folder", () => {
    const list = [
      plugin("echo"),
      plugin("shipped", { origin: "installed", new: false }),
      plugin("matrix", { origin: "builtin", builtin: true, new: false }),
      plugin("known", { decided: true, new: false, enabled: true }),
      plugin("echo-2", { account_of: "echo" }),
    ];
    expect(pending(list, new Set()).map((p) => p.id)).toEqual(["echo"]);
  });

  it("skips what was shown this session, in the order found", () => {
    const list = [plugin("a"), plugin("b"), plugin("c")];
    expect(pending(list, new Set(["a"])).map((p) => p.id)).toEqual(["b", "c"]);
  });
});

describe("needsAccount", () => {
  it("is a plugin with settings to fill in", () => {
    expect(needsAccount(plugin("echo"))).toBe(false);
    expect(needsAccount(plugin("mx", { settings: [{ key: "token", type: "password" }] }))).toBe(true);
  });
});

describe("pluginsConfig", () => {
  it("never turns 'not asked yet' into 'off'", () => {
    const all = pluginsConfig({}, [plugin("mx", { settings: [{ key: "user" }], values: { user: "@me" } })]);
    expect(all.mx).toEqual({ settings: { user: "@me" } });
  });

  it("keeps decisions, also of plugins without settings, and fields Rust doesn't send", () => {
    const old = { echo: { enabled: true, extra: 1 } };
    const all = pluginsConfig(old, [plugin("echo", { decided: true, enabled: false, new: false })]);
    expect(all.echo).toEqual({ extra: 1, enabled: false, settings: {} });
  });

  it("leaves plugins it doesn't list alone, but drops extra accounts that are gone", () => {
    const old = { gone: { enabled: true }, "mx-2": { enabled: true }, "mx-3": { enabled: false } };
    const list = [plugin("mx", { origin: "builtin", builtin: true, decided: true, enabled: true, new: false, settings: [{ key: "user" }] }),
      plugin("mx-3", { account_of: "mx", decided: true, new: false, settings: [{ key: "user" }] })];
    const all = pluginsConfig(old, list);
    expect(Object.keys(all).sort()).toEqual(["gone", "mx", "mx-3"]);
  });
});
