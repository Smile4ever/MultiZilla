<script lang="ts">
  // Add an account, of any kind: Telegram (the first one, or one more), Discord, Matrix, an
  // IRC network from the list (or any server), or a plugin's own settings. Each with only
  // what it needs, connected at once. The dialog stays until it is connected, and shows
  // what goes wrong in the dialog itself.
  import { onDestroy } from "svelte";
  import NumberField from "./NumberField.svelte";
  import { api, netName, type NetId, type PluginInfo } from "../lib/api";
  import { store, HOME } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { errText } from "../lib/actions";
  import { IRC_DIRECTORY, IRC_NETWORKS, type IrcNetwork } from "../lib/ircnetworks";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import TgLogin from "./TgLogin.svelte";
  import RemoveAccount from "./RemoveAccount.svelte";
  import { accountRows } from "../lib/accounts";

  type Choice = { kind: "ircpick" } | { kind: "irc"; net: IrcNetwork | null } | { kind: "matrix" } | { kind: "tg" } | { kind: "dc" } | { kind: "plugin"; id: string };
  let choice = $state<Choice | null>(null);
  let find = $state("");
  const matrix = store.plugins.find((p) => p.id === "matrix");
  // plugins from the plugins folder: their settings are in Preferences
  const others = store.plugins.filter((p) => !p.builtin && p.id !== "dc" && p.type !== "feature");
  const found = (name: string) => !find.trim() || name.toLowerCase().includes(find.trim().toLowerCase());

  const servers = () => (store.config.irc_servers as Record<string, unknown>[]) ?? [];
  // IRC: a nickname you used before, or your Telegram/Discord user name
  let nick = $state(String(servers()[0]?.nick ?? (store.identity.tg?.username || store.identity.dc?.username || "")));
  let channels = $state("");
  let host = $state("");
  let port = $state(6697);
  let tls = $state(true);
  let password = $state("");
  // Matrix: which account the form is for ("matrix", or one more: "matrix-2", …)
  const isMatrix = (p: PluginInfo) => p.id === "matrix" || p.account_of === "matrix";
  const hasAccount = (p: PluginInfo) => p.enabled && Boolean(store.identity[p.id] || p.values.user || p.values.sso);
  const mxAccounts = $derived(store.plugins.filter((p) => isMatrix(p) && hasAccount(p)));
  const who = (p: PluginInfo) => store.identity[p.id]?.username || store.identity[p.id]?.name || String(p.values.user || p.name);
  let mxId = $state("matrix");
  // there is one already: ask what to do (one more, or start over)
  let mxAsk = $state(false);
  let removing = $state<string | null>(null);
  let busy = $state(false);
  let user = $state(String(matrix?.values.user ?? ""));
  let mxPassword = $state("");
  let homeserver = $state(String(matrix?.values.homeserver || "matrix.org"));
  function fresh() {
    user = "";
    mxPassword = "";
    homeserver = "matrix.org";
  }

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
    if (c.kind === "matrix") mxAsk = mxAccounts.length > 0;
  }

  /** The form for an account that has none yet: a free one, or one more. */
  async function matrixSlot() {
    const free = store.plugins.find((p) => isMatrix(p) && !hasAccount(p));
    mxId = free?.id ?? (await api.pluginAddAccount("matrix"));
    if (!free) await store.reloadPlugins();
    fresh();
    mxAsk = false;
  }
  async function secondMatrix() {
    error = "";
    try { await matrixSlot(); } catch (e) { error = errText(e); }
  }
  // "remove and start over": the same question as everywhere (RemoveAccount), then an
  // empty form for the new login
  const rowOf = (id: string) => accountRows().find((r) => r.key === `plugin:${id}`);
  async function startOver() {
    error = "";
    busy = true;
    try {
      await matrixSlot();
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }

  // asked for one kind (the settings wizard, a menu): straight to it, without "< Back"
  const direct = store.addAccount === "matrix" || store.addAccount === "tg" || store.addAccount === "dc";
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
    else if (want === "matrix") pick({ kind: "matrix" });
    else if (want === "tg") pick({ kind: "tg" });
    else if (want === "dc") pick({ kind: "dc" });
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

  // Discord: its own login window
  async function connectDiscord() {
    await useNet("dc");
    await start("dc", () => api.dcStart());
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
      // Matrix keeps its own session now: the password need not stay in config.json
      if (waiting === mxId) forgetPassword();
      store.flash(t("{name} is connected.", { name: netName[waiting] }));
      setTimeout(() => { if (store.panel === "addaccount") close(); }, 1200);
    }
  });

  function forgetPassword() {
    const all = { ...((store.config.plugins as Record<string, Record<string, unknown>>) ?? {}) };
    const m = all[mxId];
    if (!m) return;
    all[mxId] = { ...m, settings: { ...((m.settings as Record<string, unknown>) ?? {}), password: "" } };
    store.setConfig({ plugins: all }).catch((e) => store.error(String(e)));
    const p = store.plugins.find((x) => x.id === mxId);
    if (p) p.values = { ...p.values, password: "" };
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

  async function connectMatrix() {
    const id = user.trim();
    if (!/^@[^:\s]+:\S+$/.test(id)) return void (error = t("Fill in your whole Matrix ID, for example @name:matrix.org"));
    if (!mxPassword) return void (error = t("Fill in your password."));
    const all = { ...((store.config.plugins as Record<string, unknown>) ?? {}) };
    await saveMatrix(all, { user: id, password: mxPassword, homeserver: homeserver.trim(), sso: false });
  }

  // single sign-on: the homeserver's page in the browser offers GitHub, Google and so on
  async function connectMatrixSso() {
    const all = { ...((store.config.plugins as Record<string, unknown>) ?? {}) };
    await saveMatrix(all, { user: "", password: "", homeserver: homeserver.trim() || "matrix.org", sso: true });
  }

  async function saveMatrix(all: Record<string, unknown>, settings: Record<string, unknown>) {
    const id = mxId;
    all[id] = { enabled: true, settings };
    await store.setConfig({ plugins: all });
    const p = store.plugins.find((x) => x.id === id);
    if (p) Object.assign(p, { enabled: true, values: settings });
    await start(id, () => api.pluginStart(id));
  }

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
      {#if matrix && found("Matrix")}
        <button class="item" onclick={() => pick({ kind: "matrix" })}><b>Matrix</b><span class="muted">{t("Matrix ID and password, or GitHub, Google … via the browser")}</span></button>
      {/if}
      {#each others.filter((p) => found(p.name)) as p (p.id)}
        <button class="item" onclick={() => pick({ kind: "plugin", id: p.id })}><b>{p.name}</b><span class="muted">{t("plugin")}</span></button>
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
    {#if store.ready.dc && store.identity.dc}
      <p>{t("Logged in as {name}.", { name: store.identity.dc.name })}</p>
      <p class="muted small">{t("MultiZilla uses one Discord account at a time. For another one, log out first in Preferences › Networks & accounts › Discord.")}</p>
      <div class="buttons"><button onclick={() => { store.addAccount = null; store.openPrefs("dc"); }}>{t("Discord in Preferences…")}</button></div>
    {:else}
      <p>{t("A Discord window opens: log in there with your e-mail address and password, or scan the QR code with the Discord app.")}</p>
    {/if}
  {:else if choice.kind === "plugin"}
    {@const p = others.find((x) => x.id === (choice as { id: string }).id)}
    <h3>{p?.name}</h3>
    {#if p?.description}<p>{t(p.description)}</p>{/if}
    <p class="muted small">{t("This plugin is set up in Preferences, on its own page.")}</p>
    <div class="buttons"><button class="primary" onclick={() => pluginPrefs(p?.id ?? "")}>{t("Open its settings…")}</button></div>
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
  {:else if mxAsk}
    <h3>Matrix</h3>
    <p>{mxAccounts.length === 1
      ? t("You already have a Matrix account: {who}. What do you want to do?", { who: who(mxAccounts[0]) })
      : t("You already have {n} Matrix accounts. What do you want to do?", { n: mxAccounts.length })}</p>
    <div class="choices">
      <button class="choice" onclick={secondMatrix} disabled={busy}>
        <b>{t("Add one more account")}</b>
        <span class="muted small">{t("Both stay logged in; their rooms sit side by side.")}</span>
      </button>
      {#each mxAccounts as p (p.id)}
        <button class="choice" class:danger={removing === p.id} onclick={() => (removing = removing === p.id ? null : p.id)} disabled={busy}>
          <b>{t("Remove {who} and start over", { who: who(p) })}</b>
          <span class="muted small">{t("Then you log in with another account.")}</span>
        </button>
        {#if removing === p.id && rowOf(p.id)}
          <RemoveAccount row={rowOf(p.id)!} onclose={() => (removing = null)} ondone={startOver} />
        {/if}
      {/each}
    </div>
  {:else}
    <h3>{mxId === "matrix" ? "Matrix" : t("Matrix: one more account")}</h3>
    <label class="row">{t("Homeserver")}<input bind:value={homeserver} placeholder="matrix.org" /></label>
    <button class="sso" onclick={connectMatrixSso} disabled={Boolean(waiting && !now?.connected && !lines.length)}>{t("Log in via the browser (GitHub, Google, Apple, …)")}</button>
    <p class="muted small">{t("For an account you made with GitHub, Google or another service: your browser opens the homeserver's login page.")}</p>
    <div class="or muted small">{t("or with a password")}</div>
    <label class="row">{t("Matrix ID")}<input bind:value={user} placeholder="@name:matrix.org" /></label>
    <label class="row">{t("Password")}<input type="password" bind:value={mxPassword} autocomplete="off" /></label>
    <p class="muted small">{t("MultiZilla logs in once and then keeps a session, not your password. Encrypted rooms can't be read yet.")}</p>
  {/if}

  {#if waiting}
    <div class="progress">
      <p><span class="dot" class:on={now?.connected}></span> {netName[waiting]}: {t(now?.text || "connecting…", now?.vars)}</p>
      {#each lines as l (l.id)}<p class="muted small">{l.text}</p>{/each}
    </div>
  {/if}
  {#if error}<p class="error-text">{error}</p>{/if}

  <div class="buttons">
    {#if choice && !direct && !(choice.kind === "ircpick" && store.addAccount === "irc")}<button onclick={() => { stopTgAdding(); choice = choice?.kind === "irc" ? { kind: "ircpick" } : null; find = ""; waiting = null; error = ""; }}>{t("< Back")}</button>{/if}
    <span class="spacer"></span>
    <button onclick={close}>{waiting ? t("Close") : t("Cancel")}</button>
    {#if choice?.kind === "irc"}<button class="primary" onclick={connectIrc} disabled={Boolean(waiting && !now?.connected && !lines.length)}>{t("Connect")}</button>{/if}
    {#if choice?.kind === "dc" && !store.ready.dc}<button class="primary" onclick={connectDiscord} disabled={waiting === "dc" && !now?.connected}>{t("Log in")}</button>{/if}
    {#if choice?.kind === "matrix" && !mxAsk}<button class="primary" onclick={connectMatrix} disabled={Boolean(waiting && !now?.connected && !lines.length)}>{t("Log in with password")}</button>{/if}
  </div>
</div>

<style>
  .add { width: 520px; padding: 10px 16px 14px; display: flex; flex-direction: column; gap: 6px; }
  .find { width: 100%; }
  .choices { display: flex; flex-direction: column; gap: 6px; margin: 4px 0; }
  .choice { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; text-align: left; padding: 8px 10px; }
  .choice.danger b { color: var(--activity); }
  .sso { align-self: flex-start; margin-top: 4px; font-weight: bold; }
  .or { display: flex; align-items: center; gap: 8px; margin: 4px 0; }
  .or::before, .or::after { content: ""; flex: 1; border-top: 1px solid var(--sep); }
  .list { max-height: 46vh; overflow-y: auto; border: 1px solid var(--sep); border-radius: 4px; }
  .item { display: flex; gap: 10px; align-items: baseline; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 5px 10px; }
  .item:hover { background: var(--select); }
  .users { margin-left: auto; font-size: 0.85rem; }
  .row { display: grid; grid-template-columns: 1fr 260px; align-items: center; gap: 10px; margin: 4px 0; }
  .check { display: flex; gap: 6px; align-items: center; margin: 6px 0; }
  details { margin: 4px 0; }
  summary { cursor: pointer; color: var(--info); }
  .small { font-size: 0.92rem; margin: 2px 0; }
  .progress { border-top: 1px solid var(--sep); padding-top: 6px; }
  .dot { display: inline-block; width: 9px; height: 9px; border-radius: 50%; background: var(--list-off); }
  .dot.on { background: #2ea043; }
  .buttons { display: flex; gap: 6px; margin-top: 8px; }
  .spacer { flex: 1; }
  h3 { margin: 4px 0; }
</style>
