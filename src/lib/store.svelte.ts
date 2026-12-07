// Everything the windows show, in one place: chats, tabs, messages, connections.
// Rust sends events (chats, message, …); the components read this state and call the
// actions below.
import { api, on, type AuthEvent, type Chat, type ChatInfo, type Config, type Identity, type Media, type Member, type Message, type NetId } from "./api";
import { setLanguage, t } from "./i18n.svelte";
import { stalkRegex } from "./cmdparse";
import { loadSmileys } from "./emoticons";
import { matchContacts, type Contact } from "./contacts";
import * as demo from "./demo";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { openUrl } from "@tauri-apps/plugin-opener";

export const HOME = "home"; // the first tab: MultiZilla itself (both accounts, info lines)

type Panel = null | "prefs" | "wizard" | "open" | "about" | "addaccount" | "search" | "shared" | "picker" | "topics"
  | "stories" | "manage" | "contacts" | "map" | "scheduled" | "whois" | "newgroup" | "forward";

/** A question in the window itself (never a window on top): text, and what "yes" does. */
export interface Ask { text: string; ok: string; run: () => void; danger?: boolean; alt?: { text: string; run: () => void } }

/** What the viewer shows: the photos and videos of a chat, and which one. */
export interface Viewing { items: { media: Media; msg: Message }[]; index: number }

/** The mini player: the voice message or song that plays. */
export interface Playing { key: string; title: string; src: string; playing: boolean; pos: number; dur: number }

class Store {
  config = $state<Config>({});
  isNew = $state(false);
  settingsDir = $state("");
  networks = $state<NetId[]>([]);
  identity = $state<Record<NetId, Identity | null>>({ tg: null, dc: null });
  netState = $state<Record<NetId, { text: string; vars?: Record<string, string | number>; connected: boolean }>>({
    tg: { text: "", connected: false },
    dc: { text: "", connected: false },
  });
  ready = $state<Record<NetId, boolean>>({ tg: false, dc: false });
  auth = $state<AuthEvent | null>(null);
  authAdding = $state<AuthEvent | null>(null);

  chats = $state<Record<string, Chat>>({});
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
  prefsPage = $state<string>("general");
  replyTo = $state<Message | null>(null);
  editing = $state<Message | null>(null);
  showArchived = $state(false);
  filter = $state("");
  /** a short message at the bottom (error, done) */
  toast = $state<{ text: string; kind: "info" | "error" } | null>(null);

  demo = $state(false);
  streamPort = $state<number | null>(null);
  folders = $state<{ id: number; title: string }[]>([]);
  /** sidebar filter: "all", "tg:<folder>", "dc:dm" or "dc:g:<server>" */
  folder = $state("all");
  facts = $state<Record<string, ChatInfo>>({});
  members = $state<Record<string, Member[]>>({});
  showMembers = $state(false);
  progress = $state<Record<string, { done: number; size: number }>>({});
  viewer = $state<Viewing | null>(null);
  player = $state<Playing | null>(null);
  ask = $state<Ask | null>(null);
  /** search panel: in one chat (key) or everywhere (null) */
  searchIn = $state<string | null>(null);
  /** the message panel extras: forward these, manage that chat, whois data */
  forwarding = $state<Message[]>([]);
  managing = $state<string | null>(null);
  whois = $state<Record<string, unknown> | null>(null);
  /** a message to jump to once the list shows it */
  highlight = $state<string | null>(null);
  /** recording a voice message (InputLine) */
  recording = $state(false);
  contacts = $state<Contact[]>([]);
  /** titles of tabs that are no chat of their own: forum topics, comment threads */
  threadTitles = $state<Record<string, string>>({});
  /** chat key → Google contact (address, birthday, work, e-mail in the header) */
  links = $state<Record<string, Contact>>({});
  private notified: Record<string, { n: number; at: number }> = {};
  private wasOnline: Record<string, boolean> = {};

  // ------------------------------------------------------------ start

  async init() {
    const s = await api.getState();
    this.config = s.config;
    this.isNew = s.is_new;
    this.networks = s.networks;
    this.identity = s.identity;
    this.settingsDir = s.settings_dir;
    this.demo = s.demo;
    this.streamPort = s.stream_port;
    setLanguage(s.language_arg ?? s.config.language ?? "en");
    if (s.config.emoticons === "emesene") loadSmileys();
    api.storeGet<Contact[]>("contacts").then((c) => { if (Array.isArray(c)) this.contacts = c; }).catch(() => {});
    for (const c of s.chats) this.chats[c.key] = c;
    // listen first, so no login step or status from the networks gets lost
    await this.listen().catch((e) => console.error(e));
    this.applyLook();
    for (const key of (this.config.pinned_tabs as string[]) ?? []) if (typeof key === "string") this.tabs.push(key);
    if (this.demo) {
      for (const c of demo.CHATS) this.chats[c.key] = c;
      this.identity = { tg: { name: "Me", username: "me", phone: null, email: null, id: "0" }, dc: { name: "Me", username: "me", phone: null, email: null, id: "0" } };
      this.ready = { tg: true, dc: true };
      this.netState = { tg: { text: "connected", connected: true }, dc: { text: "connected", connected: true } };
      this.info(t("Demo mode: made-up chats, nothing is sent anywhere."));
    } else if (this.isNew) {
      this.panel = "wizard";
    } else {
      // not awaited: a network that hangs or fails must never block the window
      api.startNetworks().catch((e) => this.error(String(e)));
      if (!s.has_keys && this.networks.includes("tg")) this.info(t("Telegram needs an API key: see Preferences › Accounts › Telegram."));
    }
    setInterval(() => this.expireTyping(), 1000);
  }

  private async listen() {
    await on<{ net: NetId; chats: Chat[] }>("chats", ({ chats }) => {
      for (const c of chats) {
        const before = this.wasOnline[c.key];
        this.wasOnline[c.key] = c.online;
        if (before === false && c.online) this.cameOnline(c);
        this.chats[c.key] = c;
      }
    });
    await on<{ net: NetId; folders: { id: number; title: string }[] }>("folders", ({ folders }) => {
      this.folders = folders;
    });
    await on<{ id: string; done: number; size: number }>("file-progress", (p) => {
      this.progress[p.id] = { done: p.done, size: p.size };
    });
    await on<{ action: string }>("tray", ({ action }) => {
      if (action === "next") this.nextUnread();
      if (action === "notify") this.setConfig({ notify: !this.notifyOn() });
    });
    await on<{ net: NetId }>("chats-reset", ({ net }) => {
      for (const k of Object.keys(this.chats)) if (this.chats[k].net === net) delete this.chats[k];
      this.ready[net] = false;
    });
    await on<{ net: NetId; text: string; vars?: Record<string, string | number>; connected: boolean }>("net-state", (s) => {
      const before = this.netState[s.net];
      this.netState[s.net] = { text: s.text, vars: s.vars ?? undefined, connected: s.connected };
      if (s.connected && !this.ready[s.net]) {
        this.ready[s.net] = true;
        if (s.net === "tg" && this.contacts.length) setTimeout(() => this.linkContacts(), 3000);
      }
      if (!s.connected && s.text === "not connected") this.ready[s.net] = false;
      if (before.text !== s.text && s.text) this.info(`${s.net === "tg" ? "Telegram" : "Discord"}: ${t(s.text, s.vars ?? undefined)}`);
    });
    await on<{ net: NetId; identity: Identity }>("me", ({ net, identity }) => {
      this.identity[net] = identity;
    });
    await on<AuthEvent>("tg-auth", (a) => {
      if (a.adding) this.authAdding = a;
      else {
        this.auth = a;
        if (a.step !== "ready" && a.step !== "closed") {
          // logging in happens on the Telegram page of Preferences
          this.prefsPage = "tg";
          this.panel = "prefs";
        }
      }
    });
    await on<{ account: string; label: string }>("tg-added", ({ account, label }) => {
      this.authAdding = { step: "ready", info: account, phone: label, error: "", adding: true };
      const accounts = [...((this.config.accounts as string[]) ?? [""]), account];
      this.config.accounts = accounts;
      this.config.account_labels = { ...(this.config.account_labels ?? {}), [account]: label };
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
    await on<{ chat: string; name: string; typing: boolean }>("typing", ({ chat, name, typing }) => {
      if (typing) this.typing[chat] = { name, until: Date.now() + 6000 };
      else delete this.typing[chat];
    });
    await on<{ chat: string; unread: number }>("read", ({ chat, unread }) => {
      if (this.chats[chat]) this.chats[chat].unread = unread;
    });
    await on<{ chat: string; upto: string }>("read-out", ({ chat, upto }) => {
      for (const m of this.messages[chat] ?? []) if (m.out && BigInt(m.id) <= BigInt(upto)) m.read = true;
    });
    await on<{ id: string; path: string }>("file", ({ id, path }) => {
      for (const list of Object.values(this.messages))
        for (const m of list) for (const md of m.media) if (md.file === id) md.path = path;
    });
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
      chat.last_text = msg.text || msg.media[0]?.kind || "";
    }
    // the open chat: read right away while the window has focus
    if (msg.chat === this.active && document.hasFocus() && !msg.out) this.markRead(msg.chat);
    // a new private chat opens in a tab by itself (preference)
    if (!list && !msg.out && chat?.kind === "private" && this.config.auto_open_private) this.addTab(msg.chat, false);
  }

  private replace(msg: Message) {
    for (const key of [msg.chat, msg.thread]) {
      const list = key ? this.messages[key] : null;
      if (!list) continue;
      const i = list.findIndex((m) => m.id === msg.id);
      if (i >= 0) list[i] = { ...msg, chat: key!, mentioned: msg.mentioned || list[i].mentioned };
    }
  }

  // ------------------------------------------------------------ notifications

  notifyOn(): boolean {
    return this.config.notify !== false;
  }

  stalkHit(text: string): boolean {
    const r = stalkRegex((this.config.stalk_words as string[]) ?? []);
    return !!r && r.test(text ?? "");
  }

  /** A notification for private messages and mentions (and keywords), bundled per chat. */
  private async maybeNotify(msg: Message) {
    if (msg.out || !this.notifyOn() || msg.kind !== "msg") return;
    const chat = this.chats[msg.chat];
    if (!chat || chat.archived) return;
    const private_ = chat.kind === "private" || chat.kind === "bot";
    if (!(msg.mentioned || (private_ && !chat.muted))) return;
    if (document.hasFocus() && this.active === msg.chat) return;
    const now = Date.now();
    const prev = this.notified[msg.chat];
    const n = prev && now - prev.at < 60_000 ? prev.n + 1 : 1;
    this.notified[msg.chat] = { n, at: now };
    const body = n > 1 ? t("{n} new messages in {chat}", { n, chat: chat.title }) : `${msg.sender}: ${msg.text || msg.media[0]?.kind || ""}`;
    await this.notify(chat.title, body);
  }

  async notify(title: string, body: string) {
    try {
      let ok = await isPermissionGranted();
      if (!ok) ok = (await requestPermission()) === "granted";
      if (ok) sendNotification({ title, body: body.slice(0, 240) });
    } catch {
      /* notifications not available */
    }
  }

  private cameOnline(c: Chat) {
    const list = (this.config.notify_online as string[]) ?? [];
    if (!list.includes(c.key)) return;
    this.info(t("{name} is online now.", { name: c.title }));
    this.notify("MultiZilla", t("{name} is online now.", { name: c.title }));
  }

  /** Unread chats for the tray icon (muted and archived ones don't count). */
  unreadCount(): number {
    return Object.values(this.chats).filter((c) => c.unread > 0 && !c.muted && !c.archived).length;
  }

  info(text: string, kind: "info" | "error" = "info") {
    this.messages[HOME].push({
      chat: HOME, id: `i${Date.now()}${Math.random()}`, date: Math.floor(Date.now() / 1000), sender_id: null,
      sender: "===", out: false, kind, html: "", text, media: [], reply: null, reactions: [], edited: false,
      pinned: false, mentioned: false, forwarded: null, read: false, album: null, poll: null, buttons: [],
      comments: null, scheduled: null, thread: null,
    });
    if (kind === "error") this.flash(text, "error");
  }

  flash(text: string, kind: "info" | "error" = "info") {
    this.toast = { text, kind };
    setTimeout(() => { if (this.toast?.text === text) this.toast = null; }, 6000);
  }

  private expireTyping() {
    const now = Date.now();
    for (const [k, v] of Object.entries(this.typing)) if (v.until < now) delete this.typing[k];
  }

  // ------------------------------------------------------------ tabs

  async addTab(key: string, activate = true) {
    if (!this.tabs.includes(key)) this.tabs.push(key);
    if (activate) this.activate(key);
    if (!this.messages[key]) await this.load(key);
  }

  activate(key: string) {
    const prev = this.active;
    if (prev !== key && prev !== HOME && prev.startsWith("tg:")) {
      // a half-typed message also shows in your other Telegram apps
      const text = this.drafts[prev] ?? "";
      if (text !== (this.chats[prev]?.draft ?? "")) api.act("draft", prev, { text }).catch(() => {});
    }
    if (key !== HOME && this.drafts[key] === undefined && this.chats[key]?.draft) this.drafts[key] = this.chats[key].draft;
    this.active = key;
    this.replyTo = null;
    this.editing = null;
    if (key !== HOME) this.markRead(key);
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

  async loadOlder(key: string) {
    const list = this.messages[key];
    if (!list?.length || !this.more[key] || this.loading[key]) return;
    this.loading[key] = true;
    try {
      const r = await api.loadOlder(key, list[0].id);
      const have = new Set(list.map((m) => m.id));
      this.messages[key] = [...r.messages.filter((m) => !have.has(m.id)), ...list];
      this.more[key] = r.more;
    } catch (e) {
      this.error(String(e));
    } finally {
      this.loading[key] = false;
    }
  }

  closeTab(key: string) {
    if (key === HOME || this.pinnedTabs().includes(key)) return;
    const i = this.tabs.indexOf(key);
    if (i < 0) return;
    this.tabs.splice(i, 1);
    delete this.messages[key];
    api.closeChat(key).catch(() => {});
    if (this.active === key) this.activate(this.tabs[Math.min(i, this.tabs.length - 1)] ?? HOME);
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

  step(delta: number) {
    const i = this.tabs.indexOf(this.active);
    this.activate(this.tabs[(i + delta + this.tabs.length) % this.tabs.length]);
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
    const reply = this.replyTo?.id ?? null;
    this.replyTo = null;
    let silent = false;
    if (text.startsWith("/silent ")) {
      silent = true;
      text = text.slice(8);
    } else if (text.startsWith("//")) {
      text = text.slice(1);
    }
    if (this.demo) {
      const m = demo.msg(key, "Me", text, 0, { reply: this.replyTo ? { id: reply ?? "", sender: "", snippet: "" } : null });
      this.messages[key]?.push(m);
      setTimeout(() => this.onMessage(demo.reply(key)), 1500 + Math.random() * 2000);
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
    const mine = msg.reactions.find((r) => r.emoji.replace(/️/g, "") === emoji.replace(/️/g, "") && r.mine);
    try {
      await api.react(msg.chat, msg.id, emoji, !mine);
    } catch (e) {
      this.error(String(e));
    }
  }

  markRead(key: string) {
    const chat = this.chats[key];
    const list = this.messages[key];
    if (!chat || !list?.length) return;
    if (this.demo) { chat.unread = 0; chat.mentions = 0; return; }
    if (chat.unread > 0 || chat.net === "dc") {
      api.markRead(key, list.slice(-Math.max(chat.unread, 1)).map((m) => m.id)).catch(() => {});
      chat.unread = 0;
      chat.mentions = 0;
    }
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
    } catch (e) {
      this.error(String(e));
    }
  }

  error(text: string) {
    // errors from Rust are English; known ones have a translation
    this.info(t(text.replace(/^Error: /, "")), "error");
  }

  /** In-window question; the action runs on "yes". */
  confirm(text: string, ok: string, run: () => void, danger = false, alt?: Ask["alt"]) {
    this.ask = { text, ok, run, danger, alt };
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

  async loadMembers(key: string, query = "") {
    try {
      this.members[key] = await api.act<Member[]>("members", key, { query });
    } catch (e) {
      this.members[key] = [];
      this.error(String(e));
    }
  }

  /** Runs an action and reports errors; the result, or null. */
  async run<T = unknown>(op: string, chat: string | null, args: Record<string, unknown> = {}, net?: NetId): Promise<T | null> {
    if (this.demo) {
      this.flash(t("Not in demo mode."));
      return null;
    }
    try {
      return await api.act<T>(op, chat, args, net);
    } catch (e) {
      this.error(String(e));
      return null;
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

  async sendSticker(key: string, s: { file: number; width: number; height: number; emoji: string }) {
    const r = await this.run("sticker", key, s);
    if (r) this.pushSent(key, r);
  }

  async sendGif(key: string, g: { file: number; width: number; height: number; duration: number }) {
    const r = await this.run("gif", key, g);
    if (r) this.pushSent(key, r);
  }

  async vote(msg: Message, options: string[]) {
    if ((await this.run("vote", msg.chat, { id: msg.id, options })) !== null || options.length === 0) {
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
    if (!this.tabs.includes(key)) this.tabs.push(key);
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
    if ((await this.run("archive", key, { on })) !== null && this.chats[key]) this.chats[key].archived = on;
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

  /** The address a video plays from: Telegram files through the local stream. */
  streamUrl(md: Media): string | null {
    if (md.path && /^https?:/.test(md.path)) return md.path;
    if (md.file && this.streamPort && !/^https?:/.test(md.file)) {
      api.act("stream", null, { file: md.file, mime: md.mime ?? "" }, "tg").catch(() => {});
      return `http://127.0.0.1:${this.streamPort}/f/${md.file}`;
    }
    return null;
  }

  /** Links the imported Google contacts to your Telegram friends. */
  async linkContacts() {
    if (!this.contacts.length) { this.links = {}; return; }
    const tg = (await api.act<{ user: string; phone: string | null }[]>("contacts", null, {}, "tg").catch(() => [])) ?? [];
    const phone = new Map(tg.map((x) => [x.user, x.phone]));
    const people = Object.values(this.chats)
      .filter((c) => c.kind === "private")
      .map((c) => ({ key: c.key, title: c.title, phone: c.user_id ? phone.get(c.user_id) ?? null : null }));
    this.links = matchContacts(this.contacts, people);
  }

  folderMatch(c: Chat): boolean {
    const f = this.folder;
    if (f === "all") return true;
    if (f.startsWith("tg:")) return c.net === "tg" && c.folders.includes(Number(f.slice(3)));
    if (f === "dc:dm") return c.net === "dc" && !c.guild;
    if (f.startsWith("dc:g:")) return c.guild === f.slice(5);
    return true;
  }

  async setConfig(values: Config) {
    Object.assign(this.config, values);
    await api.setConfig(values);
    this.applyLook();
  }

  /** Colours, text size and font from the preferences. */
  applyLook() {
    const root = document.documentElement;
    const scheme = String(this.config.scheme ?? "Standaard");
    root.dataset.scheme = scheme === "Donker" ? "dark" : scheme === "Licht" ? "light" : "default";
    root.style.setProperty("--font-size", `${Number(this.config.font_size ?? 10) + 3}px`);
    const face = String(this.config.font_face ?? "standaard");
    root.dataset.font = { schreef: "serif", schreefloos: "sans", vast: "mono" }[face] ?? "default";
    root.dataset.sidebar = this.config.sidebar_right ? "right" : "left";
  }

  // ------------------------------------------------------------ the chat list

  sortedChats(): Chat[] {
    return Object.values(this.chats).sort(
      (a, b) => Number(b.pinned) - Number(a.pinned) || a.pin_order - b.pin_order || b.rank - a.rank,
    );
  }

  title(key: string): string {
    if (key === HOME) return "MultiZilla";
    return this.chats[key]?.title ?? this.threadTitles[key] ?? this.chats[key.split("~")[0]]?.title ?? key;
  }
}

export const store = new Store();
