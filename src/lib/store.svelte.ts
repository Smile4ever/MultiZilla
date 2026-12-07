// Everything the windows show, in one place: chats, tabs, messages, connections.
// Rust sends events (chats, message, …); the components read this state and call the
// actions below.
import { api, on, type AuthEvent, type Chat, type Config, type Identity, type Message, type NetId } from "./api";
import { setLanguage, t } from "./i18n.svelte";

export const HOME = "home"; // the first tab: MultiZilla itself (both accounts, info lines)

type Panel = null | "prefs" | "wizard" | "open" | "about" | "addaccount";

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

  // ------------------------------------------------------------ start

  async init() {
    const s = await api.getState();
    this.config = s.config;
    this.isNew = s.is_new;
    this.networks = s.networks;
    this.identity = s.identity;
    this.settingsDir = s.settings_dir;
    setLanguage(s.config.language ?? "en");
    for (const c of s.chats) this.chats[c.key] = c;
    this.listen();
    this.applyLook();
    for (const key of (this.config.pinned_tabs as string[]) ?? []) if (typeof key === "string") this.tabs.push(key);
    if (this.isNew) {
      this.panel = "wizard";
    } else {
      await api.startNetworks();
      if (!s.has_keys && this.networks.includes("tg")) this.info(t("Telegram needs an API key: see Preferences › Accounts › Telegram."));
    }
    setInterval(() => this.expireTyping(), 1000);
  }

  private async listen() {
    await on<{ net: NetId; chats: Chat[] }>("chats", ({ chats }) => {
      for (const c of chats) this.chats[c.key] = c;
    });
    await on<{ net: NetId }>("chats-reset", ({ net }) => {
      for (const k of Object.keys(this.chats)) if (this.chats[k].net === net) delete this.chats[k];
      this.ready[net] = false;
    });
    await on<{ net: NetId; text: string; vars?: Record<string, string | number>; connected: boolean }>("net-state", (s) => {
      const before = this.netState[s.net];
      this.netState[s.net] = { text: s.text, vars: s.vars ?? undefined, connected: s.connected };
      if (s.connected && !this.ready[s.net]) this.ready[s.net] = true;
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
    const list = this.messages[msg.chat];
    if (list && !list.some((m) => m.id === msg.id)) list.push(msg);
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
    const list = this.messages[msg.chat];
    if (!list) return;
    const i = list.findIndex((m) => m.id === msg.id);
    if (i >= 0) list[i] = msg;
  }

  info(text: string, kind: "info" | "error" = "info") {
    this.messages[HOME].push({
      chat: HOME, id: `i${Date.now()}${Math.random()}`, date: Math.floor(Date.now() / 1000), sender_id: null,
      sender: "===", out: false, kind, html: "", text, media: [], reply: null, reactions: [], edited: false,
      pinned: false, mentioned: false, forwarded: null, read: false,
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
      const r = await api.openChat(key);
      if (unread > 0 && r.messages.length) {
        const first = r.messages[Math.max(0, r.messages.length - unread)];
        if (first) this.newFrom[key] = first.id;
      }
      this.messages[key] = r.messages;
      this.more[key] = r.more;
      if (key === this.active) this.markRead(key);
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
    this.info(text, "error");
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
    return this.chats[key]?.title ?? key;
  }
}

export const store = new Store();
