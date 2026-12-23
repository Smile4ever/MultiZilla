// Accounts, one row each, whatever the network: the overview in Preferences › Networks &
// accounts, the pages of the networks, /logout and "start over" in Add an account all
// remove an account the same way, with the same question.
//
// Two ideas, the same words everywhere:
//   Disconnect / Connect  for a while; everything stays
//   Remove account…       for good: logged out at the service, and its session, chats,
//                         messages and settings forgotten on this computer
import { api, isTg, netName, type NetId, type PluginInfo } from "./api";
import { store } from "./store.svelte";
import { t } from "./i18n.svelte";
import { ircId } from "./ircnetworks";

export { ircId };

export type AccountKind = "tg" | "dc" | "irc" | "plugin";

export interface AccountRow {
  /** unique: "tg:<account>", "dc" (or "dc-2", …), "irc:<server id>", "plugin:<id>" */
  key: string;
  kind: AccountKind;
  /** the Telegram account, the Discord network, the IRC server id or the plugin id */
  id: string;
  /** whose state (dot, text) it shows: "tg", "tg-2", "dc", "irc" or the plugin id */
  net: NetId;
  /** "Telegram", "Matrix 2", … */
  network: string;
  /** who it is: "@geoffrey", "Libera · geoff", … */
  who: string;
  connected: boolean;
  /** "connected", "not in use", … (translated) */
  state: string;
  /** its page in Preferences */
  page: string;
  /** false: a plugin without a login, which is only switched on or off */
  removable: boolean;
  /** what its chat keys start with, to close them once it is gone */
  prefix: string | null;
}

const state = (net: NetId) => t(store.netState[net]?.text || "not connected", store.netState[net]?.vars);

/** A plugin with settings that has been filled in or logged in: an account. Which settings
 * count is plugin.json's "login.account" (Matrix: its ID, or a login via the browser);
 * without it, any field but a checkbox. */
export function pluginHasAccount(p: PluginInfo): boolean {
  if (store.identity[p.id]) return true;
  const filled = (k: string) => p.values[k] !== undefined && p.values[k] !== "" && p.values[k] !== false && p.values[k] !== null;
  const keys = p.login?.account;
  if (keys?.length) return keys.some(filled);
  return p.settings.some((f) => f.type !== "checkbox" && filled(f.key));
}

/** The network of a Telegram account: "tg" for the first, "tg-2", … for the others
 * (config.tg_nets); undefined for one the backend has not given a network yet. */
export function tgNet(account: string): NetId | undefined {
  if (account === String(store.config.account ?? "")) return "tg";
  return (store.config.tg_nets as Record<string, string> | undefined)?.[account];
}

/** The Telegram account of a network: the opposite of tgNet. */
export function tgAccount(net: NetId): string | undefined {
  return ((store.config.accounts as string[] | undefined) ?? [""]).find((a) => tgNet(a) === net);
}

/** Every account MultiZilla has, in the order of the networks. */
export function accountRows(): AccountRow[] {
  const rows: AccountRow[] = [];
  const cfg = store.config;

  // Telegram: every account on this computer, each connected as its own network
  const accounts = (cfg.accounts as string[] | undefined) ?? [""];
  const labels = (cfg.account_labels as Record<string, string> | undefined) ?? {};
  const usesTg = store.networks.includes("tg") || Boolean(store.identity.tg) || accounts.some((a) => labels[a]);
  if (usesTg) {
    for (const a of accounts) {
      const net = tgNet(a);
      if (!net) continue;
      const me = store.identity[net];
      rows.push({
        key: `tg:${a}`, kind: "tg", id: a, net, network: netName[net],
        who: me ? (me.username ? `@${me.username}` : me.name) : labels[a] || a || t("not logged in yet"),
        connected: Boolean(store.netState[net]?.connected), state: state(net),
        page: net, removable: true, prefix: `${net}:`,
      });
    }
  }

  // Discord: the first account ("dc") and every other one ("dc-2", …), each a program of its own
  for (const net of store.dcNets()) {
    const used = net === "dc" ? store.networks.includes("dc") : Boolean(store.plugins.find((p) => p.id === net)?.enabled);
    const me = store.identity[net];
    if (!used && !me) continue;
    rows.push({
      key: net, kind: "dc", id: net, net, network: netName[net],
      who: me ? (me.username ? `@${me.username}` : me.name) : t("not logged in"),
      connected: Boolean(store.netState[net]?.connected), state: state(net), page: net, removable: true, prefix: `${net}:`,
    });
  }

  // IRC: a server is an account (a nickname on a network)
  for (const s of (cfg.irc_servers as Record<string, unknown>[] | undefined) ?? []) {
    const name = String(s.name ?? ""), host = String(s.host ?? "");
    if (!host.trim()) continue;
    const id = ircId(name, host);
    rows.push({
      key: `irc:${id}`, kind: "irc", id, net: "irc", network: "IRC",
      who: [name || host, String(s.nick ?? "")].filter(Boolean).join(" · "),
      connected: Boolean(store.netState.irc?.connected), state: state("irc"), page: "irc", removable: true, prefix: `irc:${id}/`,
    });
  }

  // plugins (Matrix, and programs in the plugins folder): those with a login are accounts;
  // one without is listed while it is on, to switch it off on its page
  for (const p of store.extraPlugins) {
    const login = p.settings.length > 0;
    if (login ? !pluginHasAccount(p) : !p.enabled) continue;
    const me = store.identity[p.id];
    rows.push({
      key: `plugin:${p.id}`, kind: "plugin", id: p.id, net: p.id, network: p.name,
      who: me ? (me.username ? `@${me.username}` : me.name) : String(p.values.user || "") || (login ? t("not logged in") : ""),
      connected: Boolean(store.netState[p.id]?.connected), state: state(p.id), page: `plugin:${p.id}`,
      removable: login, prefix: `${p.id}:`,
    });
  }
  return rows;
}

/** The account a chat belongs to (for /logout): its Telegram account, the chat's IRC
 * server, … */
export function accountOf(chat: string): AccountRow | undefined {
  const rows = accountRows();
  const net = chat.split(":")[0];
  if (isTg(net)) return rows.find((r) => r.kind === "tg" && r.net === net);
  if (net === "irc") return rows.find((r) => r.kind === "irc" && r.prefix !== null && chat.startsWith(r.prefix));
  return rows.find((r) => r.net === net);
}

/** The question, the same everywhere: what goes and what stays. */
export function removeQuestion(row: AccountRow): { title: string; text: string } {
  const title = row.who
    ? t("Remove the {network} account {who}?", { network: row.network, who: row.who })
    : t("Remove the {network} account?", { network: row.network });
  if (row.kind === "irc") {
    return { title, text: t("MultiZilla disconnects from this server and forgets its channels and messages on this computer. Your other IRC servers reconnect.") };
  }
  return { title, text: t("MultiZilla logs this account out and forgets its session, chats and settings on this computer. The account itself stays on {network}.", { network: row.network }) };
}

/** Removes an account: logged out, forgotten, its tabs closed. True when it is gone. */
export async function removeAccount(row: AccountRow): Promise<boolean> {
  if (store.demo) {
    store.flash(t("Removing an account is not possible in demo mode."));
    return false;
  }
  const name = row.who ? `${row.network} ${row.who}` : row.network;
  try {
    if (row.kind === "tg") {
      const accounts = ((store.config.accounts as string[] | undefined) ?? [""]).filter((a) => a !== row.id);
      const wasFirst = String(store.config.account ?? "") === row.id;
      const loggedOut = await api.tgRemoveAccount(row.id);
      store.config.accounts = accounts;
      const labels = { ...((store.config.account_labels as Record<string, string> | undefined) ?? {}) };
      delete labels[row.id];
      store.config.account_labels = labels;
      const nets = { ...((store.config.tg_nets as Record<string, string> | undefined) ?? {}) };
      delete nets[row.id];
      store.identity[row.net] = null;
      if (wasFirst) {
        // the next account becomes the first one ("tg"); its chats come back under "tg:"
        const next = accounts[0];
        if (next !== undefined && nets[next]) {
          store.identity[nets[next]] = null;
          store.dropChats(`${nets[next]}:`);
          delete nets[next];
        }
        store.config.account = next ?? "";
        if (!accounts.length) store.networks = store.networks.filter((n) => n !== "tg");
      }
      store.config.tg_nets = nets;
      if (!loggedOut) store.info(t("{account} is removed here, but logging out at Telegram didn't work (offline?). End that session in Telegram › Settings › Devices.", { account: name }), "error");
    } else if (row.kind === "dc" && row.id === "dc") {
      await api.dcLogout();
      store.identity.dc = null;
      store.networks = store.networks.filter((n) => n !== "dc");
    } else if (row.kind === "dc") {
      // one more Discord account: gone altogether, as one more account of a plugin
      await api.pluginRemoveAccount(row.id);
      store.identity[row.id] = null;
      await store.reloadPlugins();
    } else if (row.kind === "irc") {
      await api.ircRemoveServer(row.id);
      const left = ((store.config.irc_servers as Record<string, unknown>[] | undefined) ?? [])
        .filter((s) => ircId(String(s.name ?? ""), String(s.host ?? "")) !== row.id);
      store.config.irc_servers = left;
      if (!left.length) store.networks = store.networks.filter((n) => n !== "irc");
    } else {
      await api.pluginRemoveAccount(row.id);
      store.identity[row.id] = null;
      await store.reloadPlugins();
    }
    if (row.prefix) store.dropChats(row.prefix);
    store.flash(t("Removed: {account}", { account: name }));
    return true;
  } catch (e) {
    store.error(String(e));
    return false;
  }
}
