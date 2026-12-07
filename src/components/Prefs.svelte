<script lang="ts">
  // Preferences: categories on the left (General; Accounts › Telegram, Discord), the page
  // on the right. Logging in, adding an account and switching happen in the page itself.
  import { api, type NetId } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { label, languages, setLanguage, t } from "../lib/i18n.svelte";
  import TgLogin from "./TgLogin.svelte";
  import AccountExtras from "./AccountExtras.svelte";
  import { loadSmileys } from "../lib/emoticons";

  const pages = $derived<[string, string, number][]>([
    ["general", t("General"), 0],
    ["notify", t("Notifications"), 0],
    ["watch", t("Keywords"), 0],
    ["accounts", t("Accounts"), 0],
    ["tg", "Telegram", 1],
    ["dc", "Discord", 1],
  ]);
  let adding = $state(false);
  const cfg = store.config;
  const set = (k: string, v: unknown) => store.setConfig({ [k]: v });

  const accounts = $derived<string[]>((store.config.accounts as string[]) ?? [""]);
  const labels = $derived<Record<string, string>>((store.config.account_labels as Record<string, string>) ?? {});
  const accountLabel = (a: string) => labels[a] ? (a ? `${labels[a]}  (${a})` : labels[a]) : a || t("Not logged in yet");
  const loggingIn = $derived(store.auth && !["ready", "closed"].includes(store.auth.step));

  function lang(code: string) {
    set("language", code);
    setLanguage(code);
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
  const words = $derived<string[]>((store.config.stalk_words as string[]) ?? []);
  const online = $derived<string[]>((store.config.notify_online as string[]) ?? []);
  // no window on top: the button itself asks, a second click logs out
  let asking = $state<NetId | null>(null);
  async function logout(net: NetId) {
    if (asking !== net) {
      asking = net;
      setTimeout(() => { if (asking === net) asking = null; }, 5000);
      return;
    }
    asking = null;
    try {
      if (net === "tg") await api.tgLogout(); else await api.dcLogout();
    } catch (e) { store.error(String(e)); }
  }
</script>

<div class="prefs">
  <nav class="tree">
    {#each pages as [key, name, depth]}
      <button class:active={store.prefsPage === key} style:padding-left="{10 + depth * 16}px" onclick={() => (store.prefsPage = key)}>
        {#if key === "tg" || key === "dc"}<span class="dot" class:on={store.netState[key as NetId].connected}></span>{/if}{name}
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
      <label class="row">{t("Friends: people you sent something in the last … days")}
        <input type="number" min="1" max="365" value={cfg.friend_days ?? 14} onchange={(e) => set("friend_days", Number(e.currentTarget.value))} />
      </label>
      <label class="row">{t("Emoticons")}
        <select value={cfg.emoticons ?? "system"} onchange={(e) => { set("emoticons", e.currentTarget.value); if (e.currentTarget.value === "emesene") loadSmileys(); }}>
          <option value="system">{t("System emoji")}</option><option value="emesene">{t("emesene (classic smileys)")}</option>
        </select>
      </label>
      {#each [["show_time", /* i18n */ "Show timestamps with every message"], ["collapse_msgs", /* i18n */ "&Collapse consecutive messages"], ["keep_deleted", /* i18n */ "Keep messages others delete, in light grey"], ["auto_open_private", /* i18n */ "Open new private conversations in a tab automatically"], ["spell_check", /* i18n */ "Check spelling while typing"], ["sidebar_right", /* i18n */ "Friends and groups on the &right"]] as [k, text]}
        <label class="check"><input type="checkbox" checked={Boolean(cfg[k] ?? (k === "show_time" || k === "collapse_msgs"))} onchange={(e) => set(k, e.currentTarget.checked)} /> {label(text)}</label>
      {/each}

      <p class="muted">{t("Spelling is checked by the system's own spell checker, in the languages of your system.")}</p>

    {:else if store.prefsPage === "notify"}
      <h2>{t("Notifications")}</h2>
      <label class="check"><input type="checkbox" checked={cfg.notify !== false} onchange={(e) => set("notify", e.currentTarget.checked)} /> {t("Notifications for private messages and mentions")}</label>
      <p class="muted">{t("Several messages in a row from one chat come as one notification. Muted and archived chats stay quiet.")}</p>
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
      {#each online as k}<div class="item"><span>{store.title(k)}</span><button onclick={() => set("notify_online", online.filter((x) => x !== k))}>{t("Remove")}</button></div>{/each}

    {:else if store.prefsPage === "accounts"}
      <h2>{t("Accounts")}</h2>
      {#each [["tg", "Telegram"], ["dc", "Discord"]] as [n, name]}
        <button class="overview" onclick={() => (store.prefsPage = n)}>
          <span class="dot" class:on={store.netState[n as NetId].connected}></span>
          <b>{name}</b>
          <span>{t(store.netState[n as NetId].text || "not connected")}</span>
          {#if store.identity[n as NetId]}<span class="muted">· {store.identity[n as NetId]?.name}</span>{/if}
        </button>
      {/each}
      <p class="muted">{t("Choose a network on the left to log in or out, or to manage its account.")}</p>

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
          <button onclick={() => logout("tg")} disabled={!store.netState.tg.connected}>{asking === "tg" ? t("Really log out? Click again") : label("&Log out…")}</button>
        </div>
        <h3>{t("Accounts on this computer")}</h3>
        <select value={store.config.account ?? ""} onchange={(e) => switchTo(e.currentTarget.value)}>
          {#each accounts as a}<option value={a}>{accountLabel(a)}</option>{/each}
        </select>
        <div class="grid"><button onclick={startAdding}>{label("&Add account…")}</button></div>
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
        <button onclick={() => logout("dc")} disabled={!store.netState.dc.connected}>{asking === "dc" ? t("Really log out? Click again") : label("Log &out…")}</button>
      </div>
      <p class="muted">{t("MultiZilla uses the real Discord web app for this. Discord doesn't allow that and can block your account for it.")}</p>
      <h3>{t("Discord window")}</h3>
      <button onclick={() => api.dcShow()}>{label("Show the Discord &window")}</button>
      <p class="muted">{t("The Discord page MultiZilla runs in the background, for a captcha or a warning from Discord.")}</p>
      <AccountExtras net="dc" />
    {/if}
  </section>
</div>

<style>
  .prefs { display: grid; grid-template-columns: 170px 1fr; min-height: 440px; width: 820px; max-width: 92vw; }
  .tree { border-right: 1px solid var(--sep); padding: 6px 0; background: var(--list-bg); }
  .tree button { display: flex; gap: 6px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 5px 10px; }
  .tree button.active { background: var(--select); font-weight: 600; }
  .page { padding: 8px 18px 16px; overflow-y: auto; max-height: 70vh; }
  h2 { margin: 6px 0 12px; }
  h3 { margin: 16px 0 6px; font-size: 13px; border-bottom: 1px solid var(--sep); padding-bottom: 3px; }
  .row { display: grid; grid-template-columns: 1fr 230px; align-items: center; gap: 10px; margin: 6px 0; }
  .check { display: flex; gap: 6px; align-items: center; margin: 6px 0; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; margin-top: 6px; }
  .buttons { display: flex; gap: 6px; justify-content: flex-end; margin-top: 10px; }
  select { width: 100%; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 3px 16px; margin: 4px 0; }
  dt { color: var(--list-off); }
  dd { margin: 0; user-select: text; }
  .dot { display: inline-block; width: 9px; height: 9px; border-radius: 50%; background: var(--list-off); }
  .dot.on { background: #2ea043; }
  .add { display: flex; gap: 6px; margin: 6px 0; }
  .add input { flex: 1; }
  .item { display: flex; justify-content: space-between; align-items: center; padding: 3px 0; border-bottom: 1px solid var(--sep); }
  .overview { display: flex; gap: 8px; align-items: center; width: 100%; text-align: left; margin: 6px 0; padding: 8px 10px; }
</style>
