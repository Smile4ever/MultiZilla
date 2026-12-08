<script lang="ts">
  // Preferences: categories on the left (General; Accounts › Telegram, Discord), the page
  // on the right. Logging in, adding an account and switching happen in the page itself.
  import { api, netName, type NetId } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { label, languages, setLanguage, t } from "../lib/i18n.svelte";
  import TgLogin from "./TgLogin.svelte";
  import AccountExtras from "./AccountExtras.svelte";
  import DropList from "./DropList.svelte";
  import RemoveAccount from "./RemoveAccount.svelte";
  import { accountRows, ircId, type AccountRow } from "../lib/accounts";
  import { loadSmileys } from "../lib/emoticons";
  import { openPath, openUrl } from "@tauri-apps/plugin-opener";
  import { IRC_DIRECTORY, IRC_NETWORKS } from "../lib/ircnetworks";

  const pages = $derived<[string, string, number][]>([
    ["general", t("General"), 0],
    ["notify", t("Notifications"), 0],
    ["watch", t("Keywords"), 0],
    ["accounts", t("Networks & accounts"), 0],
    ["tg", "Telegram", 1],
    ["dc", "Discord", 1],
    ["irc", "IRC", 1],
    ...store.extraPlugins.map((p): [string, string, number] => [`plugin:${p.id}`, p.name, 1]),
    ["plugins", t("Plugins"), 0],
  ]);
  let adding = $state(false);
  const cfg = store.config;
  const set = (k: string, v: unknown) => store.setConfig({ [k]: v });

  const accounts = $derived<string[]>((store.config.accounts as string[]) ?? [""]);
  const labels = $derived<Record<string, string>>((store.config.account_labels as Record<string, string>) ?? {});
  const accountLabel = (a: string) => labels[a] ? (a ? `${labels[a]}  (${a})` : labels[a]) : a || t("Not logged in yet");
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
  type IrcServer = { name: string; host: string; port: number; tls: boolean; nick: string; password: string; channelsText: string };
  let ircServers = $state<IrcServer[]>(((store.config.irc_servers as Record<string, unknown>[]) ?? []).map((s) => ({
    name: String(s.name ?? ""), host: String(s.host ?? ""), port: Number(s.port ?? 6697), tls: s.tls !== false,
    nick: String(s.nick ?? ""), password: String(s.password ?? ""), channelsText: ((s.channels as string[]) ?? []).join(", "),
  })));
  // a network from the list (or an empty server to fill in yourself) as a new server
  function addIrc(name: string) {
    const n = IRC_NETWORKS.find((x) => x.name === name);
    const nick = store.identity.tg?.username || "";
    ircServers = [...ircServers, n
      ? { name: n.name, host: n.host, port: n.port, tls: n.tls, nick, password: "", channelsText: "" }
      : { name: "", host: "", port: 6697, tls: true, nick, password: "", channelsText: "" }];
  }
  async function saveIrc() {
    const list = ircServers.filter((s) => s.host.trim()).map((s) => ({
      name: s.name.trim(), host: s.host.trim(), port: Number(s.port) || (s.tls ? 6697 : 6667), tls: s.tls, nick: s.nick.trim(),
      password: s.password, channels: s.channelsText.split(/[,\s]+/).map((c) => c.trim()).filter(Boolean).map((c) => (/^[#&]/.test(c) ? c : `#${c}`)),
    }));
    // servers on means IRC on (as if chosen in the wizard), none means off
    const networks = list.length ? [...new Set([...store.networks, "irc" as NetId])] : store.networks.filter((n) => n !== "irc");
    await store.setConfig({ irc_servers: list, networks });
    store.networks = networks;
    try {
      if (list.length) await api.ircStart();
      else await api.ircStop();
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
  let confirming = $state<string | null>(null);
  /** after a removal: this page forgets it too */
  function removed(row: AccountRow) {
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
  async function switchTo(a: string) {
    if (a === (store.config.account ?? "")) return;
    store.config.account = a;
    await api.tgSwitch(a);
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
  const online = $derived<string[]>((store.config.notify_online as string[]) ?? []);
  // groups whose notifications differ from the general choice
  const groupExceptions = $derived(Object.entries((store.config.notify_chat as Record<string, string> | undefined) ?? {}));
</script>

<div class="prefs">
  <nav class="tree">
    {#each pages as [key, name, depth]}
      <button class:active={store.prefsPage === key} style:padding-left="{10 + depth * 16}px" onclick={() => (store.prefsPage = key)}>
        {#if key === "tg" || key === "dc" || key === "irc" || key.startsWith("plugin:")}<span class="dot" class:on={store.netState[netOfPage(key)]?.connected}></span>{/if}{name}
      </button>
    {/each}
  </nav>

  <section class="page">
    {#if store.prefsPage === "general"}
      <h2>{t("General")}</h2>
      <label class="row">{t("Language")}
        <select value={cfg.language ?? "en"} onchange={(e) => lang(e.currentTarget.value)}>
          {#each languages as [code, name]}<option value={code}>{code === "auto" ? t(name) : name}</option>{/each}
        </select>
      </label>
      <label class="row">{label("Colour sc&heme")}
        <select value={cfg.scheme ?? "Standaard"} onchange={(e) => set("scheme", e.currentTarget.value)}>
          <option value="Standaard">{t("Default")}</option><option value="Donker">{t("Dark")}</option><option value="Licht">{t("Light")}</option>
        </select>
      </label>
      <label class="row">{t("Text size (10 = normal):")}
        <input type="number" min="7" max="20" value={cfg.font_size ?? 10} onchange={(e) => set("font_size", Number(e.currentTarget.value))} />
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
      <label class="row">{t("Double-click on a tab:")}
        <select value={cfg.tab_dblclick ?? "none"} onchange={(e) => set("tab_dblclick", e.currentTarget.value)}>
          <option value="none">{t("Nothing (like ChatZilla)")}</option><option value="close">{t("Close tab")}</option><option value="read">{t("Mark as read")}</option>
        </select>
      </label>
      <label class="row">{t("Close a tab you opened and did nothing in after … minutes (0: never)")}
        <input type="number" min="0" max="1440" value={cfg.tab_untouched_minutes ?? 10} onchange={(e) => set("tab_untouched_minutes", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{t("Close a tab you haven't looked at for … minutes (0: never)")}
        <input type="number" min="0" max="10080" value={cfg.tab_idle_minutes ?? 60} onchange={(e) => set("tab_idle_minutes", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{t("Friends: people you sent something in the last … days")}
        <input type="number" min="1" max="365" value={cfg.friend_days ?? 14} onchange={(e) => set("friend_days", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{t("Longest line in a conversation, in characters (0: the full width)")}
        <input type="number" min="0" max="400" value={cfg.wrap_chars ?? 80} onchange={(e) => set("wrap_chars", Number(e.currentTarget.value))} />
      </label>
      <label class="check"><input type="checkbox" checked={cfg.gif_autoplay !== false} onchange={(e) => set("gif_autoplay", e.currentTarget.checked)} /> {t("Play GIFs by themselves")}</label>
      <label class="row">{t("Emoticons")}
        <select value={cfg.emoticons ?? "system"} onchange={(e) => { set("emoticons", e.currentTarget.value); if (e.currentTarget.value === "emesene") loadSmileys(); }}>
          <option value="system">{t("System emoji")}</option><option value="emesene">{t("emesene (classic smileys)")}</option>
        </select>
      </label>
      {#each [["show_time", /* i18n */ "Show timestamps with every message"], ["collapse_msgs", /* i18n */ "&Collapse consecutive messages"], ["keep_deleted", /* i18n */ "Keep messages others delete, in light grey"], ["auto_open_private", /* i18n */ "Open new private conversations in a tab automatically"], ["spell_check", /* i18n */ "Check spelling while typing"], ["sidebar_right", /* i18n */ "Friends and groups on the &right"]] as [k, text]}
        <label class="check"><input type="checkbox" checked={Boolean(cfg[k] ?? (k === "show_time" || k === "collapse_msgs"))} onchange={(e) => set(k, e.currentTarget.checked)} /> {label(text)}</label>
      {/each}
      <label class="check"><input type="checkbox" checked={cfg.keep_history !== false} onchange={(e) => set("keep_history", e.currentTarget.checked)} /> {t("Keep IRC and Matrix messages on this computer (the last 500 of each chat)")}</label>
      <label class="row">{t("Sort friends and groups")}
        <select value={cfg.sidebar_sort === "alpha" ? "alpha" : "recent"} onchange={(e) => set("sidebar_sort", e.currentTarget.value)}>
          <option value="recent">{t("Last used first")}</option>
          <option value="alpha">{t("Alphabetically")}</option>
        </select>
      </label>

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
      <label class="row">{t("Kind of notification")}
        <select value={cfg.notify_style ?? "system"} onchange={(e) => set("notify_style", e.currentTarget.value)}>
          <option value="system">{t("The system's own")}</option>
          <option value="own">{t("MultiZilla's own (a small window in the corner)")}</option>
        </select>
        <button onclick={() => store.notify("MultiZilla", t("This is how a notification looks.\nA second line, as from a second message."), "home", null)}>{t("Try")}</button>
      </label>
      <h3>{t("System tray")}</h3>
      <label class="check"><input type="checkbox" checked={Boolean(cfg.minimize_to_tray)} onchange={(e) => set("minimize_to_tray", e.currentTarget.checked)} /> {t("Minimising sends MultiZilla to the system tray")}</label>
      <label class="check"><input type="checkbox" checked={Boolean(cfg.close_to_tray)} onchange={(e) => set("close_to_tray", e.currentTarget.checked)} /> {t("Closing (X) sends MultiZilla to the system tray")}</label>
      <p class="muted">{t("The tray icon gets a red dot when there are unread messages. Click it to bring MultiZilla back; right-click for the next unread chat, notifications and quitting.")}</p>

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

    {:else if store.prefsPage === "tg"}
      <h2>Telegram</h2>
      <p><span class="dot" class:on={store.netState.tg.connected}></span> {t(store.netState.tg.text || "not connected")}</p>
      {#if adding}
        <h3>{t("Add a Telegram account")}</h3>
        <TgLogin auth={store.authAdding} adding />
        <div class="buttons"><button onclick={stopAdding}>{store.authAdding?.step === "ready" ? t("Close") : t("Cancel")}</button>
          {#if store.authAdding?.step === "ready"}<button class="primary" onclick={() => { switchTo(store.authAdding?.info ?? ""); stopAdding(); }}>{label("&Switch now")}</button>{/if}
        </div>
      {:else if loggingIn}
        <TgLogin auth={store.auth} />
      {:else}
        {#if store.identity.tg && store.netState.tg.connected}
          <h3>{t("Logged in as")}</h3>
          <dl>
            <dt>{t("Name")}</dt><dd>{store.identity.tg.name}</dd>
            {#if store.identity.tg.username}<dt>{t("Username")}</dt><dd>@{store.identity.tg.username}</dd>{/if}
            {#if store.identity.tg.phone}<dt>{t("Phone number")}</dt><dd>{store.identity.tg.phone}</dd>{/if}
          </dl>
        {/if}
        <h3>{t("Login")}</h3>
        <div class="grid">
          <button onclick={() => { api.tgStart(); store.auth = store.auth ?? null; }} disabled={store.netState.tg.connected}>{label("Co&nnect / log in…")}</button>
          {#if rowOf(`tg:${store.config.account ?? ""}`)}
            <button onclick={() => (confirming = confirming === `tg:${store.config.account ?? ""}` ? null : `tg:${store.config.account ?? ""}`)}>{t("Remove account…")}</button>
          {/if}
        </div>
        {#if confirming === `tg:${store.config.account ?? ""}` && rowOf(confirming)}
          <RemoveAccount row={rowOf(confirming)!} onclose={() => (confirming = null)} />
        {/if}
        <h3>{t("Accounts on this computer")}</h3>
        <select value={store.config.account ?? ""} onchange={(e) => switchTo(e.currentTarget.value)}>
          {#each accounts as a}<option value={a}>{accountLabel(a)}</option>{/each}
        </select>
        <div class="grid"><button onclick={startAdding}>{label("&Add account…")}</button></div>
        <p class="muted">{t("Another account on this computer is removed in Networks & accounts.")}</p>
        <AccountExtras net="tg" />
      {/if}

    {:else if store.prefsPage === "dc"}
      <h2>Discord</h2>
      <p><span class="dot" class:on={store.netState.dc.connected}></span> {t(store.netState.dc.text || "not connected")}</p>
      {#if store.identity.dc && store.netState.dc.connected}
        <h3>{t("Logged in as")}</h3>
        <dl>
          <dt>{t("Name")}</dt><dd>{store.identity.dc.name}</dd>
          {#if store.identity.dc.username}<dt>{t("Username")}</dt><dd>@{store.identity.dc.username}</dd>{/if}
          {#if store.identity.dc.email}<dt>{t("E-mail address")}</dt><dd>{store.identity.dc.email}</dd>{/if}
          {#if store.identity.dc.phone}<dt>{t("Phone number")}</dt><dd>{store.identity.dc.phone}</dd>{/if}
        </dl>
      {/if}
      <h3>{t("Login")}</h3>
      <div class="grid">
        <button onclick={() => api.dcStart().catch((e) => store.error(String(e)))}>{store.netState.dc.connected ? label("Log in &again…") : label("&Log in…")}</button>
        {#if rowOf("dc")}<button onclick={() => (confirming = confirming === "dc" ? null : "dc")}>{t("Remove account…")}</button>{/if}
      </div>
      {#if confirming === "dc" && rowOf("dc")}<RemoveAccount row={rowOf("dc")!} onclose={() => (confirming = null)} />{/if}
      <p class="muted">{t("MultiZilla uses the real Discord web app for this. Discord doesn't allow that and can block your account for it.")}</p>
      <h3>{t("Discord window")}</h3>
      <button onclick={() => api.dcShow()}>{label("Show the Discord &window")}</button>
      <p class="muted">{t("The Discord page MultiZilla runs in the background, for a captcha or a warning from Discord.")}</p>
      <AccountExtras net="dc" />

    {:else if store.prefsPage === "irc"}
      <h2>IRC</h2>
      <p class="muted">{t("The network ChatZilla was made for. Add a server with your nickname and the channels to join; a password logs in with SASL (Libera.Chat, OFTC, …).")}</p>
      {#each ircServers as s, i}
        <fieldset class="irc">
          <legend>{s.name || s.host || t("New server")}</legend>
          <label class="row">{t("Name")}<input bind:value={s.name} placeholder="Libera" /></label>
          <label class="row">{t("Server")}<input bind:value={s.host} placeholder="irc.libera.chat" /></label>
          <label class="row">{t("Port")}<input type="number" min="1" max="65535" bind:value={s.port} /></label>
          <label class="check"><input type="checkbox" bind:checked={s.tls} onchange={() => (s.port = s.tls ? 6697 : 6667)} /> {t("Secure connection (TLS)")}</label>
          <label class="row">{t("Nickname")}<input bind:value={s.nick} /></label>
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
      <p class="muted">{t("In an IRC chat: /join #channel, /part, /nick name, /msg nick text, /me does something, /quote sends a raw line.")}</p>
    {:else if store.prefsPage.startsWith("plugin:") && store.extraPlugins.some((x) => `plugin:${x.id}` === store.prefsPage)}
      {@const p = store.extraPlugins.find((x) => `plugin:${x.id}` === store.prefsPage)!}
      <h2>{p.name}{p.version && !p.builtin ? ` ${p.version}` : ""}</h2>
      {#if p.description}<p>{t(p.description)}</p>{/if}
      <p class="muted">{t(store.netState[p.id]?.text || "not connected", store.netState[p.id]?.vars)}{#if store.identity[p.id]} · {store.identity[p.id]?.name}{/if}</p>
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
    {:else if store.prefsPage === "plugins"}
      <h2>{t("Plugins")}</h2>
      <p class="muted">{t("A plugin adds a chat network. Each plugin is a folder with a plugin.json in the plugins folder; MultiZilla finds new ones when it starts.")}</p>
      {#each store.extraPlugins as p (p.id)}
        <button class="overview" onclick={() => (store.prefsPage = `plugin:${p.id}`)}>
          <span class="dot" class:on={store.netState[p.id]?.connected}></span>
          <b>{p.name}</b>{#if p.builtin}<span class="muted">{t("built in")}</span>{:else if p.new}<span class="muted">{t("new, not activated yet")}</span>{/if}
          <span>{t(store.netState[p.id]?.text || "not connected")}</span>
        </button>
      {:else}
        <p>{t("No plugins found.")}</p>
      {/each}
      <div class="grid">
        <button onclick={openPluginFolder}>{t("Open the plugins folder")}</button>
      </div>
      <p class="muted">{t("Writing a plugin: see docs/plugins.md in MultiZilla's source. A plugin is a program of its own, in any language, that talks to MultiZilla in JSON lines.")}</p>
    {/if}
  </section>
</div>

<style>
  /* one fixed size, whatever the page: only the page scrolls when it is longer */
  .prefs { flex: 1; min-width: 0; display: grid; grid-template-columns: 190px minmax(0, 1fr); grid-template-rows: minmax(0, 1fr); background: var(--panel); }
  .tree { overflow-y: auto; border-right: 1px solid var(--sep); padding: 6px 0; background: var(--list-bg); }
  .tree button { display: flex; gap: 6px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 5px 10px; }
  .tree button.active { background: var(--select); font-weight: 600; }
  .page { padding: 8px 18px 16px; overflow-y: auto; min-height: 0; }
  h2 { margin: 6px 0 12px; }
  h3 { margin: 16px 0 6px; font-size: 13px; border-bottom: 1px solid var(--sep); padding-bottom: 3px; }
  .row { display: grid; grid-template-columns: 1fr 230px; align-items: center; gap: 10px; margin: 6px 0; }
  .check { display: flex; gap: 6px; align-items: center; margin: 6px 0; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; margin-top: 6px; }
  /* Networks & accounts: one account a row, its buttons at the right */
  .account { display: flex; gap: 8px; align-items: center; padding: 6px 4px; border-bottom: 1px solid var(--sep); }
  .account .who { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .account .state { white-space: nowrap; }
  .account button { padding: 2px 10px; }
  /* a plugin that nobody activated yet: hard to miss, above its settings */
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
  .overview { display: flex; gap: 8px; align-items: center; width: 100%; text-align: left; margin: 6px 0; padding: 8px 10px; }
</style>
