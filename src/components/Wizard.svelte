<script lang="ts">
  // The settings wizard: the first time by itself, later via MultiZilla › Settings wizard….
  // It asks which networks you use; after Finish only those start.
  import { api, type NetId } from "../lib/api";
  import NumberField from "./NumberField.svelte";
  import { store, PREFS } from "../lib/store.svelte";
  import { label, languages, setLanguage, t } from "../lib/i18n.svelte";

  // Android: no keyboard shortcuts or middle click to tell about, but touch
  const android = /Android/i.test(navigator.userAgent);
  const hasIrcServers = () => ((store.config.irc_servers as unknown[]) ?? []).length > 0;
  let step = $state(0);
  const first = store.isNew;
  let language = $state(String(store.config.language ?? "en"));
  let nets = $state<Record<NetId, boolean>>({
    tg: !first && store.networks.includes("tg"),
    dc: !first && store.networks.includes("dc"),
    // IRC servers saved before IRC was a choice count as chosen
    irc: !first && (store.networks.includes("irc") || hasIrcServers()),
  });
  // every plugin found (Matrix, and programs in the plugins folder) is a choice too
  const plugins = store.extraPlugins;
  const plugOn = $state<Record<string, boolean>>(Object.fromEntries(plugins.map((p) => [p.id, !first && p.enabled])));
  /** a plugin with a login that has none filled in yet */
  const needsSetup = (id: string) => {
    const p = plugins.find((x) => x.id === id);
    return Boolean(p?.settings.length) && !p!.settings.some((f) => f.type !== "checkbox" && p!.values[f.key]);
  };
  let scheme = $state(String(store.config.scheme ?? "Standaard"));
  let fontSize = $state(Number(store.config.font_size ?? 10));
  let showTime = $state(store.config.show_time !== false);
  let autoOpen = $state(Boolean(store.config.auto_open_private));
  let notify = $state(store.config.notify !== false);
  let netError = $state("");
  const steps = ["networks", "look", "chats", "done"];
  const titles = $derived<Record<string, string>>({ networks: t("Networks"), look: t("Appearance"), chats: t("Conversations"), done: t("Done") });

  function next() {
    if (steps[step] === "networks" && !nets.tg && !nets.dc && !nets.irc && !Object.values(plugOn).some(Boolean)) {
      netError = t("Choose at least one network.");
      return;
    }
    if (step < steps.length - 1) step++;
    else finish();
  }

  async function finish() {
    const chosen = (["tg", "dc", "irc"] as NetId[]).filter((n) => nets[n]);
    const before = store.networks;
    await store.setConfig({
      language, scheme, font_size: fontSize, show_time: showTime, auto_open_private: autoOpen, notify, networks: chosen,
    });
    setLanguage(language);
    store.networks = chosen;
    store.isNew = false;
    store.panel = null;
    // only the networks you chose; later from the menu: only the newly chosen ones
    const start = first ? chosen : chosen.filter((n) => !before.includes(n));
    if (before.includes("irc") && !chosen.includes("irc")) api.ircStop().catch((e) => store.error(String(e)));
    if (start.includes("irc")) {
      if (hasIrcServers()) api.ircStart().catch((e) => store.error(String(e)));
      // no server yet: the IRC page of Preferences, unless Telegram's login takes the screen first
      else if (start.includes("tg")) store.info(t("Add an IRC server first: Preferences › Networks & accounts › IRC."));
      else store.openAddAccount("irc");
    }
    // plugins: on or off as chosen; one that still needs a login opens its page
    const all = { ...((store.config.plugins as Record<string, Record<string, unknown>>) ?? {}) };
    for (const p of plugins) all[p.id] = { ...(all[p.id] ?? {}), enabled: plugOn[p.id] };
    await store.setConfig({ plugins: all });
    let setup = "";
    for (const p of plugins) {
      const was = p.enabled;
      // the wizard lists every plugin: what you chose there is the answer, no question later
      Object.assign(p, { enabled: plugOn[p.id], decided: true, new: false });
      if (!plugOn[p.id]) { if (was) api.pluginStop(p.id).catch((e) => store.error(String(e))); continue; }
      if (was && !first) continue;
      if (needsSetup(p.id)) setup ||= p.id;
      else api.pluginStart(p.id).catch((e) => store.error(String(e)));
    }
    if (setup) {
      // Telegram's login or the IRC page may already take the screen
      if (start.includes("tg") || store.active === PREFS) store.info(t("Log in to your plugins in Preferences › Networks & accounts."));
      else if (setup === "matrix") store.openAddAccount("matrix");
      else {
        store.openPrefs(`plugin:${setup}`);
      }
    }
    if (start.includes("dc")) api.dcStart().catch((e) => store.error(String(e)));
    if (start.includes("tg")) await api.tgStart();
  }
</script>

<div class="wizard">
  <!-- the language at the top right of every step: no screen of its own -->
  <div class="top">
    <h2>{steps[step] === "networks" && first ? t("Welcome to {app}", { app: "MultiZilla" }) : titles[steps[step]]}</h2>
    <select class="lang" bind:value={language} onchange={() => setLanguage(language)} title={t("Language:")} aria-label={t("Language:")}>
      {#each languages as [code, name]}<option value={code}>{code === "auto" ? t(name) : name}</option>{/each}
    </select>
  </div>
  {#if steps[step] === "networks"}
    <p>{t("Which networks do you want to use in {app}? You can choose more than one: their chats then sit side by side in the same window. You log in to Telegram and Discord right after this wizard.", { app: "MultiZilla" })}</p>
    <label class="check"><input type="checkbox" bind:checked={nets.tg} onchange={() => (netError = "")} /> Telegram</label>
    <label class="check"><input type="checkbox" bind:checked={nets.dc} onchange={() => (netError = "")} /> Discord</label>
    <p class="muted indent">{t("Discord doesn't allow other programs to use your account and can block it for that. Only choose Discord if you accept that risk.")}</p>
    <label class="check"><input type="checkbox" bind:checked={nets.irc} onchange={() => (netError = "")} /> IRC</label>
    <p class="muted indent">{t("IRC needs no account: after this wizard you add a server (such as Libera.Chat) with your nickname and the channels to join.")}</p>
    {#each plugins as p (p.id)}
      <label class="check"><input type="checkbox" bind:checked={plugOn[p.id]} onchange={() => (netError = "")} /> {p.name}</label>
      <p class="muted indent">{t(p.description)}{#if p.settings.length}{" " + t("You log in after this wizard, in Preferences › Networks & accounts.")}{/if}</p>
    {/each}
    {#if netError}<p class="error-text">{netError}</p>{/if}
  {:else if steps[step] === "look"}
    <p>{t("How MultiZilla looks. A dark scheme is easy on the eyes in the evening.")}</p>
    <label class="row">{label("Colour sc&heme")}
      <select bind:value={scheme} onchange={() => { store.config.scheme = scheme; store.applyLook(); }}>
        <option value="Standaard">{t("Default")}</option><option value="Donker">{t("Dark")}</option><option value="Licht">{t("Light")}</option>
      </select>
    </label>
    <label class="row">{t("Text size (10 = normal):")} <NumberField min="7" max="20" bind:value={fontSize} /></label>
    <label class="check"><input type="checkbox" bind:checked={showTime} /> {t("Show timestamps with every message")}</label>
  {:else if steps[step] === "chats"}
    {#if android}
      <p>{t("As in ChatZilla, every conversation has its own tab at the bottom. Press and hold a tab to close or pin it.")}</p>
    {:else}
      <p>{t("As in ChatZilla, every conversation has its own tab at the bottom. Middle-clicking a tab closes it.")}</p>
    {/if}
    <label class="check"><input type="checkbox" bind:checked={autoOpen} /> {t("Open new private conversations in a tab automatically")}</label>
    <label class="check"><input type="checkbox" bind:checked={notify} /> {t("Show a notification for private messages and when someone mentions me")}</label>
  {:else}
    {#if android}
    <p class="pre">{t("Tap Finish to apply the settings.\n\nGood to know:\n•  ☰ at the top left shows your chats; the back button goes back to them.\n•  Press and hold a tab to close or pin it.\n•  Type /help in the input field for all commands.")}</p>
    {:else}
    <p class="pre">{t("Click Finish to apply the settings.\n\nGood to know:\n•  Ctrl+J opens a chat, Ctrl+O goes to the input line, Ctrl+K finds a friend or group, Ctrl+F searches in a conversation.\n•  Ctrl+S saves the current conversation as a text file.\n•  Type /help in the input field for all commands.")}</p>
    {/if}
  {/if}

  <div class="buttons">
    {#if step > 0}<button onclick={() => step--}>{label("< &Back")}</button>{/if}
    <span class="spacer"></span>
    {#if !first}<button onclick={() => (store.panel = null)}>{t("Cancel")}</button>{/if}
    <button class="primary" onclick={next}>{step === steps.length - 1 ? label("&Finish") : label("&Next >")}</button>
  </div>
</div>

<style>
  .wizard { padding: 6px 20px 14px; width: 560px; min-height: 340px; display: flex; flex-direction: column; }
  h2 { margin: 8px 0; }
  .top { display: flex; align-items: center; gap: 12px; }
  .top h2 { flex: 1; }
  .lang { max-width: 180px; }
  p { white-space: pre-line; }
  .row { display: flex; gap: 10px; align-items: center; margin: 8px 0; }
  .check { display: flex; gap: 6px; align-items: center; margin: 6px 0; }
  .indent { margin-left: 24px; }
  .buttons { display: flex; gap: 6px; margin-top: auto; padding-top: 14px; }
  .spacer { flex: 1; }
</style>
