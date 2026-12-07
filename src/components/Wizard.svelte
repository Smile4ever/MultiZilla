<script lang="ts">
  // The settings wizard: the first time by itself, later via MultiZilla › Settings wizard….
  // It asks which networks you use; after Finish only those start.
  import { api, type NetId } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { label, languages, setLanguage, t } from "../lib/i18n.svelte";

  let step = $state(0);
  const first = store.isNew;
  let language = $state(String(store.config.language ?? "en"));
  let nets = $state<Record<NetId, boolean>>({
    tg: !first && store.networks.includes("tg"),
    dc: !first && store.networks.includes("dc"),
  });
  let scheme = $state(String(store.config.scheme ?? "Standaard"));
  let fontSize = $state(Number(store.config.font_size ?? 10));
  let showTime = $state(store.config.show_time !== false);
  let autoOpen = $state(Boolean(store.config.auto_open_private));
  let notify = $state(store.config.notify !== false);
  let netError = $state("");
  const steps = ["welcome", "networks", "look", "chats", "done"];

  function next() {
    if (steps[step] === "networks" && !nets.tg && !nets.dc) {
      netError = t("Choose at least one network.");
      return;
    }
    if (step < steps.length - 1) step++;
    else finish();
  }

  async function finish() {
    const chosen = (["tg", "dc"] as NetId[]).filter((n) => nets[n]);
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
    if (start.includes("dc")) api.dcStart().catch((e) => store.error(String(e)));
    if (start.includes("tg")) await api.tgStart();
  }
</script>

<div class="wizard">
  {#if steps[step] === "welcome"}
    <h2>{t("Welcome to {app}", { app: "MultiZilla" })}</h2>
    <p>{t("This wizard helps you choose the most important settings in a few steps: the networks you use, the appearance, how conversations open, notifications, the system tray and the spell checker.\n\nYou can change everything later via {app} › Preferences (Ctrl+,), or start this wizard again via {app} › Settings wizard…", { app: "MultiZilla" })}</p>
    <label class="row">{t("Language:")}
      <select bind:value={language} onchange={() => setLanguage(language)}>
        {#each languages as [code, name]}<option value={code}>{code === "auto" ? t(name) : name}</option>{/each}
      </select>
    </label>
  {:else if steps[step] === "networks"}
    <h2>{t("Networks")}</h2>
    <p>{t("Which networks do you want to use in {app}? You can choose both: their chats then sit side by side in the same window. You log in to each right after this wizard.", { app: "MultiZilla" })}</p>
    <label class="check"><input type="checkbox" bind:checked={nets.tg} onchange={() => (netError = "")} /> Telegram</label>
    <label class="check"><input type="checkbox" bind:checked={nets.dc} onchange={() => (netError = "")} /> Discord</label>
    <p class="muted indent">{t("Discord doesn't allow other programs to use your account and can block it for that. Only choose Discord if you accept that risk.")}</p>
    {#if netError}<p class="error-text">{netError}</p>{/if}
  {:else if steps[step] === "look"}
    <h2>{t("Appearance")}</h2>
    <p>{t("How MultiZilla looks. A dark scheme is easy on the eyes in the evening.")}</p>
    <label class="row">{label("Colour sc&heme")}
      <select bind:value={scheme} onchange={() => { store.config.scheme = scheme; store.applyLook(); }}>
        <option value="Standaard">{t("Default")}</option><option value="Donker">{t("Dark")}</option><option value="Licht">{t("Light")}</option>
      </select>
    </label>
    <label class="row">{t("Text size (10 = normal):")} <input type="number" min="7" max="20" bind:value={fontSize} /></label>
    <label class="check"><input type="checkbox" bind:checked={showTime} /> {t("Show timestamps with every message")}</label>
  {:else if steps[step] === "chats"}
    <h2>{t("Conversations")}</h2>
    <p>{t("As in ChatZilla, every conversation has its own tab at the bottom. Middle-clicking a tab closes it.")}</p>
    <label class="check"><input type="checkbox" bind:checked={autoOpen} /> {t("Open new private conversations in a tab automatically")}</label>
    <label class="check"><input type="checkbox" bind:checked={notify} /> {t("Show a notification for private messages and when someone mentions me")}</label>
  {:else}
    <h2>{t("Done")}</h2>
    <p class="pre">{t("Click Finish to apply the settings.\n\nGood to know:\n•  Ctrl+O opens a chat, Ctrl+K finds a friend or group, Ctrl+F searches in a conversation.\n•  Ctrl+S saves the current conversation as a text file.\n•  Type /help in the input field for all commands.")}</p>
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
  p { white-space: pre-line; }
  .row { display: flex; gap: 10px; align-items: center; margin: 8px 0; }
  .check { display: flex; gap: 6px; align-items: center; margin: 6px 0; }
  .indent { margin-left: 24px; }
  .buttons { display: flex; gap: 6px; margin-top: auto; padding-top: 14px; }
  .spacer { flex: 1; }
</style>
