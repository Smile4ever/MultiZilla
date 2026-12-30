<script lang="ts">
  // Preferences: categories on the left (General; Accounts › Telegram, Discord), the page
  // on the right. Logging in and adding an account happen in the page itself.
  import { api, isDc, isTg, netName, openPath, type NetId } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { label, languages, setLanguage, t } from "../lib/i18n.svelte";
  import TgLogin from "./TgLogin.svelte";
  import AccountExtras from "./AccountExtras.svelte";
  import DropList from "./DropList.svelte";
  import NumberField from "./NumberField.svelte";
  import LoginStep from "./LoginStep.svelte";
  import RemoveAccount from "./RemoveAccount.svelte";
  import { accountRows, ircId, tgAccount, type AccountRow } from "../lib/accounts";
  import { loadSmileys } from "../lib/emoticons";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { IRC_DIRECTORY, IRC_NETWORKS, removedChannels, type IrcServerConfig } from "../lib/ircnetworks";
  import { errText } from "../lib/actions";

  const pages = $derived<[string, string, number][]>([
    ["general", t("General"), 0],
    ["look", t("Appearance"), 0],
    ["themes", t("Themes"), 0],
    ["notify", t("Notifications"), 0],
    ["watch", t("Keywords"), 0],
    ["accounts", t("Networks & accounts"), 0],
    // a page per Telegram account: all are connected at the same time
    ...(store.tgNets().length ? store.tgNets() : ["tg"]).map((n): [string, string, number] => [n, netName[n], 1]),
    // a page per Discord account, as for Telegram
    ...store.dcNets().filter((n) => n === "dc" || store.plugins.find((p) => p.id === n)?.enabled || store.identity[n]).map((n): [string, string, number] => [n, netName[n], 1]),
    ["irc", "IRC", 1],
    ...store.extraPlugins.map((p): [string, string, number] => [`plugin:${p.id}`, p.name, 1]),
    ["plugins", t("Plugins"), 0],
    ...store.featurePlugins.map((p): [string, string, number] => [`plugin:${p.id}`, p.name, 1]),
  ]);
  /** the plugin of a "plugin:<id>" page: a network (Matrix, …) or a feature plugin */
  const pagePlugin = $derived(store.prefsPage.startsWith("plugin:") ? [...store.extraPlugins, ...store.featurePlugins].find((x) => `plugin:${x.id}` === store.prefsPage) : undefined);
  let adding = $state(false);
  const cfg = store.config;
  const set = (k: string, v: unknown) => store.setConfig({ [k]: v });

  // Windows: start MultiZilla when you sign in (on unless switched off; the Run key in the registry)
  async function switchAutostart(e: Event & { currentTarget: HTMLInputElement }) {
    const box = e.currentTarget;
    try {
      await store.setConfig({ autostart: box.checked });
    } catch (err) {
      store.config.autostart = !box.checked;
      box.checked = !box.checked;
      store.error(t("Couldn't change starting with Windows: {error}", { error: errText(err) }));
    }
  }

  // Windows: whether irc:// links open MultiZilla (the installer asks once; here it switches)
  let ircLinks = $state(false);
  if (store.windows) api.ircLinks().then((on) => (ircLinks = on)).catch((e) => store.error(errText(e)));
  async function switchIrcLinks(on: boolean) {
    try {
      await api.setIrcLinks(on);
      ircLinks = on;
    } catch (e) {
      store.error(errText(e));
    }
  }

  /** The Preferences page of a plugin: Telegram, Discord and IRC have their own. */
  function pluginPage(id: string): string {
    if (isTg(id)) return store.tgNets()[0] ?? "tg";
    if (isDc(id) || id === "irc") return id;
    return [...store.extraPlugins, ...store.featurePlugins].some((x) => x.id === id) ? `plugin:${id}` : "accounts";
  }

  const loggingIn = $derived(store.auth && !["ready", "closed"].includes(store.auth.step));

  // spelling languages (Windows' spell checker): names in the interface language
  const spellNow = $derived.by(() => { void store.config.spell_langs; void store.spellAvailable; return store.spellLangs(); });
  function langName(tag: string): string {
    const ui = String(store.config.language ?? "en");
    try {
      return new Intl.DisplayNames([ui === "auto" ? navigator.language : ui], { type: "language" }).of(tag) ?? tag;
    } catch {
      return tag;
    }
  }
  function toggleSpell(tag: string, on: boolean) {
    const next = on ? [...spellNow, tag] : spellNow.filter((x) => x !== tag);
    set("spell_langs", next.length ? next : null);
  }

  function lang(code: string) {
    set("language", code);
    setLanguage(code);
  }

  // IRC servers: edited here, saved (and connected) with one button
  type IrcServer = { name: string; host: string; port: number; tls: boolean; nick: string; realname: string; password: string; channelsText: string };
  let ircServers = $state<IrcServer[]>(((store.config.irc_servers as Record<string, unknown>[]) ?? []).map((s) => ({
    name: String(s.name ?? ""), host: String(s.host ?? ""), port: Number(s.port ?? 6697), tls: s.tls !== false,
    nick: String(s.nick ?? ""), realname: String(s.realname ?? ""), password: String(s.password ?? ""), channelsText: ((s.channels as string[]) ?? []).join(", "),
  })));
  // a network from the list (or an empty server to fill in yourself) as a new server
  function addIrc(name: string) {
    const n = IRC_NETWORKS.find((x) => x.name === name);
    const nick = store.identity.tg?.username || "";
    ircServers = [...ircServers, n
      ? { name: n.name, host: n.host, port: n.port, tls: n.tls, nick, realname: "", password: "", channelsText: "" }
      : { name: "", host: "", port: 6697, tls: true, nick, realname: "", password: "", channelsText: "" }];
  }
  async function saveIrc() {
    const list = ircServers.filter((s) => s.host.trim()).map((s) => ({
      name: s.name.trim(), host: s.host.trim(), port: Number(s.port) || (s.tls ? 6697 : 6667), tls: s.tls, nick: s.nick.trim(), realname: s.realname.trim(),
      password: s.password, channels: s.channelsText.split(/[,\s]+/).map((c) => c.trim()).filter(Boolean).map((c) => (/^[#&]/.test(c) ? c : `#${c}`)),
    }));
    // channels taken out here: their tabs close and they leave the chat list
    const gone = removedChannels((store.config.irc_servers as IrcServerConfig[]) ?? [], list, Object.values(store.chats)).map((c) => c.key);
    // servers on means IRC on (as if chosen in the wizard), none means off
    const networks = list.length ? [...new Set([...store.networks, "irc" as NetId])] : store.networks.filter((n) => n !== "irc");
    await store.setConfig({ irc_servers: list, networks });
    store.networks = networks;
    try {
      if (list.length) await api.ircStart(gone);
      else await api.ircStop();
      for (const key of gone) store.dropChat(key);
      store.flash(list.length ? t("Connecting to IRC…") : t("IRC is off."));
      // done here: back to the chats (on an error the page stays open to fix the server)
      store.closePrefs();
    } catch (e) {
      store.error(String(e));
    }
  }

  // plugins: their own settings (from plugin.json), on/off, saved and (re)started at once
  const pluginValues = $state<Record<string, Record<string, unknown>>>(Object.fromEntries(
    store.plugins.map((p) => [p.id, Object.fromEntries(p.settings.map((f) => [f.key, p.values[f.key] ?? f.default ?? (f.type === "checkbox" ? false : "")]))]),
  ));
  const pluginOn = $state<Record<string, boolean>>(Object.fromEntries(store.plugins.map((p) => [p.id, p.enabled])));
  async function savePlugin(id: string) {
    const all = { ...((store.config.plugins as Record<string, unknown>) ?? {}) };
    all[id] = { ...((all[id] as Record<string, unknown>) ?? {}), enabled: pluginOn[id], settings: $state.snapshot(pluginValues[id]) };
    await store.setConfig({ plugins: all });
    const p = store.plugins.find((x) => x.id === id);
    // saving its page is a decision too: no more question about it
    if (p) Object.assign(p, { enabled: pluginOn[id], decided: true, new: false });
    try {
      if (pluginOn[id]) await api.pluginStart(id);
      else await api.pluginStop(id);
      store.flash(pluginOn[id] ? t("Starting {name}…", { name: p?.name ?? id }) : t("{name} is off.", { name: p?.name ?? id }));
      store.closePrefs();
    } catch (e) {
      store.error(String(e));
    }
  }
  // removing an account: every account a row; the question opens below what you clicked
  // (RemoveAccount), the same on the overview and on the network's own page
  const rows = $derived(accountRows());
  const rowOf = (key: string) => rows.find((r) => r.key === key);

  // Discord without its web app once logged in (the plugin's setting "direct", experimental,
  // on unless switched off): saved, and Discord reconnects at once if it is connected
  // the Discord account of this page ("dc", "dc-2", …); each has the setting of its own
  const dcNet = $derived(isDc(store.prefsPage) ? store.prefsPage : "dc");
  const dcState = $derived(store.netState[dcNet] ?? { text: "", connected: false });
  const dcMe = $derived(store.identity[dcNet] ?? null);
  const dcDirect = $derived(((store.config.plugins as Record<string, { settings?: Record<string, unknown> }> | undefined)?.[dcNet]?.settings ?? {}).direct !== false);
  async function setDcDirect(on: boolean) {
    const net = dcNet;
    const all = { ...((store.config.plugins as Record<string, Record<string, unknown>>) ?? {}) };
    const dc = all[net] ?? {};
    all[net] = { ...dc, settings: { ...((dc.settings as Record<string, unknown>) ?? {}), direct: on } };
    await store.setConfig({ plugins: all });
    if (store.netState[net]?.connected) {
      try {
        await api.pluginStart(net);
      } catch (e) {
        store.error(String(e));
      }
    }
  }
  let confirming = $state<string | null>(null);
  /** after a removal: this page forgets it too */
  function removed(row: AccountRow) {
    // another Telegram account has no page any more
    if (row.kind === "tg" && row.net !== "tg" && store.prefsPage === row.net) store.prefsPage = "accounts";
    if (row.kind === "dc" && row.net !== "dc" && store.prefsPage === row.net) store.prefsPage = "accounts";
    if (row.kind === "irc") ircServers = ircServers.filter((s) => ircId(s.name, s.host) !== row.id);
    if (row.kind === "plugin") {
      pluginOn[row.id] = false;
      if (pluginValues[row.id]) pluginValues[row.id] = Object.fromEntries(Object.keys(pluginValues[row.id]).map((k) => [k, typeof pluginValues[row.id][k] === "boolean" ? false : ""]));
      // one more account (Matrix 2) is gone altogether: back to the overview
      if (!store.extraPlugins.some((p) => p.id === row.id)) store.prefsPage = "accounts";
    }
  }
  /** an IRC server of the settings (saved): removed at once, after the question; one only
   * typed in here goes without asking */
  const savedIrc = (s: { name: string; host: string }) => rowOf(`irc:${ircId(s.name, s.host)}`);
  /** "plugin:matrix" -> "matrix"; "tg" stays "tg" */
  const netOfPage = (key: string) => (key.startsWith("plugin:") ? key.slice(7) : key);
  /** The built-in schemes and the themes of the themes folders, for the Themes page. */
  const themeChoices = $derived([
    { value: "Standaard", name: t("Default"), base: "default", style: "", note: t("built in") },
    { value: "Donker", name: t("Dark"), base: "dark", style: "", note: t("built in") },
    { value: "Licht", name: t("Light"), base: "light", style: "", note: t("built in") },
    ...store.themes.map((th) => ({
      value: `theme:${th.id}`,
      name: th.name,
      base: th.base,
      style: Object.entries(th.colors).map(([k, v]) => `--${k}: ${v}`).join("; "),
      note: [th.version, th.author].filter(Boolean).join(" · "),
    })),
  ]);

  function themeName(scheme: string): string {
    return themeChoices.find((x) => x.value === scheme)?.name ?? scheme;
  }

  async function openThemesFolder() {
    try {
      await openPath(await api.themesFolder());
    } catch (e) {
      store.error(String(e));
    }
  }

  async function openPluginFolder() {
    try {
      await openPath(await api.pluginsFolder());
    } catch (e) {
      store.error(String(e));
    }
  }

  async function startAdding() {
    adding = true;
    store.authAdding = null;
    try { await api.tgAddStart(); } catch (e) { store.error(String(e)); adding = false; }
  }
  async function stopAdding() {
    if (store.authAdding?.step !== "ready") await api.tgAddCancel();
    adding = false;
    store.authAdding = null;
  }
  let word = $state("");
  // Notify when online: people to add, found by name (not the ones already on the list)
  let who = $state("");
  const candidates = $derived.by(() => {
    const q = who.trim().toLowerCase();
    if (!q) return [];
    return store.sortedChats()
      .filter((c) => c.kind === "private" && !online.includes(c.key) && (c.title.toLowerCase().includes(q) || (c.username ?? "").toLowerCase().includes(q)))
      .slice(0, 8);
  });
  function addOnline(key: string) {
    set("notify_online", [...online, key]);
    who = "";
  }
  const words = $derived<string[]>((store.config.stalk_words as string[]) ?? []);
  const online = $derived<string[]>(store.notifyOnline());
  // groups whose notifications differ from the general choice
  const groupExceptions = $derived(Object.entries((store.config.notify_chat as Record<string, string> | undefined) ?? {}));
</script>

<!-- A narrow screen (a phone): the list of pages fills the screen, a page opens over it with
     a way back (the ‹ button, or the phone's back button: see App.svelte). -->
<div class="prefs" class:narrow={store.narrow}>
  {#if !store.narrow || store.prefsMenu}
  <nav class="tree">
    {#each pages as [key, name, depth]}
      <button class:active={store.prefsPage === key && !store.narrow} style:padding-left="{(store.narrow ? 14 : 10) + depth * 16}px" onclick={() => { store.prefsPage = key; store.prefsMenu = false; }}>
        {#if isTg(key) || isDc(key) || key === "irc" || key.startsWith("plugin:")}<span class="dot" class:on={store.netState[netOfPage(key)]?.connected}></span>{/if}{name}
      </button>
    {/each}
  </nav>
  {/if}

  {#if !store.narrow || !store.prefsMenu}
  <section class="page">
    <!-- Android: the ← in the bar at the top -->
    {#if store.narrow && !store.mobile}<button class="back" onclick={() => (store.prefsMenu = true)}>‹ {t("Preferences")}</button>{/if}
    {#if store.prefsPage === "general"}
      <h2>{t("General")}</h2>
      <label class="row">{t("Language")}
        <select value={cfg.language ?? "en"} onchange={(e) => lang(e.currentTarget.value)}>
          {#each languages as [code, name]}<option value={code}>{code === "auto" ? t(name) : name}</option>{/each}
        </select>
      </label>
      {#if !store.mobile}
      <label class="row">{t("Double-click on a tab:")}
        <select value={cfg.tab_dblclick ?? "none"} onchange={(e) => set("tab_dblclick", e.currentTarget.value)}>
          <option value="none">{t("Nothing (like ChatZilla)")}</option><option value="close">{t("Close tab")}</option><option value="read">{t("Mark as read")}</option>
        </select>
      </label>
      {/if}
      <label class="row">{t("Close a tab you opened and did nothing in after … minutes (0: never)")}
        <NumberField min="0" max="1440" value={cfg.tab_untouched_minutes ?? 10} onchange={(e) => set("tab_untouched_minutes", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{t("Close a tab you haven't looked at for … minutes (0: never)")}
        <NumberField min="0" max="10080" value={cfg.tab_idle_minutes ?? 60} onchange={(e) => set("tab_idle_minutes", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{t("Friends: people you sent something in the last … days")}
        <NumberField min="1" max="365" value={cfg.friend_days ?? 14} onchange={(e) => set("friend_days", Number(e.currentTarget.value))} />
      </label>
      {#each [["keep_deleted", /* i18n */ "Keep messages others delete, in light grey"], ["auto_open_private", /* i18n */ "Open new private conversations in a tab automatically"], ["spell_check", /* i18n */ "Check spelling while typing"]] as [k, text]}
        <label class="check"><input type="checkbox" checked={Boolean(cfg[k])} onchange={(e) => set(k, e.currentTarget.checked)} /> {label(text)}</label>
      {/each}
      <label class="check"><input type="checkbox" checked={cfg.update_check !== false} onchange={(e) => set("update_check", e.currentTarget.checked)} /> {t("Look for a new version of MultiZilla on GitHub once a day")}</label>
      {#if store.windows}<label class="check"><input type="checkbox" checked={cfg.autostart !== false} onchange={switchAutostart} /> {t("Start MultiZilla when you sign in to Windows")}</label>{/if}
      <label class="check"><input type="checkbox" checked={cfg.keep_history !== false} onchange={(e) => set("keep_history", e.currentTarget.checked)} /> {t("Keep IRC and Matrix messages on this computer (the last 500 of each chat)")}</label>

      {#if store.spellAvailable.length}
        <h3>{t("Spelling languages")}</h3>
        <p class="muted">{t("Windows checks spelling in the languages you tick; each message gets the language with the fewest errors. More languages: Windows Settings › Time & language › Language.")}</p>
        <div class="grid">
          {#each store.spellAvailable as tag}
            <label class="check"><input type="checkbox" checked={spellNow.includes(tag)} onchange={(e) => toggleSpell(tag, e.currentTarget.checked)} /> {langName(tag)}</label>
          {/each}
        </div>
      {:else}
        <p class="muted">{t("Spelling is checked by the system's own spell checker, in the languages of your system.")}</p>
      {/if}

      {#if store.servoPossible}
        <h3>{t("Web engine")}</h3>
        <label class="row">{t("Show MultiZilla with")}
          <select value={cfg.engine ?? "webview"} onchange={(e) => set("engine", e.currentTarget.value)}>
            <option value="webview">WebView2</option>
            <option value="servo">{t("Servo (experimental)")}</option>
          </select>
          {#if (cfg.engine === "servo") !== (store.engine === "Servo")}
            <button onclick={() => api.restart().catch((e) => store.error(String(e)))}>{t("Restart now")}</button>
          {/if}
        </label>
        <p class="muted">{t("Now: {engine}. Another engine counts from the next start. Servo uses more memory and can't play video or sound itself (they open in your own player).", { engine: store.engine })}</p>
      {/if}

    {:else if store.prefsPage === "look"}
      <h2>{t("Appearance")}</h2>
      <label class="row">{label("Colour sc&heme")}
        <button onclick={() => (store.prefsPage = "themes")}>{themeName(String(cfg.scheme ?? "Standaard"))} — {t("Themes…")}</button>
      </label>
      <label class="row">{t("Text size (10 = normal; Ctrl++, Ctrl+- and Ctrl+0):")}
        <NumberField min="7" max="20" value={cfg.font_size ?? 10} onchange={(e) => set("font_size", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{label("&Font")}
        <select value={cfg.font_face ?? "standaard"} onchange={(e) => set("font_face", e.currentTarget.value)}>
          <option value="standaard">{t("Default")}</option><option value="schreef">{t("Serif")}</option>
          <option value="schreefloos">{t("Sans serif")}</option><option value="vast">{t("Fixed width")}</option>
        </select>
      </label>
      <label class="row">{label("Time&stamp")}
        <select value={cfg.time_format ?? "datum"} onchange={(e) => set("time_format", e.currentTarget.value)}>
          <option value="datum">{label("Date and &time  [06/12 14:03]")}</option>
          <option value="uur">{label("&Time only  [14:03]")}</option>
          <option value="seconden">{label("Time with &seconds  [14:03:27]")}</option>
        </select>
      </label>
      <label class="row">{t("Longest line in a conversation, in characters (0: the full width)")}
        <NumberField min="0" max="400" value={cfg.wrap_chars ?? 80} onchange={(e) => set("wrap_chars", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{t("Emoticons")}
        <select value={cfg.emoticons ?? "emesene"} onchange={(e) => { set("emoticons", e.currentTarget.value); if (e.currentTarget.value === "emesene") loadSmileys(); }}>
          <option value="system">{t("System emoji")}</option><option value="emesene">{t("emesene (classic smileys)")}</option>
        </select>
      </label>
      <label class="check"><input type="checkbox" checked={cfg.show_time !== false} onchange={(e) => set("show_time", e.currentTarget.checked)} /> {t("Show timestamps with every message")}</label>
      <label class="check"><input type="checkbox" checked={cfg.collapse_msgs !== false} onchange={(e) => set("collapse_msgs", e.currentTarget.checked)} /> {label("&Collapse consecutive messages")}</label>
      <label class="check"><input type="checkbox" checked={cfg.gif_autoplay !== false} onchange={(e) => set("gif_autoplay", e.currentTarget.checked)} /> {t("Play GIFs by themselves")}</label>
      <label class="check"><input type="checkbox" checked={cfg.show_header !== false} onchange={(e) => set("show_header", e.currentTarget.checked)} /> {t("Show the chat header (name, topic and buttons above the conversation)")}</label>

      <h3>{t("Chat list")}</h3>
      <label class="row">{t("People and groups")}
        <select value={(store.small ? cfg.sidebar_split !== true : cfg.sidebar_split === false) ? "one" : "split"} onchange={(e) => set("sidebar_split", e.currentTarget.value === "split")}>
          <option value="split">{t("Two lists, each with its own scroll bar")}</option>
          <option value="one">{t("One list")}</option>
        </select>
      </label>
      <label class="row">{t("Sort friends and groups")}
        <select value={cfg.sidebar_sort === "alpha" ? "alpha" : "recent"} onchange={(e) => set("sidebar_sort", e.currentTarget.value)}>
          <option value="recent">{t("Last used first")}</option>
          <option value="alpha">{t("Alphabetically")}</option>
        </select>
      </label>
      <label class="check"><input type="checkbox" checked={cfg.sidebar_preview !== false} onchange={(e) => set("sidebar_preview", e.currentTarget.checked)} /> {t("Show the last message under each chat")}</label>
      <label class="check"><input type="checkbox" checked={Boolean(cfg.sidebar_right)} onchange={(e) => set("sidebar_right", e.currentTarget.checked)} /> {label("Friends and groups on the &right")}</label>
      <label class="check"><input type="checkbox" checked={store.showArchived} onchange={(e) => (store.showArchived = e.currentTarget.checked)} /> {t("Show archived chats (Ctrl+Shift+A)")}</label>
      <label class="row">{t("Groups you haven't opened for … days go under “Rarely read” (0: never)")}
        <NumberField min="0" max="365" value={cfg.rare_days ?? 28} onchange={(e) => set("rare_days", Number(e.currentTarget.value))} />
      </label>
      <p class="muted">{t("A mention or one of your keywords brings such a group back up, and so does opening it. Right-click “Rarely read” or a Discord server to mark all of its chats as read or mute them.")}</p>

      <h3>{t("Tabs")}</h3>
      <label class="check"><input type="checkbox" checked={Boolean(cfg.tabs_top)} onchange={(e) => set("tabs_top", e.currentTarget.checked)} /> {label("Tabs at the &top")}</label>
      <label class="check"><input type="checkbox" checked={!cfg.hide_home_tab} onchange={(e) => set("hide_home_tab", !e.currentTarget.checked)} /> {t("Show the MultiZilla tab")}</label>
      <label class="check"><input type="checkbox" checked={cfg.home_frequent !== false} onchange={(e) => set("home_frequent", e.currentTarget.checked)} /> {label("&Frequent chats in the MultiZilla tab")}</label>

    {:else if store.prefsPage === "themes"}
      <h2>{t("Themes")}</h2>
      <p class="muted">{t("A theme sets MultiZilla's colours. Default, Dark and Light are built in; more go in the themes folder, a folder with a theme.json each (see docs/themes.md in MultiZilla's source).")}</p>
      <div class="themes">
        {#each themeChoices as th (th.value)}
          <button class="theme" class:active={(cfg.scheme ?? "Standaard") === th.value} onclick={() => set("scheme", th.value)}>
            <span class="swatch" data-scheme={th.base} style={th.style}>
              <span class="s-tabs"></span>
              <span class="s-body"><span class="s-list"></span><span class="s-text">Aa <i>Bb</i> <b style="color: var(--accent)">●</b> <b style="color: var(--link)">link</b></span></span>
            </span>
            <span class="t-name">{th.name}</span>
            {#if th.note}<span class="muted t-note">{th.note}</span>{/if}
          </button>
        {/each}
      </div>
      {#each store.themeProblems as problem}<p class="warn">{t("Theme not loaded: {problem}", { problem })}</p>{/each}
      <div class="grid">
        <button onclick={openThemesFolder}>{t("Open the themes folder")}</button>
        <button onclick={() => store.loadThemes()}>{t("Look for new themes")}</button>
      </div>

    {:else if store.prefsPage === "notify"}
      <h2>{t("Notifications")}</h2>
      <label class="check"><input type="checkbox" checked={cfg.notify !== false} onchange={(e) => set("notify", e.currentTarget.checked)} /> {t("Notifications for private messages and mentions")}</label>
      <label class="row">{t("Groups and channels")}
        <select value={cfg.notify_groups === "all" ? "all" : "mentions"} onchange={(e) => set("notify_groups", e.currentTarget.value)}>
          <option value="mentions">{t("Only when you are mentioned")}</option>
          <option value="all">{t("Every message")}</option>
        </select>
      </label>
      {#if groupExceptions.length}
        <p class="muted">{t("These differ (right-click a group in the list to change):")}</p>
        {#each groupExceptions as [k, v]}<div class="item"><span>{store.title(k)} — {v === "all" ? t("Every message") : t("Only when you are mentioned")}</span><button onclick={() => { const m = { ...cfg.notify_chat }; delete m[k]; set("notify_chat", m); }}>{t("Remove")}</button></div>{/each}
      {/if}
      <p class="muted">{t("Several messages in a row from one chat come as one notification, with the messages in it. Muted and archived chats stay quiet.")}</p>
      <!-- Android: only the system's notifications, and no tray -->
      {#if store.mobile}
        <button onclick={() => store.notify("MultiZilla", t("This is how a notification looks.\nA second line, as from a second message."), "home", null)}>{t("Try")}</button>
      {:else}
      <label class="row">{t("Kind of notification")}
        <select value={cfg.notify_style ?? "own"} onchange={(e) => set("notify_style", e.currentTarget.value)}>
          <option value="system">{t("The system's own")}</option>
          <option value="own">{t("MultiZilla's own (a small window in the corner)")}</option>
        </select>
        <button onclick={() => store.notify("MultiZilla", t("This is how a notification looks.\nA second line, as from a second message."), "home", null)}>{t("Try")}</button>
      </label>
      <h3>{t("System tray")}</h3>
      <label class="check"><input type="checkbox" checked={Boolean(cfg.minimize_to_tray)} onchange={(e) => set("minimize_to_tray", e.currentTarget.checked)} /> {t("Minimising sends MultiZilla to the system tray")}</label>
      <label class="check"><input type="checkbox" checked={Boolean(cfg.close_to_tray)} onchange={(e) => set("close_to_tray", e.currentTarget.checked)} /> {t("Closing (X) sends MultiZilla to the system tray")}</label>
      <p class="muted">{t("The tray icon gets a red dot when there are unread messages. Click it to bring MultiZilla back; right-click for the next unread chat, notifications and quitting.")}</p>
      {/if}

    {:else if store.prefsPage === "watch"}
      <h2>{t("Keywords")}</h2>
      <p class="muted">{t("A message with one of these words is highlighted like a mention, its tab turns red and you get a notification (like ChatZilla's stalk words, /stalk).")}</p>
      <form class="add" onsubmit={(e) => { e.preventDefault(); if (word.trim() && !words.includes(word.trim())) set("stalk_words", [...words, word.trim()]); word = ""; }}>
        <input bind:value={word} placeholder={t("New keyword")} /><button>{t("Add")}</button>
      </form>
      {#each words as w}<div class="item"><span>{w}</span><button onclick={() => set("stalk_words", words.filter((x) => x !== w))}>{t("Remove")}</button></div>{/each}
      <h3>{t("Notify when online")}</h3>
      <p class="muted">{t("Right-click a friend › Notify when online, or /notify name.")}</p>
      <form class="add" onsubmit={(e) => { e.preventDefault(); if (candidates[0]) addOnline(candidates[0].key); }}>
        <input bind:value={who} placeholder={t("Name of a friend")} /><button disabled={!candidates.length}>{t("Add")}</button>
      </form>
      {#each candidates as c (c.key)}<button class="pick" onclick={() => addOnline(c.key)}>{c.title}&nbsp;<span class="muted">{c.username ? `@${c.username} · ` : ""}{netName[c.net] ?? c.net}</span></button>{/each}
      {#each online as k}<div class="item"><span>{store.title(k)}</span><button onclick={() => set("notify_online", online.filter((x) => x !== k))}>{t("Remove")}</button></div>{/each}

    {:else if store.prefsPage === "accounts"}
      <h2>{t("Networks & accounts")}</h2>
      {#each rows as r (r.key)}
        <div class="account">
          <span class="dot" class:on={r.connected}></span>
          <b>{r.network}</b>
          <span class="who">{r.who}</span>
          <span class="muted state">{r.state}</span>
          <button onclick={() => (store.prefsPage = r.page)}>{t("Manage")}</button>
          {#if r.removable}<button onclick={() => (confirming = confirming === r.key ? null : r.key)}>{t("Remove…")}</button>{/if}
        </div>
        {#if confirming === r.key}<RemoveAccount row={r} onclose={() => (confirming = null)} ondone={() => removed(r)} />{/if}
      {:else}
        <p>{t("No accounts yet.")}</p>
      {/each}
      <div class="grid"><button class="primary" onclick={() => store.openAddAccount()}>{t("Add an account…")}</button></div>
      <p class="muted">{t("Disconnecting is for a while: everything stays. Removing an account logs it out and forgets it on this computer.")}</p>

    {:else if isTg(store.prefsPage)}
      {@const net = store.prefsPage}
      {@const tgKey = `tg:${tgAccount(net) ?? ""}`}
      {@const tgRow = rowOf(tgKey)}
      <h2>{netName[net]}</h2>
      <p><span class="dot" class:on={store.netState[net]?.connected}></span> {t(store.netState[net]?.text || "not connected", store.netState[net]?.vars)}</p>
      {#if adding}
        <h3>{t("Add a Telegram account")}</h3>
        <TgLogin auth={store.authAdding} adding />
        <div class="buttons"><button onclick={stopAdding}>{store.authAdding?.step === "ready" ? t("Close") : t("Cancel")}</button></div>
      {:else if net === "tg" && loggingIn}
        <TgLogin auth={store.auth} />
      {:else}
        {#if store.identity[net] && store.netState[net]?.connected}
          <h3>{t("Logged in as")}</h3>
          <dl>
            <dt>{t("Name")}</dt><dd>{store.identity[net]?.name}</dd>
            {#if store.identity[net]?.username}<dt>{t("Username")}</dt><dd>@{store.identity[net]?.username}</dd>{/if}
            {#if store.identity[net]?.phone}<dt>{t("Phone number")}</dt><dd>{store.identity[net]?.phone}</dd>{/if}
          </dl>
        {/if}
        <h3>{t("Login")}</h3>
        {#if net !== "tg" && store.netState[net]?.text === "not logged in"}
          <p class="muted">{t("This account is logged out. Remove it and add it again to log in.")}</p>
        {/if}
        <div class="grid">
          <button onclick={() => { api.tgStart(); store.auth = store.auth ?? null; }} disabled={store.netState[net]?.connected}>{label("Co&nnect / log in…")}</button>
          {#if tgRow}
            <button onclick={() => (confirming = confirming === tgKey ? null : tgKey)}>{t("Remove account…")}</button>
          {/if}
        </div>
        {#if confirming === tgKey && tgRow}
          <RemoveAccount row={tgRow} onclose={() => (confirming = null)} ondone={() => removed(tgRow)} />
        {/if}
        <h3>{t("Accounts on this computer")}</h3>
        <div class="grid"><button onclick={startAdding}>{label("&Add account…")}</button></div>
        <p class="muted">{t("Every Telegram account on this computer is connected at the same time. Each has its own page here.")}</p>
        {#key net}<AccountExtras {net} />{/key}
      {/if}

    {:else if isDc(store.prefsPage)}
      <h2>{netName[dcNet]}</h2>
      <p><span class="dot" class:on={dcState.connected}></span> {t(dcState.text || "not connected", dcState.vars)}</p>
      {#if dcMe && dcState.connected}
        <h3>{t("Logged in as")}</h3>
        <dl>
          <dt>{t("Name")}</dt><dd>{dcMe.name}</dd>
          {#if dcMe.username}<dt>{t("Username")}</dt><dd>@{dcMe.username}</dd>{/if}
          {#if dcMe.email}<dt>{t("E-mail address")}</dt><dd>{dcMe.email}</dd>{/if}
          {#if dcMe.phone}<dt>{t("Phone number")}</dt><dd>{dcMe.phone}</dd>{/if}
        </dl>
      {/if}
      <h3>{t("Login")}</h3>
      <div class="grid">
        <button onclick={() => api.dcStart(dcNet).catch((e) => store.error(String(e)))}>{dcState.connected ? label("Log in &again…") : label("&Log in…")}</button>
        {#if rowOf(dcNet)}<button onclick={() => (confirming = confirming === dcNet ? null : dcNet)}>{t("Remove account…")}</button>{/if}
      </div>
      {#if confirming === dcNet && rowOf(dcNet)}
        {@const row = rowOf(dcNet)!}
        <RemoveAccount {row} onclose={() => (confirming = null)} ondone={() => removed(row)} />
      {/if}
      <p class="muted">{t("Every Discord account is connected at the same time. Add one more with MultiZilla › Add an account… › Discord.")}</p>
      <p class="muted">{t("MultiZilla uses the real Discord web app for this. Discord doesn't allow that and can block your account for it.")}</p>
      <h3>{t("Connection")}</h3>
      <label class="check"><input type="checkbox" checked={dcDirect} onchange={(e) => setDcDirect(e.currentTarget.checked)} /> {t("Connect directly, without the Discord web app (experimental)")}</label>
      <p class="muted">{t("Uses far less memory: the Discord page only opens to log in, for a captcha or for a call. Discord may notice sooner that this isn't its own app, and ask for a captcha or verification, or block the account.")}</p>
      <h3>{t("Discord window")}</h3>
      <button onclick={() => api.dcShow(dcNet).catch((e) => store.error(String(e)))}>{label("Show the Discord &window")}</button>
      <p class="muted">{t("The Discord page MultiZilla runs in the background, for a captcha or a warning from Discord.")}</p>
      {#key dcNet}<AccountExtras net={dcNet} />{/key}

    {:else if store.prefsPage === "irc"}
      <h2>IRC</h2>
      <p class="muted">{t("The network ChatZilla was made for. Add a server with your nickname and the channels to join; a password logs in with SASL (Libera.Chat, OFTC, …).")}</p>
      {#each ircServers as s, i}
        <fieldset class="irc">
          <legend>{s.name || s.host || t("New server")}</legend>
          <label class="row">{t("Name")}<input bind:value={s.name} placeholder="Libera" /></label>
          <label class="row">{t("Server")}<input bind:value={s.host} placeholder="irc.libera.chat" /></label>
          <label class="row">{t("Port")}<NumberField min="1" max="65535" bind:value={s.port} /></label>
          <label class="check"><input type="checkbox" bind:checked={s.tls} onchange={() => (s.port = s.tls ? 6697 : 6667)} /> {t("Secure connection (TLS)")}</label>
          <label class="row">{t("Nickname")}<input bind:value={s.nick} /></label>
          <label class="row">{t("Real name")}<input bind:value={s.realname} placeholder="MultiZilla" /></label>
          <label class="row">{t("Password (SASL, optional)")}<input type="password" bind:value={s.password} autocomplete="off" /></label>
          <label class="row">{t("Channels")}<input bind:value={s.channelsText} placeholder="#multizilla, #rust" /></label>
          {#if savedIrc(s)}
            {@const r = savedIrc(s)!}
            <button onclick={() => (confirming = confirming === r.key ? null : r.key)}>{t("Remove server…")}</button>
            {#if confirming === r.key}<RemoveAccount row={r} onclose={() => (confirming = null)} ondone={() => removed(r)} />{/if}
          {:else}
            <button onclick={() => (ircServers = ircServers.filter((_, j) => j !== i))}>{t("Remove")}</button>
          {/if}
        </fieldset>
      {/each}
      <div class="grid">
        <DropList text={t("Add a server…")} onpick={addIrc} groups={[
          { label: "", items: [{ value: "-", text: t("Another server (fill in yourself)") }] },
          { label: t("Networks"), items: IRC_NETWORKS.map((n) => ({ value: n.name, text: `${n.name} · ${n.host}` })) },
        ]} />
        <button class="primary" onclick={saveIrc}>{t("Save and connect")}</button>
        <button onclick={() => api.ircStop().catch((e) => store.error(String(e)))} disabled={!store.netState.irc.connected}>{t("Disconnect")}</button>
      </div>
      <p class="muted">{t("More networks, with how many people use them and their busiest channels:")}
        <a href={IRC_DIRECTORY} onclick={(e) => { e.preventDefault(); openUrl(IRC_DIRECTORY).catch((err) => store.error(String(err))); }}>irc.dbase.in.rs</a></p>
      <label class="check"><input type="checkbox" checked={Boolean(cfg.irc_joins)} onchange={(e) => set("irc_joins", e.currentTarget.checked)} /> {t("Show who joins and leaves a channel")}</label>
      {#if store.windows}
        <label class="check"><input type="checkbox" checked={ircLinks} onchange={(e) => switchIrcLinks(e.currentTarget.checked)} /> {t("Open irc:// links (IRC channels on web pages) with MultiZilla")}</label>
      {/if}
      <p class="muted">{t("In an IRC chat: /join #channel, /part, /nick name, /msg nick text, /me does something, /quote sends a raw line.")}</p>
    {:else if pagePlugin}
      {@const p = pagePlugin}
      <h2>{p.name}{p.version && !p.builtin ? ` ${p.version}` : ""}</h2>
      {#if p.description}<p>{t(p.description)}</p>{/if}
      {#if p.type === "feature"}
        {#if p.watch_messages}<p class="warn">{t("Reads every new message, on every network.")}</p>{/if}
        {#if p.commands.length}
          <h3>{t("Commands")}</h3>
          {#each p.commands as c (c.name)}<div><code>/{c.name}</code>{#if c.help} — {c.help}{/if}</div>{/each}
        {/if}
      {/if}
      <p class="muted">{t(store.netState[p.id]?.text || "not connected", store.netState[p.id]?.vars)}{#if store.identity[p.id]} · {store.identity[p.id]?.name}{/if}</p>
      <!-- a login the plugin leads (Signal's QR code), also when it started by itself -->
      {#if store.pluginLogin[p.id]}<LoginStep step={store.pluginLogin[p.id]!} />{/if}
      {#if p.new}
        <div class="new">
          <p><b>{t("New: not activated yet.")}</b> {t("Only activate plugins that you trust. A plugin is a program that can do on this computer whatever you can.")}</p>
          <p class="muted">{t("Folder: {path}", { path: p.dir })}</p>
          <button class="primary" onclick={async () => { await store.decidePlugin(p, true); pluginOn[p.id] = p.enabled; }}>{t("Activate")}</button>
        </div>
      {/if}
      <label class="check"><input type="checkbox" bind:checked={pluginOn[p.id]} /> {t("On")}</label>
      {#each p.settings as f (f.key)}
        {#if f.type === "checkbox"}
          <label class="check"><input type="checkbox" checked={Boolean(pluginValues[p.id][f.key])} onchange={(e) => (pluginValues[p.id][f.key] = e.currentTarget.checked)} /> {t(f.label ?? f.key)}</label>
        {:else}
          <label class="row" title={f.help ? t(f.help) : ""}>{t(f.label ?? f.key)}
            <input type={f.type === "password" ? "password" : f.type === "number" ? "number" : "text"} autocomplete="off"
              value={String(pluginValues[p.id][f.key] ?? "")}
              oninput={(e) => (pluginValues[p.id][f.key] = f.type === "number" ? Number(e.currentTarget.value) : e.currentTarget.value)} />
          </label>
        {/if}
      {/each}
      <div class="grid">
        <button class="primary" onclick={() => savePlugin(p.id)}>{pluginOn[p.id] ? t("Save and (re)start") : t("Save")}</button>
        <button onclick={() => api.pluginStop(p.id).catch((e) => store.error(String(e)))} disabled={!store.netState[p.id]?.connected && !p.running}>{t("Disconnect")}</button>
        {#if rowOf(`plugin:${p.id}`)?.removable}
          <button onclick={() => (confirming = confirming === `plugin:${p.id}` ? null : `plugin:${p.id}`)}>{t("Remove account…")}</button>
        {/if}
      </div>
      {#if confirming === `plugin:${p.id}` && rowOf(confirming)}
        {@const r = rowOf(confirming)!}
        <RemoveAccount row={r} onclose={() => (confirming = null)} ondone={() => removed(r)} />
      {/if}
      <!-- your profile, privacy and sessions there, where the plugin can (plugin.json "can":
           "profile", "privacy", "sessions": Signal, Matrix) -->
      {#if ["profile", "privacy", "sessions", "blocked"].some((c) => store.pluginCan(p.id, c))}{#key p.id}<AccountExtras net={p.id} />{/key}{/if}
    {:else if store.prefsPage === "plugins"}
      <h2>{t("Plugins")}</h2>
      <p class="muted">{t("A plugin adds a chat network or extra functionality. Each plugin is a folder with a plugin.json in the plugins folder; MultiZilla finds new ones when it starts.")}</p>
      <!-- every network is a plugin: Telegram, Discord and IRC have pages of their own -->
      {#each [["network", t("Networks")], ["feature", t("Extra functionality")]] as [kind, heading] (kind)}
        {@const list = store.plugins.filter((x) => !x.account_of && (x.type ?? "network") === kind)}
        <h3>{heading}</h3>
        {#each list as p (p.id)}
          <div class="plugrow">
          <!-- every plugin can be switched off, the built-in ones too: it then doesn't start -->
          <input type="checkbox" checked={p.enabled} title={p.enabled ? t("On: click to switch it off") : t("Off: click to switch it on")}
            aria-label={t("{name} on", { name: p.name })}
            onchange={async (e) => { const on = e.currentTarget.checked; await store.decidePlugin(p, on); pluginOn[p.id] = p.enabled; }} />
          <button class="overview" onclick={() => (store.prefsPage = pluginPage(p.id))}>
            <span class="dot" class:on={kind === "feature" ? p.running : store.netState[p.id]?.connected}></span>
            <b>{p.name}</b>{#if p.origin !== "user"}<span class="muted">{t("built in")}</span>{:else if p.new}<span class="muted">{t("new, not activated yet")}</span>{:else if p.version}<span class="muted">{p.version}</span>{/if}
            <span>{!p.enabled ? t("Off") : kind === "feature" ? t("On") : t(store.netState[p.id]?.text || "not connected", store.netState[p.id]?.vars)}</span>
          </button>
          </div>
        {:else}
          <p class="muted">{kind === "feature" ? t("None yet: a plugin with “type”: “feature” in its plugin.json adds commands or reacts to new messages.") : t("No plugins found.")}</p>
        {/each}
      {/each}
      <div class="grid">
        <button onclick={openPluginFolder}>{t("Open the plugins folder")}</button>
      </div>
      <p class="muted">{t("Writing a plugin: see docs/plugins/README.md in MultiZilla's source. A plugin is a program of its own, in any language, that talks to MultiZilla in JSON lines.")}</p>
    {/if}
  </section>
  {/if}
</div>

<style>
  /* one fixed size, whatever the page: only the page scrolls when it is longer */
  .prefs { flex: 1; min-width: 0; display: grid; grid-template-columns: 190px minmax(0, 1fr); grid-template-rows: minmax(0, 1fr); background: var(--panel); }
  .tree { overflow-y: auto; border-right: 1px solid var(--sep); padding: 6px 0; background: var(--list-bg); }
  .tree button { display: flex; gap: 6px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 5px 10px; }
  .tree button.active { background: var(--select); font-weight: 600; }
  .page { padding: 8px 18px 16px; overflow-y: auto; min-height: 0; }
  h2 { margin: 6px 0 12px; }
  h3 { margin: 16px 0 6px; font-size: 1rem; border-bottom: 1px solid var(--sep); padding-bottom: 3px; }
  /* Themes: a small picture of each, in its own colours */
  .themes { display: grid; grid-template-columns: repeat(auto-fill, minmax(170px, 1fr)); gap: 10px; margin: 8px 0 12px; }
  .theme { display: flex; flex-direction: column; align-items: stretch; gap: 4px; padding: 6px; text-align: left; }
  .theme.active { outline: 2px solid var(--accent); }
  .swatch { display: flex; flex-direction: column; height: 70px; border: 1px solid var(--sep); background: var(--bg); color: var(--fg); overflow: hidden; }
  .s-tabs { height: 12px; background: var(--tabbar); border-bottom: 1px solid var(--sep); }
  .s-body { flex: 1; display: flex; }
  .s-list { width: 34%; background: var(--list-bg); border-right: 1px solid var(--sep); }
  .s-text { flex: 1; padding: 6px; font-size: 0.85em; }
  .t-name { font-weight: 600; }
  .t-note { font-size: 0.85em; }
  .row { display: grid; grid-template-columns: 1fr 230px; align-items: center; gap: 10px; margin: 6px 0; }
  .check { display: flex; gap: 6px; align-items: center; margin: 6px 0; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; margin-top: 6px; }
  /* Networks & accounts: one account a row, its buttons at the right */
  .account { display: flex; gap: 8px; align-items: center; padding: 6px 4px; border-bottom: 1px solid var(--sep); }
  .account .who { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .account .state { white-space: nowrap; }
  .account button { padding: 2px 10px; }
  /* a plugin that nobody activated yet: hard to miss, above its settings */
  .warn { color: var(--error); }
  .new { border: 1px solid var(--attention); background: var(--strip); border-radius: 4px; padding: 4px 10px 8px; margin: 6px 0; }
  .new p { margin: 4px 0; }
  .buttons { display: flex; gap: 6px; justify-content: flex-end; margin-top: 10px; }
  select { width: 100%; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 3px 16px; margin: 4px 0; }
  dt { color: var(--list-off); }
  dd { margin: 0; user-select: text; }
  .dot { display: inline-block; width: 9px; height: 9px; border-radius: 50%; background: var(--list-off); }
  .dot.on { background: #2ea043; }
  .add { display: flex; gap: 6px; margin: 6px 0; }
  .add input { flex: 1; }
  .pick { display: block; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 3px 8px; }
  .pick:hover { background: var(--select); }
  .irc { border: 1px solid var(--sep); border-radius: 4px; margin: 8px 0; padding: 4px 10px 8px; }
  .irc legend { font-weight: 600; padding: 0 4px; }
  .item { display: flex; justify-content: space-between; align-items: center; padding: 3px 0; border-bottom: 1px solid var(--sep); }
  .plugrow { display: flex; gap: 6px; align-items: center; }
  .plugrow .overview { flex: 1; min-width: 0; }
  .overview { display: flex; gap: 8px; align-items: center; width: 100%; text-align: left; margin: 6px 0; padding: 8px 10px; }

  /* a phone: one column; the list of pages with fingertip-sized rows, a label above its field */
  .prefs.narrow { grid-template-columns: minmax(0, 1fr); }
  .narrow .tree { border-right: 0; padding: 0; }
  .narrow .tree button { padding-top: 12px; padding-bottom: 12px; border-bottom: 1px solid var(--sep); }
  .narrow .tree button::after { content: "›"; margin-left: auto; color: var(--list-off); }
  .narrow .page { padding: 4px 12px 24px; }
  .back { border: 0; background: none; padding: 8px 0 2px; color: var(--link); }
  .narrow .row { grid-template-columns: minmax(0, 1fr); gap: 4px; margin: 10px 0; }
  .narrow .row > :global(:not(button):not(.number)) { width: 100%; box-sizing: border-box; }
  .narrow .row > button { justify-self: start; }
  .narrow .grid { grid-template-columns: minmax(0, 1fr); }
  .narrow .check { align-items: flex-start; margin: 10px 0; }
  .narrow .check input { margin-top: 2px; flex: none; }
  /* an account: network and name, its state, then its buttons, each on a line */
  .narrow .account { flex-wrap: wrap; row-gap: 4px; padding: 8px 4px; }
  .narrow .account .state { flex-basis: 100%; white-space: normal; }
  .narrow .account button { padding: 4px 12px; }
  :global(.mobile) .check, :global(.mobile) .narrow .check { align-items: center; margin: 2px 0; }
  :global(.mobile) .narrow .check input { margin-top: 0; }
  :global(.mobile) .tree button { min-height: 50px; }
  :global(.mobile) .buttons, :global(.mobile) .item { flex-wrap: wrap; gap: 8px; }
  .narrow .themes { grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); }
  .narrow .irc { padding: 4px 8px 8px; }
</style>
