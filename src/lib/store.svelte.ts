// Everything the windows show, in one place: chats, tabs, messages, connections.
// Rust sends events (chats, message, …); the components read this state and call the
// actions below.
import { fileArrived } from "./media";
import { api, fileNet, isDc, isTg, isTgFile, netName, netOfKey, on, type CallInfo, type PluginInfo, type PluginLoginStep, type PluginRooms, type Theme, type UpdateInfo, type AuthEvent, type Chat, type ChatInfo, type Config, type CrashReport, type Identity, type Media, type Member, type Message, type NetId } from "./api";
import { setLanguage, t } from "./i18n.svelte";
import { errText, notInDemo } from "./actions";
import { stalkRegex } from "./cmdparse";
import { mergeNewest, olderOnly } from "./catchup";
import { loadSmileys, textHearts } from "./emoticons";
import { matchContacts, type Contact } from "./contacts";
import { bump, frequent, pruned, type Use } from "./frequent";
import { isRare, type RareRule } from "./chatlist";
import { keepChannel, type IrcServerConfig } from "./ircnetworks";
import { hostMatches, parseIrcLink, type IrcLink } from "./irclink";
import * as demo from "./demo";
import { needsAccount, pending, pluginsConfig } from "./newplugins";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { openUrl } from "@tauri-apps/plugin-opener";

/** where new versions are (when GitHub doesn't give the release's own page) */
export const RELEASES = "https://github.com/Smile4ever/MultiZilla/releases";
export const HOME = "home"; // the first tab: MultiZilla itself (both accounts, info lines)
/** A tab with a view of its own instead of a conversation: the friends map. */
export const MAP = "view:map";
/** Preferences: a tab of its own, so a question (AskBar) and the chats stay in reach. */
export const PREFS = "view:prefs";
/** A real conversation (not MultiZilla's own tab, not a view such as the map). */
export const isChat = (key: string) => key !== HOME && !key.startsWith("view:");

type Panel = null | "wizard" | "open" | "about" | "addaccount" | "search" | "shared" | "picker" | "topics"
  | "stories" | "manage" | "contacts" | "scheduled" | "whois" | "newgroup" | "forward" | "addaccount" | "rooms" | "choose" | "members";

/** A question in the window itself (never a window on top): text, and what "yes" does. */
/** A question with several answers, in a small window ("which room do you mean?"). */
export interface Choice { title: string; text: string; options: { text: string; sub?: string; run: () => void }[] }

/** A message above the input line: an error stays until closed, the rest goes by itself. */
export interface Notice { id: number; text: string; kind: "info" | "error" }
export interface Ask { text: string; ok: string; run: () => void; danger?: boolean; alt?: { text: string; run: () => void } }

/** What the viewer shows: the photos and videos of a chat, and which one. */
export interface Viewing { items: { media: Media; msg: Message }[]; index: number }

/** The mini player: the voice message or song that plays. */
export interface Playing {
  key: string; title: string; src: string; playing: boolean; pos: number; dur: number;
  /** for Windows' media controls (and the media keys): artist, album (the chat), cover */
  artist?: string; album?: string; art?: string | null;
}

class Store {
  config = $state<Config>({});
  isNew = $state(false);
  settingsDir = $state("");
  version = $state("");
  buildTime = $state("");
  engine = $state("");
  servoPossible = $state(false);
  windows = $state(false);
  mobile = $state(false);
  /** an irc:// link to a server you don't have yet: Add an account opens with it filled in */
  ircLink = $state<IrcLink | null>(null);
  networks = $state<NetId[]>([]);
  identity = $state<Record<NetId, Identity | null>>({ tg: null, dc: null, irc: null });
  netState = $state<Record<NetId, { text: string; vars?: Record<string, string | number>; connected: boolean }>>({
    tg: { text: "", connected: false },
    dc: { text: "", connected: false },
    irc: { text: "", connected: false },
  });
  ready = $state<Record<NetId, boolean>>({ tg: false, dc: false, irc: false });
  /** the plugins found at the start (each one a network of its own), IRC included */
  plugins = $state<PluginInfo[]>([]);
  /** the plugins for Preferences › Plugins and the status bar: programs of their own and
   *  built-in ones with a login there (Matrix); not IRC and not Discord (a program of
   *  MultiZilla's own), which have their own places */
  /** The networks that are plugins of their own beyond Telegram, Discord and IRC (Matrix, …). */
  get extraPlugins(): PluginInfo[] {
    return this.plugins.filter((p) => p.type !== "feature" && !isDc(p.id) && (!p.builtin || p.settings.length > 0));
  }
  /** The plugin of a network; for one more account ("matrix-2") the plugin it is one of. */
  basePlugin(net: NetId): PluginInfo | undefined {
    const p = this.pluginOf(net);
    return p?.account_of ? (this.plugins.find((x) => x.id === p.account_of) ?? p) : p;
  }
  /** A network's plugin: its own, or for "tg-2" the plugin with a network per account ("tg"). */
  private pluginOf(net: NetId): PluginInfo | undefined {
    const own = this.plugins.find((x) => x.id === net);
    if (own) return own;
    const m = /^(.+)-\d+$/.exec(net);
    return m ? this.plugins.find((x) => x.id === m[1] && x.multi_net) : undefined;
  }
  /** Whether a network's plugin says it can do this (plugin.json "can": "search", "away" …). */
  pluginCan(net: NetId, what: string): boolean {
    return !!this.pluginOf(net)?.can?.includes(what);
  }
  /** What a network's plugin.json says about its rooms ("rooms"), if anything. */
  roomsOf(net: NetId): PluginRooms | null {
    return this.basePlugin(net)?.rooms ?? null;
  }
  /** Plugins that add functionality instead of a network. */
  get featurePlugins(): PluginInfo[] {
    return this.plugins.filter((p) => p.type === "feature" && !p.account_of);
  }
  /** The feature plugin (switched on) that has this /command. */
  featureCommand(name: string): PluginInfo | undefined {
    return this.featurePlugins.find((p) => p.enabled && p.commands.some((c) => c.name === name));
  }
  /** themes from the themes folders (docs/themes.md); the built-in schemes are not in it */
  themes = $state<Theme[]>([]);
  themeProblems = $state<string[]>([]);
  themesFolder = $state("");
  /** a newer release on GitHub, once a check found one (About shows it) */
  update = $state<UpdateInfo | null>(null);
  auth = $state<AuthEvent | null>(null);
  authAdding = $state<AuthEvent | null>(null);

  chats = $state<Record<string, Chat>>({});
  /** how much you use each chat, for the most used ones in MultiZilla's tab (usage.json) */
  usage = $state<Record<string, Use>>({});
  tabs = $state<string[]>([HOME]);
  active = $state<string>(HOME);
  messages = $state<Record<string, Message[]>>({ [HOME]: [] });
  more = $state<Record<string, boolean>>({});
  loading = $state<Record<string, boolean>>({});
  typing = $state<Record<string, { name: string; until: number }>>({});
  drafts: Record<string, string> = {};
  /** where you left off: the first unread message per chat when you opened it */
  newFrom = $state<Record<string, string>>({});

  panel = $state<Panel>(null);
  /** the Add a network dialog opened for one kind (from the wizard, a link): "irc", "tg",
   *  "dc" or a plugin's id ("matrix", "signal") */
  addAccount = $state<NetId | null>(null);
  /** the latest step of a login a plugin leads (its QR code), per network */
  pluginLogin = $state<Record<NetId, PluginLoginStep | null>>({} as Record<NetId, PluginLoginStep | null>);
  prefsPage = $state<string>("general");
  /** on a narrow screen: Preferences shows its list of pages instead of one page */
  prefsMenu = $state(true);
  replyTo = $state<Message | null>(null);
  editing = $state<Message | null>(null);
  showArchived = $state(false);
  /** the folded "Rarely read" block of the chat list is open */
  showRare = $state(false);
  filter = $state("");
  /** a narrow screen (a phone): the chat list and the conversation each fill the screen */
  narrow = $state(false);
  /** no room for the member list beside the conversation: a narrow window, a phone on its
   *  side, an upright tablet */
  small = $state(false);
  /** on a narrow screen: the chat list is shown instead of the conversation */
  listOpen = $state(true);
  /** short messages above the input line (an error, something done), newest last */
  notices = $state<Notice[]>([]);
  private noticeId = 0;

  demo = $state(false);
  streamPort = $state<number | null>(null);
  /** Telegram folders, per Telegram network ("tg", "tg-2", …) */
  folders = $state<Partial<Record<NetId, { id: number; title: string }[]>>>({});
  /** sidebar filter: "all", "tg:<folder>" (or "tg-2:<folder>"), "dc:dm", "dc:g:<server>", "irc", "irc:s:<server name>" or "net:<plugin>" */
  folder = $state("all");
  facts = $state<Record<string, ChatInfo>>({});
  members = $state<Record<string, Member[]>>({});
  /** the member list beside a group's conversation (shown unless you turned it off) */
  showMembers = $state(true);
  progress = $state<Record<string, { done: number; size: number }>>({});
  viewer = $state<Viewing | null>(null);
  player = $state<Playing | null>(null);
  /** the call going on (the call bar), with when it connected and whether you're muted */
  call = $state<(CallInfo & { since: number | null; muted: boolean }) | null>(null);
  ask = $state<Ask | null>(null);
  choice = $state<Choice | null>(null);
  /** the tabs you looked at before this one (last = the one before), and after it when you went back */
  backStack = $state<string[]>([]);
  forwardStack = $state<string[]>([]);
  /** search panel: in one chat (key) or everywhere (null) */
  searchIn = $state<string | null>(null);
  /** the message panel extras: forward these, manage that chat, whois data */
  forwarding = $state<Message[]>([]);
  managing = $state<string | null>(null);
  whois = $state<Record<string, unknown> | null>(null);
  /** a message to jump to once the list shows it */
  highlight = $state<string | null>(null);
  /** languages Windows' spell checker has; empty: none (then the WebView checks spelling) */
  spellAvailable = $state<string[]>([]);
  /** recording a voice message (InputLine) */
  recording = $state(false);
  contacts = $state<Contact[]>([]);
  /** titles of tabs that are no chat of their own: forum topics, comment threads */
  threadTitles = $state<Record<string, string>>({});
  /** chat key → Google contact (address, birthday, work, e-mail in the header) */
  links = $state<Record<string, Contact>>({});
  /** per tab: when you last looked at it, and whether you did anything in it */
  private tabUse: Record<string, { seen: number; touched: boolean }> = {};
  /** per chat: the lines of the notification that shows now (a burst within a minute) */
  private notified: Record<string, { lines: string[]; at: number }> = {};
  /** Per chat: when the network last said it was read up to its newest message, and (where it
   *  says so) up to which id: a held notification for a message read elsewhere is dropped. */
  private readNews: Record<string, { at: number; upto?: string }> = {};
  private wasOnline: Record<string, boolean> = {};

  // ------------------------------------------------------------ start

  async init() {
    const s = await api.getState();
    this.config = s.config;
    this.isNew = s.is_new;
    this.networks = s.networks;
    this.identity = { tg: null, dc: null, irc: null, ...s.identity };
    this.setPlugins(s.plugins?.plugins ?? []);
    for (const problem of s.plugins?.problems ?? []) this.info(t("Plugin not loaded: {problem}", { problem }), "error");
    this.settingsDir = s.settings_dir;
    this.version = s.version;
    this.buildTime = s.build_time;
    this.engine = s.engine ?? "";
    this.servoPossible = Boolean(s.servo_possible);
    this.windows = Boolean(s.windows);
    this.mobile = Boolean(s.mobile);
    if (s.crash) this.crashed(s.crash);
    this.demo = s.demo;
    this.streamPort = s.stream_port;
    this.showMembers = s.config.show_members !== false;
    // waited for: the panels only show once started, so never in English first
    await setLanguage(s.language_arg ?? s.config.language ?? "en");
    if ((s.config.emoticons ?? "emesene") === "emesene") loadSmileys();
    api.spellLanguages().then((l) => (this.spellAvailable = l ?? [])).catch(() => {});
    void this.loadThemes();
    api.storeGet<Contact[]>("contacts").then((c) => { if (Array.isArray(c)) this.contacts = c; }).catch(() => {});
    api.storeGet<Record<string, number>>("sent").then((m) => {
      if (!m || typeof m !== "object") return;
      this.sentKept = { ...m, ...this.sentKept };
      for (const c of Object.values(this.chats)) c.sent = Math.max(c.sent ?? 0, this.sentKept[c.key] ?? 0);
    }).catch(() => {});
    api.storeGet<Record<string, Use>>("usage").then((u) => {
      if (u && typeof u === "object") this.usage = { ...u, ...this.usage };
    }).catch(() => {});
    // "Rarely read" counts from the first start that keeps track, not from before
    if (!this.demo && !s.config.rare_since) void this.setConfig({ rare_since: Date.now() });
    for (const c of s.chats) this.chats[c.key] = this.named(c);
    // listen first, so no login step or status from the networks gets lost
    await this.listen().catch((e) => console.error(e));
    this.applyLook();
    if (this.notifyOn()) void this.askNotifyPermission();
    for (const key of (this.config.pinned_tabs as string[]) ?? []) if (typeof key === "string") this.tabs.push(key);
    if (this.demo) {
      for (const c of demo.CHATS) this.chats[c.key] = c;
      // every network of the demo "connected", Matrix too when its plugin isn't there
      if (!this.plugins.some((p) => p.id === "matrix")) netName.matrix = "Matrix";
      const me = (username: string) => ({ name: "Me", username, phone: null, email: null, id: "0" });
      this.identity = { ...this.identity, tg: me("me"), dc: me("me"), irc: me("Me"), matrix: me("@me:matrix.org") };
      for (const net of ["tg", "dc", "irc", "matrix"]) {
        this.ready[net] = true;
        this.netState[net] = { text: "connected", connected: true };
      }
      this.info(t("Demo mode: made-up chats, nothing is sent anywhere."));
    } else if (this.isNew) {
      this.panel = "wizard";
    } else {
      // not awaited: a network that hangs or fails must never block the window
      api.startNetworks().catch((e) => this.error(String(e)));
      this.askNewPlugins();
      // started from an irc:// link
      api.takeLink().then((l) => { if (l) void this.openLink(l); }).catch((e) => console.warn("link:", e));
      // a newer release? Once a day, never in the way of the start
      setTimeout(() => void this.checkUpdate(false), 15_000);
      setInterval(() => void this.checkUpdate(false), 6 * 3600_000);
    }
    setInterval(() => this.expireTyping(), 1000);
    setInterval(() => this.closeIdleTabs(), 60_000);
  }

  private async listen() {
    await on<{ net: NetId; chats: Chat[] }>("chats", ({ chats }) => {
      for (const c of chats) {
        const before = this.wasOnline[c.key];
        this.wasOnline[c.key] = c.online;
        if (before === false && c.online) this.cameOnline(c);
        this.chats[c.key] = this.named(c);
      }
    });
    await on<{ net: NetId; folders: { id: number; title: string }[] }>("folders", ({ net, folders }) => {
      this.folders[net] = folders;
    });
    await on<{ id: string; done: number; size: number }>("file-progress", (p) => {
      this.progress[p.id] = { done: p.done, size: p.size };
    });
    // MultiZilla shows again (restored, back from the tray): what came in meanwhile at the
    // bottom of the open chat has now been seen
    document.addEventListener("visibilitychange", () => this.readIfSeen(this.active));
    window.addEventListener("focus", () => this.readIfSeen(this.active));
    // a notification was clicked: that chat
    await on<{ chat: string }>("open-chat", ({ chat }) => {
      if (chat) this.addTab(chat);
    });
    await on<{ action: string }>("tray", ({ action }) => {
      if (action === "next") this.nextUnread();
      if (action === "notify") this.setConfig({ notify: !this.notifyOn() });
    });
    // a group or channel that was deleted, or that you left or were removed from
    await on<{ chat: string }>("chat-gone", ({ chat }) => {
      const title = this.chats[chat]?.title;
      for (const key of this.tabs.filter((k) => k === chat || k.startsWith(chat + "~"))) {
        this.closeTab(key, true);
      }
      delete this.chats[chat];
      if (title) this.info(t("{chat} is gone: deleted, or you are no longer in it.", { chat: title }));
    });
    // a network starts over (another account, logged out); with a prefix only part of it
    // (an IRC server that was removed)
    await on<{ net: NetId; prefix?: string | null }>("chats-reset", ({ net, prefix }) => {
      if (prefix) {
        this.dropChats(prefix);
        return;
      }
      for (const k of Object.keys(this.chats)) if (this.chats[k].net === net) delete this.chats[k];
      this.ready[net] = false;
    });
    await on<{ net: NetId; text: string; vars?: Record<string, string | number>; connected: boolean }>("net-state", (s) => {
      const before = this.netState[s.net] ?? { text: "", connected: false };
      this.netState[s.net] = { text: s.text, vars: s.vars ?? undefined, connected: s.connected };
      const plugin = this.plugins.find((p) => p.id === s.net);
      if (plugin) Object.assign(plugin, { text: s.text, connected: s.connected, running: s.text !== "not connected" || s.connected });
      if (s.connected && !this.ready[s.net]) {
        this.ready[s.net] = true;
        if (isTg(s.net) && this.contacts.length) setTimeout(() => this.linkContacts(), 3000);
      }
      if (!s.connected && s.text === "not connected") this.ready[s.net] = false;
      // Discord sends nothing of what came while it wasn't connected: the open chats fetch
      // their newest messages again (also the ones that couldn't load before it was ready)
      if (s.connected && !before.connected && isDc(s.net) && !this.demo) void this.catchUp(s.net);
      if (before.text !== s.text && s.text) this.info(`${netName[s.net]}: ${t(s.text, s.vars ?? undefined)}`);
    });
    await on<{ net: NetId; identity: Identity }>("me", ({ net, identity }) => {
      this.identity[net] = identity;
      for (const c of Object.values(this.chats)) if (c.net === net) this.named(c);
    });
    await on<AuthEvent>("tg-auth", (a) => {
      if (a.adding) this.authAdding = a;
      else {
        this.auth = a;
        if (a.step !== "ready" && a.step !== "closed") {
          // logging in happens on the Telegram page of Preferences
          this.openPrefs("tg");
        }
      }
    });
    // another Telegram account is logged in: it connects next to the others, as its own network
    await on<{ account: string; label: string; net: NetId }>("tg-added", ({ account, label, net }) => {
      this.authAdding = { step: "ready", info: account, phone: label, error: "", adding: true };
      const accounts = [...((this.config.accounts as string[]) ?? [""]), account];
      this.config.accounts = accounts;
      this.config.account_labels = { ...(this.config.account_labels ?? {}), [account]: label };
      if (net && net !== "tg") this.config.tg_nets = { ...((this.config.tg_nets as Record<string, string>) ?? {}), [account]: net };
    });
    // IRC: what the server says (message of the day aside), errors
    // a plugin's line: "IRC: …" (as the log keeps it), labelled with the plugin and its version
    await on<{ id?: string; name: string; text: string; vars?: Record<string, string | number> | null }>("irc-info", ({ id, name, text, vars }) =>
      this.info(`${name}: ${t(text, vars ?? undefined)}`, "info", undefined, id ?? undefined));
    // MultiZilla started again with an irc:// link
    await on<string>("open-link", (url) => void this.openLink(url));
    // a login the plugin leads (Signal's QR code): Add an account shows it; when nobody is
    // looking there, MultiZilla's tab says where to go
    await on<PluginLoginStep & { net: NetId }>("plugin-login", ({ net, ...step }) => {
      const before = this.pluginLogin[net];
      this.pluginLogin[net] = step.done ? null : step;
      const watching = this.panel === "addaccount" || (this.active === PREFS && this.prefsPage === `plugin:${net}`);
      if (step.qr && !before?.qr && !watching) {
        this.info(t("{name}: waiting for you to log in. Open MultiZilla › Add an account… and choose {name}.", { name: netName[net] }));
      }
    });
    // feature plugins: a line in a chat for you only, and notifications
    await on<{ chat: string; name: string; text: string }>("plugin-info", ({ chat, name, text }) => this.chatInfo(chat, `${name}: ${text}`));
    await on<{ name: string; title: string; body: string; chat: string | null }>("plugin-notify", ({ name, title, body, chat }) => {
      void this.notify(title || name, body, chat ?? "");
    });
    await on<Record<string, never>>("dc-unauthorized", () => {
      this.info(t("Discord ended the session. Log in again via MultiZilla › Accounts…."), "error");
    });
    await on<{ msg: Message }>("message", ({ msg }) => this.onMessage(msg));
    await on<{ msg: Message }>("message-edit", ({ msg }) => this.replace(msg));
    await on<{ chat: string; old: string; msg: Message }>("message-id", ({ chat, old, msg }) => {
      const list = this.messages[chat];
      if (!list) return;
      const i = list.findIndex((m) => m.id === old);
      if (i >= 0) list[i] = msg;
      else this.replace(msg);
    });
    await on<{ chat: string; ids: string[] }>("message-delete", ({ chat, ids }) => {
      const list = this.messages[chat];
      if (!list) return;
      const gone = new Set(ids);
      if (this.config.keep_deleted) {
        for (const m of list) if (gone.has(m.id)) m.deleted = true;
      } else {
        this.messages[chat] = list.filter((m) => !gone.has(m.id));
      }
    });
    await on<{ chat: string; id: string; emoji: string; delta: number; mine: boolean }>("reaction", (r) => {
      const m = this.messages[r.chat]?.find((x) => x.id === r.id);
      if (!m) return;
      const same = (e: string) => e.replace(/️/g, "") === r.emoji.replace(/️/g, "");
      const x = m.reactions.find((y) => same(y.emoji));
      if (x) {
        x.count += r.delta;
        if (r.mine) x.mine = r.delta > 0;
        if (x.count <= 0) m.reactions = m.reactions.filter((y) => y !== x);
      } else if (r.delta > 0) {
        m.reactions.push({ emoji: r.emoji, count: 1, mine: r.mine });
      }
    });
    await on<CallInfo>("call", (c) => this.onCall(c));
    await on<{ chat: string; name: string; typing: boolean }>("typing", ({ chat, name, typing }) => {
      if (typing) this.typing[chat] = { name, until: Date.now() + 6000 };
      else delete this.typing[chat];
    });
    await on<{ chat: string; unread: number; upto?: string }>("read", ({ chat, unread, upto }) => {
      if (this.chats[chat]) this.chats[chat].unread = unread;
      if (unread === 0 || upto) this.readNews[chat] = { at: unread === 0 ? Date.now() : (this.readNews[chat]?.at ?? 0), upto };
      // read (here or on another device): its notification is old news
      if (unread === 0 && this.notified[chat]) {
        delete this.notified[chat];
        api.withdrawNotify(chat).catch((e) => console.warn("withdraw notification", e));
      }
      // the network counted a message we already see (it came in just before our "read")
      if (unread > 0) this.readIfSeen(chat);
    });
    await on<{ chat: string; upto: string }>("read-out", ({ chat, upto }) => {
      for (const m of this.messages[chat] ?? []) if (m.out && BigInt(m.id) <= BigInt(upto)) m.read = true;
    });
    await on<{ id: string; path: string }>("file", ({ id, path }) => {
      for (const list of Object.values(this.messages)) for (const m of list) fileArrived(m.media, id, path);
    });
  }

  /** The chat with yourself is "Saved Messages", as in Telegram, not your own name. */
  private named(c: Chat): Chat {
    const me = this.identity[c.net]?.id;
    if (me && c.kind === "private" && c.user_id === me) c.title = t("Saved Messages");
    c.sent = Math.max(c.sent ?? 0, this.sentKept[c.key] ?? 0);
    return c;
  }

  // When you last sent something in each chat, kept between sessions (sent.json): the
  // networks don't all know it after a restart (Discord, IRC), and friends are sorted on it.
  private sentKept: Record<string, number> = {};
  private sentTimer: ReturnType<typeof setTimeout> | null = null;
  private keepSent(key: string, date: number) {
    if ((this.sentKept[key] ?? 0) >= date) return;
    this.sentKept[key] = date;
    if (this.sentTimer || this.demo) return;
    this.sentTimer = setTimeout(() => {
      this.sentTimer = null;
      api.storeSet("sent", this.sentKept).catch((e) => console.warn("sent", e));
    }, 5000);
  }

  // You used a chat (opened it, sent something): it counts towards the most used ones.
  private usageTimer: ReturnType<typeof setTimeout> | null = null;
  private used(key: string) {
    const base = key.split("~")[0];
    if (!isChat(base)) return;
    this.usage[base] = bump(this.usage[base], Date.now());
    if (this.usageTimer || this.demo) return;
    this.usageTimer = setTimeout(() => {
      this.usageTimer = null;
      this.usage = pruned(this.usage, Date.now());
      api.storeSet("usage", $state.snapshot(this.usage)).catch((e) => console.warn("usage", e));
    }, 5000);
  }

  /** The chats you use most, for MultiZilla's own tab. */
  /** What "rarely read" means now (Preferences › Chat list: after how many days). */
  rareRule(): RareRule {
    return {
      days: Number(this.config.rare_days ?? 28),
      // the demo has no history: its chats would all be rare
      since: this.demo ? Date.now() : Number(this.config.rare_since ?? Date.now()),
      now: Date.now(),
      usage: this.usage,
      open: new Set(this.tabs),
    };
  }

  isRare(c: Chat, rule = this.rareRule()): boolean {
    return isRare(c, rule);
  }

  /** Discord servers whose channels are unfolded in the chat list (folded by default). */
  openServers(): string[] {
    return (this.config.open_servers as string[] | undefined) ?? [];
  }

  toggleServer(id: string) {
    const open = this.openServers();
    void this.setConfig({ open_servers: open.includes(id) ? open.filter((x) => x !== id) : [...open, id] });
  }

  /** Many chats read at once (a whole server, the rarely read ones): one after the other,
   *  a little apart, so that Discord doesn't refuse for going too fast. A chat that isn't
   *  open is read up to its newest message by its plugin. */
  async markAllRead(keys: string[]) {
    const todo = keys.filter((k) => this.chats[k] && (this.chats[k].unread > 0 || this.chats[k].mentions > 0));
    if (!todo.length) { this.flash(t("Nothing unread there.")); return; }
    this.flash(t("Marking {n} chats as read…", { n: todo.length }));
    let failed = 0;
    for (const k of todo) {
      const c = this.chats[k];
      if (!c) continue;
      if (this.messages[k]?.length) this.markRead(k);
      else if (this.demo) { c.unread = 0; c.mentions = 0; }
      else {
        try {
          await api.markRead(k, []);
          c.unread = 0;
          c.mentions = 0;
        } catch {
          failed += 1;
        }
      }
      if (!this.demo) await new Promise((r) => setTimeout(r, isDc(c.net) ? 400 : 100));
    }
    if (failed) this.error(t("{n} chats could not be marked as read.", { n: failed }));
    else this.flash(t("{n} chats marked as read.", { n: todo.length }));
  }

  /** Many chats muted (or unmuted, 0) at once, as markAllRead: one after the other. */
  async muteAll(keys: string[], seconds: number) {
    const todo = keys.filter((k) => this.chats[k] && this.chats[k].muted !== seconds > 0);
    if (!todo.length) return;
    this.flash(seconds ? t("Muting {n} chats…", { n: todo.length }) : t("Unmuting {n} chats…", { n: todo.length }));
    const errors: string[] = [];
    for (const k of todo) {
      if (this.demo) { this.chats[k].muted = seconds > 0; continue; }
      try {
        await api.setMuted(k, seconds);
      } catch (e) {
        errors.push(`${this.chats[k]?.title ?? k}: ${errText(e)}`);
      }
      await new Promise((r) => setTimeout(r, isDc(this.chats[k]?.net) ? 400 : 100));
    }
    if (errors.length) this.error(t("{n} chats could not be changed: {errors}", { n: errors.length, errors: errors.slice(0, 3).join("; ") }));
    else this.flash(seconds ? t("{n} chats muted.", { n: todo.length }) : t("{n} chats unmuted.", { n: todo.length }));
  }

  frequentChats(n: number): Chat[] {
    return frequent(Object.values(this.chats), this.usage, n, Date.now());
  }

  /** Takes a chat out of the most used ones (until you use it again). */
  forgetUsage(key: string) {
    this.usage[key] = { score: 0, at: Date.now(), hidden: true };
    if (!this.demo) api.storeSet("usage", $state.snapshot(this.usage)).catch((e) => this.error(String(e)));
  }

  // ------------------------------------------------------------ messages

  private onMessage(msg: Message) {
    if (!msg.out && msg.kind === "msg" && this.stalkHit(msg.text)) {
      msg.mentioned = true;
      // a keyword counts as a mention: the tab turns red
      const c = this.chats[msg.chat];
      if (c && msg.chat !== this.active) c.mentions += 1;
    }
    const list = this.messages[msg.chat];
    if (list && !list.some((m) => m.id === msg.id)) list.push(msg);
    if (msg.thread) {
      const tl = this.messages[msg.thread];
      if (tl && !tl.some((m) => m.id === msg.id)) tl.push({ ...msg, chat: msg.thread });
    }
    this.maybeNotify(msg);
    delete this.typing[msg.chat];
    const chat = this.chats[msg.chat];
    if (chat) {
      chat.rank = msg.date;
      if (msg.out) {
        chat.sent = Math.max(chat.sent ?? 0, msg.date);
        this.keepSent(msg.chat, msg.date);
        this.used(msg.chat);
      }
      chat.last_text = msg.text || msg.media[0]?.kind || "";
    }
    // the open chat: read right away while you see its newest messages
    if (!msg.out) this.readIfSeen(msg.chat);
    // a new private chat opens in a tab by itself (preference)
    if (!list && !msg.out && chat?.kind === "private" && this.config.auto_open_private) this.addTab(msg.chat, false);
  }

  private replace(msg: Message) {
    for (const key of [msg.chat, msg.thread]) {
      const list = key ? this.messages[key] : null;
      if (!list) continue;
      const i = list.findIndex((m) => m.id === msg.id);
      if (i >= 0) {
        if (list[i].pinned !== msg.pinned) this.pinChanged(msg, msg.pinned);
        list[i] = { ...msg, chat: key!, mentioned: msg.mentioned || list[i].mentioned };
      }
    }
    // not loaded here, but the header shows it as pinned: it no longer is
    if (!msg.pinned && this.facts[msg.chat.split("~")[0]]?.pinned?.id === msg.id) this.pinChanged(msg, false);
  }

  /** A message was pinned or unpinned (by you or someone else, on any network): the pinned
   *  message above the chat follows. Pinned: it is the newest pin, so the header shows it.
   *  Unpinned while the header shows it: the network says which pin is left, if any. */
  private pinChanged(msg: Message, pinned: boolean) {
    const base = msg.chat.split("~")[0];
    const f = this.facts[base];
    if (!f) return;
    if (pinned) f.pinned = { ...msg, pinned: true };
    else if (f.pinned?.id === msg.id) {
      f.pinned = null;
      void this.loadInfo(base);
    }
  }

  // ------------------------------------------------------------ notifications

  notifyOn(): boolean {
    return this.config.notify !== false;
  }

  /** Android (13 and up) drops every notification without a word until the user allows
   *  them: ask at the start and when notifications are switched on. Desktops need nothing. */
  async askNotifyPermission() {
    if (!this.mobile) return;
    try {
      if (await isPermissionGranted()) return;
      if ((await requestPermission()) !== "granted") {
        this.info(t("Android doesn't let MultiZilla show notifications. Allow them in Android's settings: Apps › MultiZilla › Notifications."), "error");
      }
    } catch (e) {
      this.info(t("Couldn't ask Android for permission to show notifications: {error}", { error: errText(e) }), "error");
    }
  }

  /** Group or channel: a notification for every message ("all") or only when you are
   * mentioned. Preferences set it for all of them; a chat can differ (right-click). */
  groupNotify(key: string): "all" | "mentions" {
    const own = (this.config.notify_chat as Record<string, string> | undefined)?.[key];
    if (own === "all" || own === "mentions") return own;
    return this.config.notify_groups === "all" ? "all" : "mentions";
  }

  /** One chat's choice; the same as the general one means: no exception. */
  setGroupNotify(key: string, value: "all" | "mentions") {
    const map = { ...((this.config.notify_chat as Record<string, string> | undefined) ?? {}) };
    if (value === (this.config.notify_groups === "all" ? "all" : "mentions")) delete map[key];
    else map[key] = value;
    this.setConfig({ notify_chat: map });
  }

  stalkHit(text: string): boolean {
    const r = stalkRegex((this.config.stalk_words as string[]) ?? []);
    return !!r && r.test(text ?? "");
  }

  /** A notification for private messages and mentions (and keywords), bundled per chat. */
  private async maybeNotify(msg: Message) {
    // read: someone else's message the network says you already read (on another device)
    if (msg.out || msg.read || !this.notifyOn() || msg.kind !== "msg") return;
    // An older message (the network catching up after a start or a reconnect): the network may
    // say just after it that you read it elsewhere meanwhile, so wait for that first.
    if (msg.date && msg.date < Date.now() / 1000 - 60) {
      const came = Date.now();
      await new Promise((r) => setTimeout(r, 4000));
      if (this.readSince(msg, came)) return;
    }
    const chat = this.chats[msg.chat];
    if (!chat || chat.archived) return;
    const private_ = chat.kind === "private" || chat.kind === "bot";
    const every = private_ || this.groupNotify(chat.key) === "all";
    if (!(msg.mentioned || (every && !chat.muted))) return;
    if (document.hasFocus() && this.active === msg.chat) return;
    // A burst from one chat is one notification with the messages in it, which replaces the
    // one before (Windows and MultiZilla's own; elsewhere a new one with all of them).
    const now = Date.now();
    const prev = this.notified[msg.chat];
    const text = (msg.text || t(msg.media[0]?.kind ?? "")).replace(/\s+/g, " ").slice(0, 160);
    const line = private_ ? text : `${msg.sender}: ${text}`;
    const lines = [...(prev && now - prev.at < 60_000 ? prev.lines : []), line].slice(-4);
    this.notified[msg.chat] = { lines, at: now };
    // the photo: in a private chat the person's own, in a group the group's
    await this.notify(chat.title, lines.join("\n"), msg.chat, chat.photo);
  }

  /** Whether the network said `msg` was read: up to its id, or the whole chat after `since`. */
  private readSince(msg: Message, since: number): boolean {
    const r = this.readNews[msg.chat];
    if (!r) return false;
    if (r.at >= since) return true;
    try {
      return !!r.upto && BigInt(msg.id) <= BigInt(r.upto);
    } catch {
      return false;
    }
  }

  async notify(title: string, body: string, chat = "", icon: string | null = null) {
    const own = (this.config.notify_style ?? "own") === "own";
    try {
      await api.notify({ chat, title, body: body.slice(0, 400), icon }, own);
      return;
    } catch (e) {
      console.warn("notify", e);
    }
    try {
      let ok = await isPermissionGranted();
      if (!ok) ok = (await requestPermission()) === "granted";
      if (ok) sendNotification({ title, body: body.slice(0, 240) });
    } catch {
      /* notifications not available */
    }
  }

  /** A plugin's call changed: the call bar follows it; a call coming in is notified. */
  private onCall(c: CallInfo) {
    const same = this.call && this.call.call === c.call;
    const since = c.state === "connected" ? (same && this.call!.since) || Date.now() : same ? this.call!.since : null;
    this.call = { ...c, since, muted: same ? this.call!.muted : false };
    if (c.state === "incoming") void this.notify(t("{name} is calling", { name: c.name || this.title(c.chat) }), netName[c.net], c.chat);
    if (c.state === "ended") {
      // the bar says why for a moment, then goes
      setTimeout(() => {
        if (this.call?.call === c.call && this.call.state === "ended") this.call = null;
      }, 6000);
    }
  }

  /** The call bar's buttons: answer (`video: false` answers a video call with sound only),
   *  hang up (or decline), mute, camera on or off. */
  async callDo(op: "call_accept" | "call_hangup" | "call_mute" | "call_video", opts: { video?: boolean } = {}) {
    const c = this.call;
    if (!c) return;
    if (c.state === "ended") {
      this.call = null;
      return;
    }
    const muted = op === "call_mute" ? !c.muted : c.muted;
    const camera = op === "call_video" ? !c.camera : c.camera;
    const args: Record<string, unknown> = { call: c.call, mute: muted, on: camera };
    if (opts.video !== undefined) args.video = opts.video;
    if (await this.done(op, c.chat, args, c.net)) {
      if (this.call?.call === c.call) {
        this.call.muted = muted;
        this.call.camera = camera;
      }
    }
  }

  /** Chats to notify about when they come online. Older configs can hold `{}` here
   *  (the old default), which counts as an empty list. */
  notifyOnline(): string[] {
    const list = this.config.notify_online;
    return Array.isArray(list) ? (list as string[]) : [];
  }

  private cameOnline(c: Chat) {
    if (!this.notifyOnline().includes(c.key)) return;
    this.info(t("{name} is online now.", { name: c.title }));
    this.notify(c.title, t("{name} is online now.", { name: c.title }), c.key, c.photo);
  }

  /** Unread chats for the tray icon (muted and archived ones don't count). */
  unreadCount(): number {
    return Object.values(this.chats).filter((c) => c.unread > 0 && !c.muted && !c.archived).length;
  }

  /** The crash before this start, in MultiZilla's own tab: what, when, and Rust's last words. */
  crashed(c: CrashReport) {
    const vars = { when: c.when, what: c.what, n: c.crashes };
    this.info(c.restarted
      ? t("MultiZilla stopped unexpectedly at {when} ({what}) and was started again.", vars)
      : t("MultiZilla stopped unexpectedly at {when} ({what}), {n} times within 10 minutes, and was not started again.", vars), "error");
    const last = c.stderr.find((l) => /panicked|overflowed|abort/i.test(l)) ?? c.stderr.at(-1);
    if (last) this.info(t("Its last message: {text}", { text: last }));
    this.info(t("Details: Help › Open log file, and crash-stderr.log in the settings folder."));
  }

  /** A line in a chat that only you see (a feature plugin's answer); MultiZilla's tab when
   *  that chat isn't open. */
  chatInfo(chat: string, text: string) {
    if (!this.messages[chat] || chat === HOME) return this.info(text);
    this.messages[chat].push({
      chat, id: `i${Date.now()}${Math.random()}`, date: Math.floor(Date.now() / 1000), sender_id: null,
      sender: "===", out: false, kind: "info", html: "", text, media: [], reply: null, reactions: [], edited: false,
      pinned: false, mentioned: false, forwarded: null, read: false, album: null, poll: null, buttons: [],
      comments: null, scheduled: null, thread: null,
    });
  }

  /** A line in MultiZilla's own tab; `source`: the plugin it comes from (its label). */
  info(text: string, kind: "info" | "error" = "info", links?: Message["links"], source?: string) {
    this.messages[HOME].push({
      chat: HOME, id: `i${Date.now()}${Math.random()}`, date: Math.floor(Date.now() / 1000), sender_id: null,
      sender: "===", out: false, kind, links, source, html: "", text, media: [], reply: null, reactions: [], edited: false,
      pinned: false, mentioned: false, forwarded: null, read: false, album: null, poll: null, buttons: [],
      comments: null, scheduled: null, thread: null,
    });
    // the log holds what MultiZilla's tab says (not in demo mode: those lines are made up)
    if (!this.demo) api.uiLog(kind === "error", text).catch((e) => console.warn("log:", e));
    // an error is said where you are, above the input line; MultiZilla's tab keeps it
    if (kind === "error") this.flash(text, "error");
  }

  /** Looks on GitHub for a newer release. By itself (manual false): at most once a day,
   *  unless switched off in Preferences, quiet when it fails, and a found version is said
   *  once. From About (manual true): always, with the outcome either way. */
  async checkUpdate(manual: boolean): Promise<UpdateInfo | null> {
    if (!manual) {
      if (this.config.update_check === false) return null;
      const last = Number(this.config.update_checked ?? 0);
      if (Date.now() - last < 20 * 3600_000) return null;
    }
    let u: UpdateInfo;
    try {
      u = await api.checkUpdate();
    } catch (e) {
      if (manual) this.error(t("Checking for a new version failed: {error}", { error: errText(e) }));
      return null;
    }
    const seen: Config = { update_checked: Date.now() };
    this.update = u.newer ? u : null;
    if (u.newer && u.latest && (manual || this.config.update_notified !== u.latest)) {
      const text = t("MultiZilla {version} is out (you have {current}).", { version: u.latest, current: u.current });
      this.info(text, "info", [{ text: `${text} ` }, { text: t("Download it from GitHub"), url: u.url ?? RELEASES }]);
      this.flash(text);
      seen.update_notified = u.latest;
    } else if (manual) {
      this.flash(t("MultiZilla {current} is the newest version.", { current: u.current }));
    }
    await this.setConfig(seen);
    return u;
  }

  /** A message above the input line, where you look: info goes after 6 seconds, an error
   *  stays until you close it. At most three; the same text again replaces the older one. */
  flash(text: string, kind: "info" | "error" = "info") {
    const id = ++this.noticeId;
    this.notices = [...this.notices.filter((n) => n.text !== text), { id, text, kind }].slice(-3);
    if (kind === "info") setTimeout(() => this.dismiss(id), 6000);
  }

  dismiss(id: number) {
    this.notices = this.notices.filter((n) => n.id !== id);
  }

  private expireTyping() {
    const now = Date.now();
    for (const [k, v] of Object.entries(this.typing)) if (v.until < now) delete this.typing[k];
  }

  // ------------------------------------------------------------ tabs

  /** You did something in this tab (sent, typed, reacted, scrolled back): it is not "just opened". */
  touchTab(key: string) {
    const u = this.tabUse[key];
    if (u) { u.touched = true; u.seen = Date.now(); }
  }

  /** Closes tabs you left alone (Preferences): one you opened and did nothing in after
   *  `tab_untouched_minutes` (10), any tab after `tab_idle_minutes` (60) without looking at it.
   *  Never MultiZilla's own, a pinned one, the one you look at, one with a half-typed message
   *  or one with unread messages. */
  closeIdleTabs(now = Date.now()) {
    const untouched = Number(this.config.tab_untouched_minutes ?? 10);
    const idle = Number(this.config.tab_idle_minutes ?? 60);
    const pinned = this.pinnedTabs();
    for (const key of [...this.tabs]) {
      if (key === HOME || key === this.active || pinned.includes(key) || (this.drafts[key] ?? "").trim()) continue;
      if ((this.chats[key]?.unread ?? 0) > 0) continue; // something new waits in it
      const u = this.tabUse[key];
      if (!u) continue;
      const away = (now - u.seen) / 60_000;
      if ((untouched > 0 && !u.touched && away >= untouched) || (idle > 0 && away >= idle)) this.closeTab(key);
    }
  }

  /** Preferences on one of its pages, in its tab; a panel in the way closes. Without a page,
   *  a narrow screen shows the list of pages first (the first page elsewhere). */
  openPrefs(page?: string) {
    this.prefsPage = page ?? "general";
    this.prefsMenu = !page;
    this.panel = null;
    this.addTab(PREFS);
  }

  /** Done in Preferences: back to where you came from, the tab closes. */
  closePrefs() {
    if (this.active === PREFS) this.goBack();
    this.closeTab(PREFS);
    this.focusInput();
  }

  async addTab(key: string, activate = true) {
    if (!this.tabs.includes(key)) {
      this.tabs.push(key);
      this.tabUse[key] = { seen: Date.now(), touched: false };
    }
    if (activate) this.activate(key);
    if (!this.messages[key] && isChat(key)) await this.load(key);
  }

  /** Whether Back / Forward has an open tab to go to. */
  canGoBack(): boolean {
    return this.backStack.some((k) => k !== this.active && this.tabs.includes(k));
  }

  canGoForward(): boolean {
    return this.forwardStack.some((k) => k !== this.active && this.tabs.includes(k));
  }

  /** Back: the tab you looked at before (also: a click on the tab you are in). */
  goBack() {
    const k = this.takeFrom(this.backStack);
    if (!k) return;
    this.forwardStack = [...this.forwardStack, this.active];
    this.activate(k, "history");
  }

  goForward() {
    const k = this.takeFrom(this.forwardStack);
    if (!k) return;
    this.backStack = [...this.backStack, this.active];
    this.activate(k, "history");
  }

  /** The steps Back (or Forward) goes through, nearest first, with their place in the
   *  stack (for the right-click menu of the buttons); closed tabs left out. */
  historySteps(forward: boolean, n = 15): { key: string; index: number }[] {
    const stack = forward ? this.forwardStack : this.backStack;
    const out: { key: string; index: number }[] = [];
    for (let i = stack.length - 1; i >= 0 && out.length < n; i--) {
      const k = stack[i];
      if (k !== this.active && this.tabs.includes(k)) out.push({ key: k, index: i });
    }
    return out;
  }

  /** Several steps Back or Forward at once, as a browser's history menu: the steps in
   *  between move to the other stack, so the other button goes back through them. */
  goToStep(forward: boolean, index: number) {
    const from = forward ? this.forwardStack : this.backStack;
    const k = from[index];
    if (!k || !this.tabs.includes(k)) return;
    const passed = [this.active, ...from.slice(index + 1).reverse()];
    if (forward) {
      this.forwardStack = from.slice(0, index);
      this.backStack = [...this.backStack, ...passed].slice(-100);
    } else {
      this.backStack = from.slice(0, index);
      this.forwardStack = [...this.forwardStack, ...passed];
    }
    this.activate(k, "history");
  }

  /** The last entry of a history stack that is still an open tab (others drop out). */
  private takeFrom(stack: string[]): string | null {
    while (stack.length) {
      const k = stack.pop()!;
      if (k !== this.active && this.tabs.includes(k)) return k;
    }
    return null;
  }

  /** The tabs you looked at lately, newest first (for the Tabs menu). */
  recentTabs(n = 8): string[] {
    const out: string[] = [];
    for (const k of [...this.backStack].reverse()) {
      if (k !== this.active && this.tabs.includes(k) && !out.includes(k)) out.push(k);
      if (out.length >= n) break;
    }
    return out;
  }

  /** A choice of several things in a small window. */
  choose(title: string, text: string, options: Choice["options"]) {
    this.choice = { title, text, options };
    this.panel = "choose";
  }

  activate(key: string, how: "go" | "history" = "go") {
    const prev = this.active;
    // the history of what you looked at, as in a browser: every visit is a step (A, B, A
    // stays A, B, A), and going somewhere new forgets "forward"
    if (prev !== key) this.used(key);
    if (how === "go" && prev !== key) {
      const last = this.backStack[this.backStack.length - 1];
      this.backStack = (last === prev ? this.backStack : [...this.backStack, prev]).slice(-100);
      this.forwardStack = [];
    }
    if (prev !== key && prev !== HOME && isTg(netOfKey(prev))) {
      // a half-typed message also shows in your other Telegram apps
      const text = this.drafts[prev] ?? "";
      if (text !== (this.chats[prev]?.draft ?? "")) api.act("draft", prev, { text }).catch(() => {});
    }
    if (key !== HOME && this.drafts[key] === undefined && this.chats[key]?.draft) this.drafts[key] = this.chats[key].draft;
    // the tab you leave counts as seen until now
    if (this.tabUse[prev]) this.tabUse[prev].seen = Date.now();
    if (this.tabUse[key]) this.tabUse[key].seen = Date.now();
    this.active = key;
    // a narrow screen shows what you open instead of the chat list, also when it was the
    // active one already
    this.listOpen = false;
    this.replyTo = null;
    this.editing = null;
    if (isChat(key)) this.markRead(key);
  }

  async load(key: string) {
    if (this.loading[key]) return;
    this.loading[key] = true;
    try {
      const unread = this.chats[key]?.unread ?? 0;
      const r = this.demo ? { messages: demo.messages(key), more: false } : await api.openChat(key);
      if (unread > 0 && r.messages.length) {
        const first = r.messages[Math.max(0, r.messages.length - unread)];
        if (first) this.newFrom[key] = first.id;
      }
      const words = stalkRegex((this.config.stalk_words as string[]) ?? []);
      if (words) for (const m of r.messages) if (!m.out && words.test(m.text)) m.mentioned = true;
      this.messages[key] = r.messages;
      this.more[key] = r.more;
      if (key === this.active) this.markRead(key);
      this.loadInfo(key);
    } catch (e) {
      this.messages[key] = [];
      this.error(t("Couldn't load the messages: {error}", { error: String(e) }));
    } finally {
      this.loading[key] = false;
    }
  }

  /** The newest messages of every loaded chat of `net` again, merged with what is shown. */
  async catchUp(net: NetId) {
    for (const key of Object.keys(this.messages).filter((k) => isChat(k) && netOfKey(k) === net)) {
      if (this.loading[key]) continue;
      this.loading[key] = true;
      try {
        const r = await api.openChat(key);
        const list = this.messages[key];
        if (!list) continue; // closed meanwhile
        const merged = mergeNewest(list, r.messages, r.more);
        if (!merged) continue;
        this.messages[key] = merged.list;
        if (merged.replaced) this.more[key] = r.more;
        if (key === this.active) this.readIfSeen(key);
      } catch (e) {
        console.warn(`catch up ${key}: ${e}`);
      } finally {
        this.loading[key] = false;
      }
    }
  }

  async loadOlder(key: string) {
    this.touchTab(key);
    const list = this.messages[key];
    if (!list?.length || !this.more[key] || this.loading[key]) return;
    this.loading[key] = true;
    try {
      const r = await api.loadOlder(key, list[0].id);
      this.messages[key] = [...olderOnly(list, r.messages), ...list];
      this.more[key] = r.more;
    } catch (e) {
      this.error(String(e));
    } finally {
      this.loading[key] = false;
    }
  }

  /** An account is gone: its chats leave the list and their tabs close, pinned ones too. */
  dropChats(prefix: string) {
    for (const key of this.tabs.filter((k) => k.startsWith(prefix))) {
      this.closeTab(key, true);
    }
    for (const k of Object.keys(this.chats)) if (k.startsWith(prefix)) delete this.chats[k];
  }

  /** One chat out of the list, and its tab closed, also a pinned one. */
  dropChat(key: string) {
    this.closeTab(key, true);
    delete this.chats[key];
  }

  /** A pinned tab stays open unless `unpin`: then it is unpinned and closed. */
  closeTab(key: string, unpin = false) {
    if (key === HOME) return;
    if (this.pinnedTabs().includes(key)) {
      if (!unpin) return;
      this.setConfig({ pinned_tabs: this.pinnedTabs().filter((k) => k !== key) });
    }
    const i = this.tabs.indexOf(key);
    if (i < 0) return;
    this.tabs.splice(i, 1);
    delete this.messages[key];
    delete this.tabUse[key];
    api.closeChat(key).catch(() => {});
    if (this.active === key) {
      this.activate(this.tabs[Math.min(i, this.tabs.length - 1)] ?? HOME);
      // a narrow screen: back to the chat list, not to whatever tab was next to it
      this.listOpen = true;
    }
    // a closed tab is no place to go back to
    this.backStack = this.backStack.filter((k) => k !== key);
    this.forwardStack = this.forwardStack.filter((k) => k !== key);
  }

  closeTabs(which: "all" | "others" | "right", from?: string) {
    const pinned = this.pinnedTabs();
    const idx = from ? this.tabs.indexOf(from) : -1;
    for (const key of [...this.tabs]) {
      if (key === HOME || pinned.includes(key) || key === from) continue;
      if (which === "right" && this.tabs.indexOf(key) <= idx) continue;
      this.closeTab(key);
    }
  }

  /** The tabs you can step through: without MultiZilla's own when it is hidden. */
  private visibleTabs(): string[] {
    const hide = this.config.hide_home_tab && this.tabs.length > 1;
    return hide ? this.tabs.filter((k) => k !== HOME) : this.tabs;
  }

  /** Alt+1…9: the n-th tab you see; 9 is always the last. */
  goToTab(n: number) {
    const tabs = this.visibleTabs();
    const key = n === 9 ? tabs[tabs.length - 1] : tabs[n - 1];
    if (key) this.activate(key);
  }

  step(delta: number) {
    const tabs = this.visibleTabs();
    const i = tabs.indexOf(this.active);
    this.activate(tabs[(Math.max(i, 0) + (i < 0 ? 0 : delta) + tabs.length) % tabs.length]);
  }

  nextUnread() {
    const keys = this.sortedChats().filter((c) => c.unread > 0 && !c.muted && !c.archived).map((c) => c.key);
    if (keys.length) this.addTab(keys[0]);
  }

  moveTab(delta: number) {
    const i = this.tabs.indexOf(this.active);
    const j = i + delta;
    if (i <= 0 || j <= 0 || j >= this.tabs.length) return;
    [this.tabs[i], this.tabs[j]] = [this.tabs[j], this.tabs[i]];
  }

  /** Drag and drop: `key` before or after `target`. MultiZilla's own tab stays first, pinned
   *  tabs stay in front of the others (their order is saved). */
  moveTabTo(key: string, target: string, after: boolean) {
    if (key === HOME || key === target) return;
    const pinned = this.pinnedTabs();
    const rest = this.tabs.filter((k) => k !== key);
    let at = rest.indexOf(target);
    if (at < 0) return;
    if (after) at += 1;
    const front = 1 + rest.filter((k) => pinned.includes(k)).length; // HOME and the pinned ones
    at = pinned.includes(key) ? Math.max(1, Math.min(at, front)) : Math.max(front, at);
    rest.splice(at, 0, key);
    this.tabs = rest;
    if (pinned.includes(key)) this.setConfig({ pinned_tabs: rest.filter((k) => pinned.includes(k)) });
  }

  pinnedTabs(): string[] {
    return (this.config.pinned_tabs as string[]) ?? [];
  }

  togglePinTab(key: string) {
    const pinned = this.pinnedTabs();
    const now = pinned.includes(key) ? pinned.filter((k) => k !== key) : [...pinned, key];
    this.setConfig({ pinned_tabs: now });
    // pinned tabs stand at the front, after MultiZilla's own
    this.tabs = [HOME, ...now.filter((k) => this.tabs.includes(k)), ...this.tabs.filter((k) => k !== HOME && !now.includes(k))];
  }

  // ------------------------------------------------------------ actions

  async send(key: string, text: string) {
    this.touchTab(key);
    const reply = this.replyTo?.id ?? null;
    this.replyTo = null;
    let silent = false;
    if (text.startsWith("/silent ")) {
      silent = true;
      text = text.slice(8);
    } else if (text.startsWith("//")) {
      text = text.slice(1);
    }
    text = textHearts(text);
    if (this.demo) {
      // IRC's /me as the IRC plugin shows it
      if (netOfKey(key) === "irc" && text.startsWith("/me ")) text = `* Me ${text.slice(4)}`;
      const m = demo.msg(key, "Me", text, 0, { reply: this.replyTo ? { id: reply ?? "", sender: "", snippet: "" } : null });
      this.messages[key]?.push(m);
      setTimeout(() => this.onMessage(demo.msg(key, this.chats[key]?.title ?? "Bert", "👍", 0)), 1500 + Math.random() * 2000);
      return;
    }
    try {
      const msg = await api.sendText(key, text, reply, silent);
      const list = this.messages[key];
      if (list && !list.some((m) => m.id === msg.id)) list.push(msg);
    } catch (e) {
      this.error(t("The message wasn't sent: {error}", { error: String(e) }));
    }
  }

  async edit(msg: Message, text: string) {
    try {
      const m = await api.editText(msg.chat, msg.id, text);
      this.replace(m);
    } catch (e) {
      this.error(String(e));
    }
  }

  async remove(msg: Message, revoke = true) {
    try {
      await api.deleteMessages(msg.chat, [msg.id], revoke);
    } catch (e) {
      this.error(String(e));
    }
  }

  async react(msg: Message, emoji: string) {
    this.touchTab(msg.chat);
    const mine = msg.reactions.find((r) => r.emoji.replace(/️/g, "") === emoji.replace(/️/g, "") && r.mine);
    try {
      await api.react(msg.chat, msg.id, emoji, !mine);
    } catch (e) {
      this.error(String(e));
    }
  }

  /** Per chat: whether its message list is scrolled to the bottom (kept by MessageList). */
  private atBottom: Record<string, boolean> = {};
  private readTries: Record<string, { last: string; n: number }> = {};

  /** Whether you see the newest messages of a chat: it is the open tab, its list is scrolled
   *  to the bottom and MultiZilla's window shows (not minimized or in the tray). */
  seesEnd(key: string): boolean {
    return key === this.active && this.atBottom[key] !== false && document.visibilityState === "visible";
  }

  /** MessageList: the list of `key` is (no longer) at the bottom. Arriving there reads the chat. */
  setAtBottom(key: string, bottom: boolean) {
    const was = this.atBottom[key];
    this.atBottom[key] = bottom;
    if (bottom && was === false) this.readIfSeen(key);
  }

  /** Mark the chat read when you see its newest messages and it counts unread ones. A few
   *  tries per newest message: a network that keeps counting it unread can't make a loop. */
  readIfSeen(key: string) {
    const chat = this.chats[key];
    if (!isChat(key) || !chat || chat.unread <= 0 || !this.seesEnd(key)) return;
    const last = this.messages[key]?.at(-1)?.id ?? "";
    const tries = this.readTries[key];
    if (tries?.last === last && tries.n >= 3) return;
    this.readTries[key] = { last, n: tries?.last === last ? tries.n + 1 : 1 };
    this.markRead(key);
  }

  markRead(key: string) {
    const chat = this.chats[key];
    const list = this.messages[key];
    if (!chat || !list?.length) return;
    if (this.demo) { chat.unread = 0; chat.mentions = 0; this.dropNewLine(key); return; }
    if (chat.unread > 0 || isDc(chat.net)) {
      api.markRead(key, list.slice(-Math.max(chat.unread, 1)).map((m) => m.id)).catch(() => {});
      chat.unread = 0;
      chat.mentions = 0;
    }
    this.dropNewLine(key);
  }

  /** The "new messages" line goes a moment after the chat counts as read: long enough to
   *  see where the new ones start. */
  private dropNewLine(key: string) {
    const from = this.newFrom[key];
    if (!from) return;
    setTimeout(() => {
      if (this.newFrom[key] === from) delete this.newFrom[key];
    }, 5000);
  }

  async setPinned(key: string, pinned: boolean) {
    try {
      await api.setPinned(key, pinned);
      if (this.chats[key]) this.chats[key].pinned = pinned;
    } catch (e) {
      this.error(String(e));
    }
  }

  async setMuted(key: string, seconds: number) {
    try {
      await api.setMuted(key, seconds);
    } catch (e) {
      this.error(String(e));
    }
  }

  async pinMessage(msg: Message, pin: boolean) {
    try {
      await api.pinMessage(msg.chat, msg.id, pin);
      msg.pinned = pin;
      this.pinChanged(msg, pin);
    } catch (e) {
      this.error(String(e));
    }
  }

  /** The languages to check: chosen in Preferences, otherwise those of the system that Windows
   *  can check (as the Python version did), otherwise all it has. */
  spellLangs(): string[] {
    const have = this.spellAvailable;
    const chosen = (this.config.spell_langs as string[] | null) ?? [];
    const picked = chosen.filter((l) => have.includes(l));
    if (picked.length) return picked;
    const base = (tag: string) => tag.toLowerCase().split("-")[0];
    const mine = new Set(navigator.languages.map(base));
    const system = have.filter((l) => mine.has(base(l)));
    return system.length ? system : have;
  }

  error(text: string) {
    // errors from Rust are English; known ones have a translation
    this.info(errText(text), "error");
  }

  /** The input line, ready to type (Ctrl+O, "Reply", after closing a picture). */
  focusInput() {
    setTimeout(() => document.querySelector<HTMLTextAreaElement>(".input textarea")?.focus(), 0);
  }

  /** Reply to this message: the bar above the input line, and the cursor in it. */
  replyWith(m: Message) {
    this.replyTo = m;
    this.editing = null;
    this.focusInput();
  }

  /** In-window question; the action runs on "yes". */
  confirm(text: string, ok: string, run: () => void, danger = false, alt?: Ask["alt"]) {
    this.ask = { text, ok, run, danger, alt };
  }

  /** Leaving an IRC channel: first whether to join it again at the next start, which goes
   * into the server's channels in the settings. */
  leaveIrc(chat: Chat) {
    const leave = async (keep: boolean) => {
      if (!(await this.done("leave", chat.key))) return;
      this.closeTab(chat.key);
      const servers = (this.config.irc_servers as IrcServerConfig[] | undefined) ?? [];
      const id = chat.key.slice("irc:".length).split("/")[0];
      const next = keepChannel(servers, id, chat.title, keep);
      if (next === servers) return;
      try {
        await this.setConfig({ irc_servers: next });
      } catch (e) {
        this.error(String(e));
      }
    };
    this.confirm(t("You are leaving {name}. Open this channel again the next time MultiZilla starts?", { name: chat.title }),
      t("Yes"), () => void leave(true), false, { text: t("No"), run: () => void leave(false) });
  }

  // ------------------------------------------------------------ more actions

  /** Header facts and the pinned message. */
  async loadInfo(key: string) {
    if (key === HOME || this.demo) return;
    try {
      this.facts[key] = await api.act<ChatInfo>("info", key);
    } catch {
      /* no facts: the header shows what the chat list knows */
    }
  }

  /** quiet: the list opened by itself (a group you open), so no error line if it can't load */
  async loadMembers(key: string, query = "", quiet = false) {
    if (this.demo) return;
    try {
      this.members[key] = await api.act<Member[]>("members", key, { query });
    } catch (e) {
      this.members[key] = [];
      if (!quiet) this.error(String(e));
    }
  }

  /** A channel named in a line of MultiZilla's tab: its tab if you are in it, otherwise
   *  join it on that network (and IRC server). */
  /** An irc:// link (MultiZilla started with it, or started again): that channel or person
   *  on a server you have, once IRC is connected; a server you don't have yet goes to
   *  Add an account, filled in. */
  async openLink(url: string) {
    const link = parseIrcLink(url);
    if (!link) return this.error(t("Not an IRC link: {link}", { link: url }));
    const servers = (this.config.irc_servers as { name?: string; host?: string }[] | undefined) ?? [];
    const srv = servers.find((s) => hostMatches(String(s.host ?? ""), link.host));
    if (!srv) {
      this.ircLink = link;
      this.openAddAccount("irc");
      return;
    }
    const server = String(srv.name || srv.host);
    if (!link.target) return;
    // IRC is still connecting after a start from the link: wait for it (at most a minute)
    for (let i = 0; i < 120 && !this.ready.irc; i++) await new Promise((r) => setTimeout(r, 500));
    if (link.isNick) {
      const key = await this.run<string>("query", null, { nick: link.target, server }, "irc");
      if (key) await this.addTab(key);
      return;
    }
    const known = Object.values(this.chats).find((c) => c.net === "irc" && c.server === server && c.title.toLowerCase() === link.target.toLowerCase());
    if (known) return this.addTab(known.key);
    const channel = link.key ? `${link.target} ${link.key}` : link.target;
    const key = await this.run<string>("join", null, { channel, target: link.target, server }, "irc");
    if (key) setTimeout(() => this.addTab(key), 1500);
  }

  async joinFromInfo(net: string, server: string | null, channel: string) {
    const known = Object.values(this.chats).find((c) => c.net === net && (!server || c.server === server)
      && (c.title.toLowerCase() === channel.toLowerCase() || c.username === channel || c.id.endsWith(channel)));
    if (known) return this.addTab(known.key);
    const key = await this.run<string>("join", null, { channel, target: channel, server: server ?? "" }, net);
    if (key) setTimeout(() => this.addTab(key), 1500);
  }

  /** Every plugin is a network: its name, and a state before it reports one. */
  private setPlugins(list: PluginInfo[]) {
    this.plugins = list;
    for (const p of list) {
      netName[p.id] = p.name;
      this.netState[p.id] ??= { text: p.text, connected: p.connected };
      this.ready[p.id] ??= p.connected;
      this.identity[p.id] ??= null;
    }
  }

  /** The plugins again, after an account was added or removed (their settings too). */
  async reloadPlugins() {
    const list = (await api.pluginsList()).plugins;
    this.setPlugins(list);
    this.config.plugins = pluginsConfig((this.config.plugins as Record<string, unknown>) ?? {}, list);
  }

  /** new plugins shown in this session already ("Not now", Esc): asked again at the next start */
  private skippedPlugins = new Set<string>();
  private askingPlugins = false;

  /** A plugin in the settings folder that nobody decided about yet: activate it? One at a
   * time, whenever no other panel is open, never during the first-start wizard. */
  askNewPlugins() {
    if (this.demo || this.isNew || this.askingPlugins) return;
    const next = pending(this.plugins, this.skippedPlugins)[0];
    if (!next) return;
    if (this.panel) {
      this.askingPlugins = true;
      setTimeout(() => { this.askingPlugins = false; this.askNewPlugins(); }, 1000);
      return;
    }
    this.skippedPlugins.add(next.id);
    const lines = [
      next.description ? t(next.description) : "",
      t("Folder: {path}", { path: next.dir }),
      t("Only activate plugins that you trust. A plugin is a program that can do on this computer whatever you can."),
    ].filter(Boolean);
    const options: { text: string; sub?: string; run: () => void }[] = needsAccount(next)
      ? [{ text: t("Activate and add an account"), sub: t("then log in on its page"), run: () => this.decidePlugin(next, true) }]
      : [{ text: t("Activate"), run: () => this.decidePlugin(next, true) }];
    options.push(
      { text: t("Not now"), sub: t("asked again next time"), run: () => this.askNewPlugins() },
      { text: t("Don't activate"), sub: t("can be switched on later in Preferences"), run: () => this.decidePlugin(next, false) },
    );
    this.choose(t("New plugin found: {name}", { name: `${next.name}${next.version ? ` ${next.version}` : ""}` }), lines.join("\n\n"), options);
    // Esc or ✕ answer nothing: the next one comes once the window is closed
    this.askingPlugins = true;
    setTimeout(() => { this.askingPlugins = false; this.askNewPlugins(); }, 1000);
  }

  /** On or off for a plugin, from the question or its page: stored, started or stopped. */
  async decidePlugin(p: PluginInfo, enable: boolean) {
    try {
      await api.pluginDecide(p.id, enable);
    } catch (e) {
      this.error(String(e));
      return;
    }
    Object.assign(p, { decided: true, new: false, enabled: enable });
    const all = { ...((this.config.plugins as Record<string, Record<string, unknown>>) ?? {}) };
    all[p.id] = { ...(all[p.id] ?? {}), enabled: enable };
    this.config.plugins = all;
    if (!enable) {
      this.info(t("{name} is off. You can switch it on again in Preferences › Plugins.", { name: p.name }));
    } else if (needsAccount(p)) {
      this.openPrefs(`plugin:${p.id}`);
    } else {
      this.info(t("{name} is on.", { name: p.name }));
    }
    this.askNewPlugins();
  }

  /** Finding channels on IRC or Matrix: which network and server to start with, and a search. */
  rooms = $state<{ net?: string; server?: string; query?: string } | null>(null);
  openRooms(want: { net?: string; server?: string; query?: string } | null = null) {
    this.rooms = want;
    this.panel = "rooms";
  }

  /** The Add an account dialog: every kind to choose from, or straight to one. */
  openAddAccount(kind: NetId | null = null) {
    this.addAccount = kind;
    this.panel = "addaccount";
  }

  /** The message pinned in a chat: the network's, unless the loaded copy says it was unpinned
   *  since; otherwise the newest pinned one that is loaded. */
  pinnedIn(chat: string): Message | undefined {
    const list = this.messages[chat] ?? [];
    const known = this.facts[chat.split("~")[0]]?.pinned;
    const own = known && list.find((m) => m.id === known.id);
    if (known && (!own || own.pinned)) return known;
    return [...list].reverse().find((m) => m.pinned);
  }

  /** The member list on or off; remembered. Without room beside the conversation it opens as a
   *  panel over it. */
  toggleMembers(on = !this.showMembers) {
    if (this.small) {
      const group = this.active.split("~")[0];
      this.panel = "members";
      if (!this.members[group]) this.loadMembers(group);
      return;
    }
    this.showMembers = on;
    this.setConfig({ show_members: on });
    const base = this.active.split("~")[0];
    if (on && base !== HOME && !this.members[base]) this.loadMembers(base);
  }

  /** Runs an action and reports errors; the result, or null. */
  async run<T = unknown>(op: string, chat: string | null, args: Record<string, unknown> = {}, net?: NetId): Promise<T | null> {
    if (this.demo) {
      this.flash(errText(notInDemo(op)));
      return null;
    }
    try {
      return await api.act<T>(op, chat, args, net);
    } catch (e) {
      this.error(String(e));
      return null;
    }
  }

  /** As run, for an action that answers nothing (block, rename, kick…): whether it worked.
   * Not `run(…) !== null`: an action that worked answers null too. Errors are shown. */
  async done(op: string, chat: string | null, args: Record<string, unknown> = {}, net?: NetId): Promise<boolean> {
    if (this.demo) {
      this.flash(errText(notInDemo(op)));
      return false;
    }
    try {
      await api.act(op, chat, args, net);
      return true;
    } catch (e) {
      this.error(String(e));
      return false;
    }
  }

  private pushSent(key: string, sent: unknown) {
    const list = this.messages[key];
    const msgs = (Array.isArray(sent) ? sent : [sent]) as Message[];
    if (!list) return;
    for (const m of msgs) if (m && m.id && !list.some((x) => x.id === m.id)) list.push(m);
  }

  async sendFiles(key: string, paths: string[], caption = "", asFile = false) {
    if (!paths.length) return;
    this.touchTab(key);
    const reply = this.replyTo?.id ?? null;
    this.replyTo = null;
    this.flash(t("Sending {n} file(s)…", { n: paths.length }));
    const r = await this.run("files", key, { paths, caption, reply, as_file: asFile });
    if (r) this.pushSent(key, r);
  }

  async sendVoice(key: string, path: string, waveform: number[], duration: number) {
    const r = await this.run("voice", key, { path, waveform, duration, reply: this.replyTo?.id ?? null });
    this.replyTo = null;
    if (r) this.pushSent(key, r);
  }

  async sendSticker(key: string, s: { file: number | string; width: number; height: number; emoji: string }) {
    const r = await this.run("sticker", key, s);
    if (r) this.pushSent(key, r);
  }

  async sendGif(key: string, g: { file: number | string; width: number; height: number; duration: number }) {
    const r = await this.run("gif", key, g);
    if (r) this.pushSent(key, r);
  }

  async vote(msg: Message, options: string[]) {
    if ((await this.done("vote", msg.chat, { id: msg.id, options })) || options.length === 0) {
      if (msg.poll) for (const o of msg.poll.options) o.chosen = options.includes(o.id);
    }
  }

  async pressButton(msg: Message, data: string) {
    const r = await this.run<{ text: string; alert: boolean; url: string }>("button", msg.chat, { id: msg.id, data });
    if (r?.text) (r.alert ? this.info(r.text) : this.flash(r.text));
    if (r?.url) this.confirm(t("Open this link? {url}", { url: r.url }), t("Open"), () => openUrl(r.url));
  }

  /** Jumps to a message: loads the messages around it and briefly highlights it. */
  async jumpTo(key: string, id: string) {
    if (!this.tabs.includes(key)) {
      this.tabs.push(key);
      this.tabUse[key] = { seen: Date.now(), touched: true };
    }
    this.activate(key);
    const list = this.messages[key];
    if (!list?.some((m) => m.id === id)) {
      const r = await this.run<{ messages: Message[]; more: boolean }>("around", key, { id });
      if (r) {
        this.messages[key] = r.messages;
        this.more[key] = r.more;
      }
    }
    this.highlight = id;
    setTimeout(() => { if (this.highlight === id) this.highlight = null; }, 2500);
  }

  /** Back to the newest messages after a jump. */
  async reload(key: string) {
    delete this.messages[key];
    await this.load(key);
  }

  async archive(key: string, on: boolean) {
    if ((await this.done("archive", key, { on })) && this.chats[key]) this.chats[key].archived = on;
  }

  /** Opens the chat that an action returned (find, join, new group, comments…). */
  async openKey(key: unknown) {
    if (typeof key === "string" && key) await this.addTab(key);
  }

  openViewer(chat: string, media: Media) {
    const items: Viewing["items"] = [];
    for (const m of this.messages[chat] ?? [])
      for (const md of m.media) if (["photo", "video", "gif", "sticker"].includes(md.kind) || md.mime === "application/pdf") items.push({ media: md, msg: m });
    let index = items.findIndex((x) => x.media === media);
    if (index < 0) {
      items.push({ media, msg: (this.messages[chat] ?? [])[0] });
      index = items.length - 1;
    }
    this.viewer = { items, index };
  }

  /** Closes the viewer; you go on typing where you were. */
  closeViewer() {
    this.viewer = null;
    this.focusInput();
  }

  /** The address a video plays from: Telegram files through the local stream. */
  streamUrl(md: Media): string | null {
    if (md.path && /^https?:/.test(md.path)) return md.path;
    if (md.file && this.streamPort && isTgFile(md.file)) {
      api.act("stream", null, { file: md.file, mime: md.mime ?? "" }, fileNet(md.file)).catch(() => {});
      return `http://127.0.0.1:${this.streamPort}/f/${encodeURIComponent(md.file)}`;
    }
    return null;
  }

  /** The connected networks where you can make a group (Chat › New group): Telegram's
   * accounts, and plugins with "new_group" in plugin.json's "can" (Discord, Matrix). */
  groupNets(): NetId[] {
    const plugins = this.plugins.filter((p) => !isTg(p.id) && p.can?.includes("new_group")).map((p) => p.id);
    return [...this.tgNets(), ...plugins].filter((n) => this.ready[n]);
  }

  /** Every Discord account's network: "dc" and one per other account ("dc-2", …), as far as
   * MultiZilla has them. */
  dcNets(): NetId[] {
    const others = this.plugins.filter((p) => p.account_of === "dc").map((p) => p.id).sort((a, b) => Number(a.slice(3)) - Number(b.slice(3)));
    return ["dc", ...others];
  }

  /** Every Telegram network: "tg" and one per other account ("tg-2", …). */
  tgNets(): NetId[] {
    const others = Object.values((this.config.tg_nets as Record<string, string> | undefined) ?? {});
    return this.networks.includes("tg") || others.length ? ["tg", ...others.sort((a, b) => Number(a.slice(3)) - Number(b.slice(3)))] : [];
  }

  /** The Telegram account an account-wide command is for (/nick, /contacts, a new group,
   * stories, …): that of the open chat, otherwise the first one. */
  tgNet(): NetId {
    const net = this.active.includes(":") ? netOfKey(this.active) : "";
    return isTg(net) ? net : "tg";
  }

  /** The networks Chat › Stories asks: the Telegram account of the open chat (or the first),
   * and every connected plugin that can "stories". */
  storyNets(): NetId[] {
    const plugins = this.plugins.filter((p) => !isTg(p.id) && this.ready[p.id] && this.pluginCan(p.id, "stories")).map((p) => p.id);
    return [...(this.ready.tg ? [this.tgNet()] : []), ...plugins];
  }

  /** Links the imported Google contacts to your Telegram friends. */
  async linkContacts() {
    if (!this.contacts.length) { this.links = {}; return; }
    // per Telegram account: the same user id means someone else in another account
    const phone = new Map<string, string | null>();
    for (const net of this.tgNets().filter((n) => this.ready[n])) {
      const list = (await api.act<{ user: string; phone: string | null }[]>("contacts", null, {}, net).catch(() => [])) ?? [];
      for (const x of list) phone.set(`${net}/${x.user}`, x.phone);
    }
    const people = Object.values(this.chats)
      .filter((c) => c.kind === "private")
      .map((c) => ({ key: c.key, title: c.title, phone: c.user_id ? phone.get(`${c.net}/${c.user_id}`) ?? null : null }));
    this.links = matchContacts(this.contacts, people);
  }

  folderMatch(c: Chat): boolean {
    const f = this.folder;
    if (f === "all") return true;
    const tg = /^(tg(?:-\d+)?):(\d+)$/.exec(f);
    if (tg) return c.net === tg[1] && c.folders.includes(Number(tg[2]));
    // a Discord account's direct messages ("dc:dm", "dc-2:dm") or one of its servers ("dc:g:<id>")
    const dc = /^(dc(?:-\d+)?):(?:(dm)|g:(.+))$/.exec(f);
    if (dc) return c.net === dc[1] && (dc[2] ? !c.guild : c.guild === dc[3]);
    if (f === "irc") return c.net === "irc";
    if (f.startsWith("irc:s:")) return c.net === "irc" && c.server === f.slice(6);
    if (f.startsWith("net:")) {
      const [net, server] = f.slice(4).split(":s:");
      return c.net === net && (server === undefined || c.server === server);
    }
    return true;
  }

  async setConfig(values: Config) {
    Object.assign(this.config, values);
    if (values.notify === true) void this.askNotifyPermission();
    await api.setConfig(values);
    this.applyLook();
  }

  /** The themes in the themes folders (again: after adding one, Preferences › Themes). */
  async loadThemes() {
    try {
      const r = await api.themesList();
      this.themes = r.themes;
      this.themeProblems = r.problems;
      this.themesFolder = r.folder;
      this.applyLook();
    } catch (e) {
      this.themeProblems = [String(e)];
    }
  }

  /** the CSS variables the current theme set, to take away when another one comes */
  private themeVars: string[] = [];

  /** Colours, text size and font from the preferences. `scheme` is a built-in scheme
   *  (Standaard, Donker, Licht) or "theme:<id>": a theme on top of its base scheme. */
  applyLook() {
    const root = document.documentElement;
    const scheme = String(this.config.scheme ?? "Standaard");
    const theme = scheme.startsWith("theme:") ? this.themes.find((x) => `theme:${x.id}` === scheme) : undefined;
    root.dataset.scheme = theme ? theme.base : scheme === "Donker" ? "dark" : scheme === "Licht" ? "light" : "default";
    for (const v of this.themeVars) root.style.removeProperty(`--${v}`);
    this.themeVars = Object.keys(theme?.colors ?? {});
    for (const [v, colour] of Object.entries(theme?.colors ?? {})) root.style.setProperty(`--${v}`, colour);
    let sheet = document.getElementById("mz-theme") as HTMLStyleElement | null;
    if (theme?.css) {
      sheet ??= Object.assign(document.createElement("style"), { id: "mz-theme" });
      sheet.textContent = theme.css;
      document.head.append(sheet);
    } else sheet?.remove();
    // a phone is held closer but its pixels are smaller: 16 px is its normal text (as in other
    // Android apps), 13 px a desktop's
    root.style.setProperty("--font-size", `${Number(this.config.font_size ?? 10) + (this.mobile ? 6 : 3)}px`);
    // app.css: controls sized for a finger
    root.classList.toggle("mobile", this.mobile);
    // Android's status and navigation bar in the colour of the bars next to them (MainActivity.kt)
    const android = (window as unknown as { MzAndroid?: { bars(colour: string, dark: boolean): void } }).MzAndroid;
    android?.bars(getComputedStyle(root).getPropertyValue("--panel").trim(), root.dataset.scheme === "dark");
    const face = String(this.config.font_face ?? "standaard");
    root.dataset.font = { schreef: "serif", schreefloos: "sans", vast: "mono" }[face] ?? "default";
    root.dataset.sidebar = this.config.sidebar_right ? "right" : "left";
  }

  // ------------------------------------------------------------ the chat list

  sortedChats(): Chat[] {
    return Object.values(this.chats).sort(
      // pin_order only counts among pinned chats (Telegram fills it in for the others too)
      (a, b) => Number(b.pinned) - Number(a.pinned) || (a.pinned ? a.pin_order - b.pin_order : 0) || b.rank - a.rank,
    );
  }

  title(key: string): string {
    if (key === HOME) return "MultiZilla";
    if (key === MAP) return t("Friends map");
    if (key === PREFS) return t("Preferences");
    return this.chats[key]?.title ?? this.threadTitles[key] ?? this.chats[key.split("~")[0]]?.title ?? key;
  }
}

export const store = new Store();
