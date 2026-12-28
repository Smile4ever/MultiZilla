<script lang="ts">
  // Add an account, of any kind: Telegram (the first one, or one more), Discord, an IRC
  // network from the list (or any server), or any plugin with a login (Matrix, Signal, one in
  // the plugins folder). A plugin's form is made from its plugin.json ("settings" and
  // "login", docs/plugins/README.md): nothing here knows a plugin by name. Each with only
  // what it needs, connected at once. The dialog stays until it is connected, and shows
  // what goes wrong in the dialog itself.
  import { onDestroy } from "svelte";
  import NumberField from "./NumberField.svelte";
  import { api, netName, type LoginWay, type NetId, type PluginInfo, type PluginSetting } from "../lib/api";
  import { store, HOME } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { errText } from "../lib/actions";
  import { IRC_DIRECTORY, IRC_NETWORKS, type IrcNetwork } from "../lib/ircnetworks";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import TgLogin from "./TgLogin.svelte";
  import RemoveAccount from "./RemoveAccount.svelte";
  import LoginStep from "./LoginStep.svelte";
  import { accountRows, pluginHasAccount } from "../lib/accounts";

  type Choice = { kind: "ircpick" } | { kind: "irc"; net: IrcNetwork | null } | { kind: "tg" } | { kind: "dc" } | { kind: "plugin"; id: string };
  let choice = $state<Choice | null>(null);
  let find = $state("");
  // every network plugin beyond Telegram, Discord and IRC (Matrix, Signal, the plugins folder),
  // not its extra accounts ("matrix-2"): those come from "one more account"
  const bases = store.extraPlugins.filter((p) => !p.account_of);
  const found = (name: string) => !find.trim() || name.toLowerCase().includes(find.trim().toLowerCase());

  const servers = () => (store.config.irc_servers as Record<string, unknown>[]) ?? [];
  // IRC: a nickname you used before, or your Telegram/Discord user name
  let nick = $state(String(servers()[0]?.nick ?? (store.identity.tg?.username || store.identity.dc?.username || "")));
  let channels = $state("");
  let host = $state("");
  let port = $state(6697);
  let tls = $state(true);
  let password = $state("");
  // a plugin: its accounts ("matrix", "matrix-2", …), and which one the form is for
  const base = $derived(choice?.kind === "plugin" ? store.plugins.find((p) => p.id === (choice as { id: string }).id) ?? null : null);
  const inFamily = (p: PluginInfo, of: string) => p.id === of || p.account_of === of;
  const hasAccount = (p: PluginInfo) => p.enabled && pluginHasAccount(p);
  const accounts = $derived(base ? store.plugins.filter((p) => inFamily(p, base.id) && hasAccount(p)) : []);
  const who = (p: PluginInfo) => store.identity[p.id]?.username || store.identity[p.id]?.name || String(p.values.user || p.name);
  let slot = $state("");
  // there is one already: ask what to do (one more, or start over)
  let ask = $state(false);
  let removing = $state<string | null>(null);
  let busy = $state(false);
  // the form: a value per setting
  let form = $state<Record<string, unknown>>({});
  const empty = (f: PluginSetting) => (f.type === "checkbox" ? false : f.type === "number" ? 0 : "");
  function fill(p: PluginInfo, keep: boolean) {
    form = Object.fromEntries(p.settings.map((f) => [f.key, (keep ? p.values[f.key] : undefined) ?? f.default ?? empty(f)]));
  }
  // the ways of logging in, each with the fields it shows first (one way with every setting
  // when plugin.json says nothing)
  const ways = $derived.by(() => {
    if (!base) return [];
    const list: LoginWay[] = base.login?.ways?.length ? base.login.ways : [{ label: "Connect", fields: base.settings.map((f) => f.key) }];
    const shown = new Set<string>();
    return list.map((w) => {
      const own = (w.fields ?? []).filter((k) => !shown.has(k));
      own.forEach((k) => shown.add(k));
      return { way: w, fields: own.map((k) => base.settings.find((f) => f.key === k)).filter((f): f is PluginSetting => Boolean(f)) };
    });
  });

  // after "Connect": which network, since when (its lines in MultiZilla's tab from then on)
  let waiting = $state<NetId | null>(null);
  let since = 0;
  let error = $state("");

  const list = $derived(IRC_NETWORKS.filter((n) => found(`${n.name} ${n.host}`)));

  function pick(c: Choice) {
    choice = c;
    error = "";
    find = "";
    if (c.kind === "irc") {
      host = c.net?.host ?? "";
      port = c.net?.port ?? 6697;
      tls = c.net?.tls ?? true;
    }
    if (c.kind === "tg") addTelegram();
    if (c.kind === "plugin") {
      const p = store.plugins.find((x) => x.id === c.id);
      const have = store.plugins.filter((x) => inFamily(x, c.id) && hasAccount(x));
      ask = have.length > 0;
      // the first account: its own settings, as far as they were filled in before
      slot = c.id;
      if (p) fill(p, true);
    }
  }

  /** The form for an account that has none yet: a free one, or one more. */
  async function freeSlot() {
    const of = base!.id;
    const free = store.plugins.find((p) => inFamily(p, of) && !hasAccount(p));
    slot = free?.id ?? (await api.pluginAddAccount(of));
    if (!free) await store.reloadPlugins();
    fill(store.plugins.find((p) => p.id === slot) ?? base!, false);
    ask = false;
  }
  async function oneMore() {
    error = "";
    try { await freeSlot(); } catch (e) { error = errText(e); }
  }
  // "remove and start over": the same question as everywhere (RemoveAccount), then an
  // empty form for the new login
  const rowOf = (id: string) => accountRows().find((r) => r.key === `plugin:${id}`);
  async function startOver() {
    error = "";
    busy = true;
    try {
      await freeSlot();
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }

  // asked for one kind (the settings wizard, a menu): straight to it, without "< Back"
  const direct = Boolean(store.addAccount && store.addAccount !== "irc");
  {
    const want = store.addAccount;
    const link = store.ircLink;
    if (want === "irc" && link) {
      // an irc:// link to a server you don't have yet: its form, filled in
      store.ircLink = null;
      pick({ kind: "irc", net: IRC_NETWORKS.find((n) => n.host.toLowerCase() === link.host) ?? null });
      host = link.host;
      port = link.port;
      tls = link.tls;
      if (link.target && !link.isNick) channels = link.target;
    } else if (want === "irc") pick({ kind: "ircpick" });
    else if (want === "tg") pick({ kind: "tg" });
    else if (want === "dc") pick({ kind: "dc" });
    else if (want && bases.some((p) => p.id === want)) pick({ kind: "plugin", id: want });
  }

  /** The network on in the settings, so it also starts next time. */
  async function useNet(net: NetId) {
    if (store.networks.includes(net)) return;
    const networks = [...store.networks, net];
    await store.setConfig({ networks });
    store.networks = networks;
  }

  // Telegram: logging in when it isn't yet; otherwise one more account next to it
  let tgAdding = $state(false);
  async function addTelegram() {
    error = "";
    await useNet("tg");
    if (store.ready.tg) {
      tgAdding = true;
      store.authAdding = null;
      try { await api.tgAddStart(); } catch (e) { error = errText(e); tgAdding = false; }
    } else {
      await start("tg", () => api.tgStart());
    }
  }
  async function stopTgAdding() {
    if (tgAdding && store.authAdding?.step !== "ready") await api.tgAddCancel().catch(() => {});
    tgAdding = false;
    store.authAdding = null;
  }
  async function done() {
    await stopTgAdding();
    close();
  }
  onDestroy(() => { if (tgAdding) stopTgAdding(); });
  const tgSteps = $derived(waiting === "tg" && store.auth && !["ready", "closed"].includes(store.auth.step));

  // Discord: its own login window; with an account already, one more next to it ("dc-2", …),
  // a program of its own with its own login window
  const dcAccounts = $derived(store.dcNets().filter((n) => store.identity[n] && (n === "dc" ? store.ready.dc : store.plugins.find((p) => p.id === n)?.enabled)));
  const dcWho = (n: NetId) => store.identity[n]?.username ? `@${store.identity[n]!.username}` : store.identity[n]?.name ?? n;
  async function connectDiscord() {
    await useNet("dc");
    await start("dc", () => api.dcStart());
  }
  async function oneMoreDiscord() {
    error = "";
    busy = true;
    try {
      // an account added before that never logged in, or a new one
      const free = store.dcNets().find((n) => n !== "dc" && !store.identity[n]);
      const net = free ?? (await api.pluginAddAccount("dc"));
      if (!free) await store.reloadPlugins();
      await start(net, () => api.dcStart(net));
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }

  /** A plugin's page in Preferences. */
  function pluginPrefs(id: string) {
    store.addAccount = null;
    store.openPrefs(`plugin:${id}`);
  }

  const now = $derived(waiting ? store.netState[waiting] : null);
  const lines = $derived(waiting ? (store.messages[HOME] ?? []).filter((m) => m.date >= since && m.text.startsWith(`${netName[waiting!]}: `)).slice(-4) : []);
  // connected: done, back to the chats
  // (only after a restart was seen: IRC may still say "connected" from before)
  let restarted = false;
  $effect(() => {
    if (waiting && !now?.connected) restarted = true;
    if (waiting && restarted && now?.connected) {
      restarted = false;
      // the plugin keeps its own session now: a password need not stay in config.json
      if (waiting === slot) forget(base?.login?.forget ?? []);
      store.flash(t("{name} is connected.", { name: netName[waiting] }));
      setTimeout(() => { if (store.panel === "addaccount") close(); }, 1200);
    }
  });

  /** Empties these settings of the account just connected (plugin.json "login.forget"). */
  function forget(keys: string[]) {
    if (!keys.length) return;
    const all = { ...((store.config.plugins as Record<string, Record<string, unknown>>) ?? {}) };
    const m = all[slot];
    if (!m) return;
    const blank = Object.fromEntries(keys.map((k) => [k, ""]));
    all[slot] = { ...m, settings: { ...((m.settings as Record<string, unknown>) ?? {}), ...blank } };
    store.setConfig({ plugins: all }).catch((e) => store.error(String(e)));
    const p = store.plugins.find((x) => x.id === slot);
    if (p) p.values = { ...p.values, ...blank };
  }

  function close() {
    store.addAccount = null;
    store.panel = null;
    store.focusInput();
  }

  async function connectIrc() {
    const h = host.trim();
    if (!h) return void (error = t("Fill in the server, for example irc.libera.chat."));
    if (!nick.trim()) return void (error = t("Choose a nickname."));
    const name = choice?.kind === "irc" && choice.net ? choice.net.name : h.replace(/^irc\./, "").split(".")[0];
    const chans = channels.split(/[,\s]+/).map((c) => c.trim()).filter(Boolean).map((c) => (/^[#&]/.test(c) ? c : `#${c}`));
    const entry = { name, host: h, port: Number(port) || (tls ? 6697 : 6667), tls, nick: nick.trim(), password, channels: chans };
    // the same server again: its settings are replaced, not doubled
    const list = [...servers().filter((s) => String(s.host).toLowerCase() !== h.toLowerCase()), entry];
    const networks = [...new Set([...store.networks, "irc" as NetId])];
    await store.setConfig({ irc_servers: list, networks });
    store.networks = networks;
    await start("irc", () => api.ircStart());
  }

  const label = (f: PluginSetting) => t(f.label || f.key);
  const blank = (v: unknown) => v === undefined || v === null || (typeof v === "string" && !v.trim());

  /** What is wrong with the fields of this way, or "". */
  function check(fields: string[]): string {
    for (const k of fields) {
      const f = base?.settings.find((x) => x.key === k);
      if (!f) continue;
      const v = form[k];
      if (f.required && (blank(v) || v === false)) return f.invalid ? t(f.invalid) : t("Fill in {field}.", { field: label(f) });
      if (f.pattern && !blank(v)) {
        let ok = true;
        try { ok = new RegExp(f.pattern).test(String(v).trim()); } catch { /* a broken pattern in plugin.json checks nothing */ }
        if (!ok) return f.invalid ? t(f.invalid) : t("{field} is not filled in right.", { field: label(f) });
      }
    }
    return "";
  }

  /** Logs in one way: its settings saved, the plugin (re)started. */
  async function connect(w: LoginWay) {
    const wrong = check(w.fields ?? []);
    if (wrong) return void (error = wrong);
    const settings: Record<string, unknown> = Object.fromEntries(Object.entries(form).map(([k, v]) => [k, typeof v === "string" ? v.trim() : v]));
    for (const [k, v] of Object.entries(w.defaults ?? {})) if (blank(settings[k])) settings[k] = v;
    Object.assign(settings, w.set ?? {});
    const id = slot;
    const all = { ...((store.config.plugins as Record<string, Record<string, unknown>>) ?? {}) };
    all[id] = { ...(all[id] ?? {}), enabled: true, settings };
    await store.setConfig({ plugins: all });
    const p = store.plugins.find((x) => x.id === id);
    if (p) Object.assign(p, { enabled: true, values: settings });
    store.pluginLogin[id] = null;
    await start(id, () => api.pluginStart(id));
  }
  // a login the plugin leads (Signal's QR code)
  const step = $derived(slot ? store.pluginLogin[slot] : null);
  const busyConnecting = $derived(Boolean(waiting && !now?.connected && !lines.length && !step));

  async function start(net: NetId, run: () => Promise<void>) {
    error = "";
    restarted = false;
    since = Math.floor(Date.now() / 1000);
    waiting = net;
    try {
      await run();
    } catch (e) {
      error = errText(e);
      waiting = null;
    }
  }
</script>

<div class="add">
  {#if !choice}
    <p>{t("What kind of account? IRC needs no account: you only choose a nickname.")}</p>
    <div class="list">
      {#if found("Telegram")}
        <button class="item" onclick={() => pick({ kind: "tg" })}><b>Telegram</b><span class="muted">{store.ready.tg ? t("one more account, next to the one you use") : t("with your phone number")}</span></button>
      {/if}
      {#if found("Discord")}
        <button class="item" onclick={() => pick({ kind: "dc" })}><b>Discord</b><span class="muted">{t("in Discord's own login window")}</span></button>
      {/if}
      {#each bases.filter((p) => found(p.name)) as p (p.id)}
        <button class="item" onclick={() => pick({ kind: "plugin", id: p.id })}><b>{p.name}</b><span class="muted">{p.login?.summary ? t(p.login.summary) : p.builtin ? "" : t("plugin")}</span></button>
      {/each}
      <button class="item" onclick={() => pick({ kind: "ircpick" })}><b>IRC</b><span class="muted">{t("no account: choose a network and a nickname")}</span></button>
    </div>
  {:else if choice.kind === "ircpick"}
    <h3>IRC</h3>
    <!-- svelte-ignore a11y_autofocus -->
    <input class="find" placeholder={t("Find a network")} bind:value={find} autofocus />
    <div class="list">
      <button class="item" onclick={() => pick({ kind: "irc", net: null })}><b>{t("Another IRC server…")}</b><span class="muted">{t("fill in the address yourself")}</span></button>
      {#each list as n (n.name)}
        <button class="item" onclick={() => pick({ kind: "irc", net: n })}>
          <b>{n.name}</b><span class="muted">{n.host}</span><span class="users muted">{t("{n} users", { n: n.users.toLocaleString() })}</span>
        </button>
      {/each}
    </div>
    <p class="muted small">{t("More IRC networks and their busiest channels:")}
      <a href={IRC_DIRECTORY} onclick={(e) => { e.preventDefault(); openUrl(IRC_DIRECTORY).catch((err) => store.error(String(err))); }}>irc.dbase.in.rs</a></p>
  {:else if choice.kind === "tg"}
    <h3>Telegram</h3>
    {#if tgAdding}
      <p class="muted small">{t("One more Telegram account, connected at the same time as the one you use now. Its chats join the others in the list.")}</p>
      <TgLogin auth={store.authAdding} adding />
      {#if store.authAdding?.step === "ready"}
        <div class="buttons"><button class="primary" onclick={done}>{t("Done")}</button></div>
      {/if}
    {:else if tgSteps}
      <TgLogin auth={store.auth} />
    {/if}
  {:else if choice.kind === "dc"}
    <h3>Discord</h3>
    {#if dcAccounts.length && !waiting}
      <p>{dcAccounts.length === 1
        ? t("You already have a {network} account: {who}. What do you want to do?", { network: "Discord", who: dcWho(dcAccounts[0]) })
        : t("You already have {n} {network} accounts. What do you want to do?", { n: dcAccounts.length, network: "Discord" })}</p>
      <div class="choices">
        <button class="choice" onclick={oneMoreDiscord} disabled={busy}>
          <b>{t("Add one more account")}</b>
          <span class="muted small">{t("Both stay logged in; their chats sit side by side.")}</span>
        </button>
        <button class="choice" onclick={() => { store.addAccount = null; store.openPrefs(dcAccounts[0]); }}>
          <b>{t("Discord in Preferences…")}</b>
          <span class="muted small">{t("Log in again, or remove an account.")}</span>
        </button>
      </div>
      <p class="muted small">{t("A Discord window opens for the new account: log in there with its e-mail address and password, or scan the QR code with the Discord app.")}</p>
    {:else if waiting && waiting !== "dc"}
      <p>{t("A Discord window opens for the new account: log in there with its e-mail address and password, or scan the QR code with the Discord app.")}</p>
    {:else}
      <p>{t("A Discord window opens: log in there with your e-mail address and password, or scan the QR code with the Discord app.")}</p>
    {/if}
  {:else if choice.kind === "plugin" && base && !base.settings.length}
    <!-- a plugin without a login: switched on and off on its page -->
    <h3>{base.name}</h3>
    {#if base.description}<p>{t(base.description)}</p>{/if}
    <p class="muted small">{t("This plugin is set up in Preferences, on its own page.")}</p>
    <div class="buttons"><button class="primary" onclick={() => pluginPrefs(base.id)}>{t("Open its settings…")}</button></div>
  {:else if choice.kind === "plugin" && base && ask}
    <h3>{base.name}</h3>
    <p>{accounts.length === 1
      ? t("You already have a {network} account: {who}. What do you want to do?", { network: base.name, who: who(accounts[0]) })
      : t("You already have {n} {network} accounts. What do you want to do?", { n: accounts.length, network: base.name })}</p>
    <div class="choices">
      {#if !base.login?.single}
        <button class="choice" onclick={oneMore} disabled={busy}>
          <b>{t("Add one more account")}</b>
          <span class="muted small">{t("Both stay logged in; their chats sit side by side.")}</span>
        </button>
      {/if}
      {#each accounts as p (p.id)}
        <button class="choice" class:danger={removing === p.id} onclick={() => (removing = removing === p.id ? null : p.id)} disabled={busy}>
          <b>{t("Remove {who} and start over", { who: who(p) })}</b>
          <span class="muted small">{t("Then you log in with another account.")}</span>
        </button>
        {#if removing === p.id && rowOf(p.id)}
          <RemoveAccount row={rowOf(p.id)!} onclose={() => (removing = null)} ondone={startOver} />
        {/if}
      {/each}
    </div>
  {:else if choice.kind === "plugin" && base}
    <h3>{slot === base.id ? base.name : t("{network}: one more account", { network: base.name })}</h3>
    {#if base.login?.intro}<p>{t(base.login.intro)}</p>{/if}
    {#each ways as { way, fields }, i (i)}
      {#if i > 0}<div class="or muted small">{t("or")}</div>{/if}
      {#each fields as f (f.key)}
        {#if f.type === "checkbox"}
          <label class="check" title={f.help ? t(f.help) : undefined}><input type="checkbox" checked={Boolean(form[f.key])} onchange={(e) => (form[f.key] = e.currentTarget.checked)} /> {label(f)}</label>
        {:else if f.type === "number"}
          <label class="row" title={f.help ? t(f.help) : undefined}>{label(f)}<NumberField bind:value={form[f.key]} /></label>
        {:else}
          <label class="row" title={f.help && f.help.includes(" ") ? t(f.help) : undefined}>{label(f)}<input type={f.type === "password" ? "password" : "text"} autocomplete="off"
            placeholder={f.placeholder ?? (f.help && !f.help.includes(" ") ? f.help : "")} value={String(form[f.key] ?? "")} oninput={(e) => (form[f.key] = e.currentTarget.value)} /></label>
        {/if}
      {/each}
      <button class="way" class:primary={i === ways.length - 1} onclick={() => connect(way)} disabled={busyConnecting}>{t(way.label)}</button>
      {#if way.help}<p class="muted small">{t(way.help)}</p>{/if}
    {/each}
    {#if step}<LoginStep {step} />{/if}
    {#if base.login?.note}<p class="muted small">{t(base.login.note)}</p>{/if}
  {:else if choice.kind === "irc"}
    <h3>{choice.net?.name ?? t("Another IRC server")}</h3>
    {#if !choice.net}
      <label class="row">{t("Server")}<input bind:value={host} placeholder="irc.example.org" /></label>
    {/if}
    <label class="row">{t("Nickname")}<input bind:value={nick} /></label>
    <label class="row">{t("Channels (optional)")}<input bind:value={channels} placeholder="#multizilla, #rust" /></label>
    <details>
      <summary>{t("More settings")}</summary>
      {#if choice.net}<label class="row">{t("Server")}<input bind:value={host} /></label>{/if}
      <label class="row">{t("Port")}<NumberField min="1" max="65535" bind:value={port} /></label>
      <label class="check"><input type="checkbox" bind:checked={tls} onchange={() => (port = tls ? 6697 : 6667)} /> {t("Secure connection (TLS)")}</label>
      <label class="row">{t("Password (SASL, optional)")}<input type="password" bind:value={password} autocomplete="off" /></label>
    </details>
  {/if}

  {#if waiting}
    <div class="progress">
      <p><span class="dot" class:on={now?.connected}></span> {netName[waiting]}: {t(now?.text || "connecting…", now?.vars)}</p>
      {#each lines as l (l.id)}<p class="muted small">{l.text}</p>{/each}
    </div>
  {/if}
  {#if error}<p class="error-text">{error}</p>{/if}

  <div class="buttons">
    {#if choice && !direct && !(choice.kind === "ircpick" && store.addAccount === "irc")}<button onclick={() => { stopTgAdding(); choice = choice?.kind === "irc" ? { kind: "ircpick" } : null; find = ""; waiting = null; error = ""; ask = false; }}>{t("< Back")}</button>{/if}
    <span class="spacer"></span>
    <button onclick={close}>{waiting ? t("Close") : t("Cancel")}</button>
    {#if choice?.kind === "irc"}<button class="primary" onclick={connectIrc} disabled={Boolean(waiting && !now?.connected && !lines.length)}>{t("Connect")}</button>{/if}
    {#if choice?.kind === "dc" && !store.ready.dc}<button class="primary" onclick={connectDiscord} disabled={waiting === "dc" && !now?.connected}>{t("Log in")}</button>{/if}
  </div>
</div>

<style>
  .add { width: 520px; max-width: 100%; padding: 10px 16px 14px; display: flex; flex-direction: column; gap: 6px; }
  .find { width: 100%; }
  .choices { display: flex; flex-direction: column; gap: 6px; margin: 4px 0; }
  .choice { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; text-align: left; padding: 8px 10px; }
  .choice.danger b { color: var(--activity); }
  .way { align-self: flex-start; margin-top: 4px; }
  .or { display: flex; align-items: center; gap: 8px; margin: 4px 0; }
  .or::before, .or::after { content: ""; flex: 1; border-top: 1px solid var(--sep); }
  .list { max-height: 46vh; overflow-y: auto; border: 1px solid var(--sep); border-radius: 4px; }
  .item { display: flex; gap: 10px; align-items: baseline; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 5px 10px; }
  :global(.mobile) .item { align-items: center; }
  .item:hover { background: var(--select); }
  .users { margin-left: auto; font-size: 0.85rem; }
  /* every label in one column, every field beside it up to the dialog's right edge (as the buttons) */
  .row { display: grid; grid-template-columns: minmax(0, 2fr) minmax(0, 3fr); align-items: center; gap: 10px; margin: 4px 0; }
  .row > :global(input) { width: 100%; min-width: 0; }
  .row > :global(.number) { justify-self: start; }
  /* a phone: the label above its field */
  @media (max-width: 700px) { .row { grid-template-columns: minmax(0, 1fr); gap: 3px; } }
  .check { display: flex; gap: 6px; align-items: center; margin: 6px 0; }
  details { margin: 4px 0; }
  /* as far apart as the rows above it (they sit in a flex column, whose margins add up) */
  details > .row, details > .check { margin: 14px 0; }
  summary { cursor: pointer; color: var(--info); }
  .small { font-size: 0.92rem; margin: 2px 0; }
  .progress { border-top: 1px solid var(--sep); padding-top: 6px; }
  .dot { display: inline-block; width: 9px; height: 9px; border-radius: 50%; background: var(--list-off); }
  .dot.on { background: #2ea043; }
  .buttons { display: flex; gap: 6px; margin-top: 8px; }
  .spacer { flex: 1; }
  h3 { margin: 4px 0; }
</style>
