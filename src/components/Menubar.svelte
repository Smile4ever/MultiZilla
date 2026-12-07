<script lang="ts">
  // The menu bar, as in ChatZilla: MultiZilla, Chat, Edit, View, Tabs, Help. Accounts live
  // in Preferences (MultiZilla › Accounts…), so there is no menu per network.
  import { openPath } from "@tauri-apps/plugin-opener";
  import { store, HOME } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import { api } from "../lib/api";
  import { command, HELP } from "../lib/commands";
  import { saveConversation } from "../lib/save";
  import { loadSmileys } from "../lib/emoticons";

  type Item = { text: string; key?: string; run?: () => void; check?: boolean; disabled?: boolean } | "-";
  let open = $state<string | null>(null);

  const cfg = (k: string) => Boolean(store.config[k]);
  const toggle = (k: string) => store.setConfig({ [k]: !store.config[k] });
  const prefs = (page = "general") => { store.prefsPage = page; store.panel = "prefs"; };
  const inChat = $derived(store.active !== HOME);
  const c = $derived(store.chats[store.active.split("~")[0]]);
  const tg = $derived(store.active.startsWith("tg:"));
  const panel = (p: typeof store.panel) => () => (store.panel = p);
  async function openLog() {
    const p = await api.logPath();
    if (p) openPath(p).catch((e) => store.error(String(e)));
  }
  function emoticons(style: string) {
    store.setConfig({ emoticons: style });
    if (style === "emesene") loadSmileys();
  }

  const menus = $derived<[string, Item[]][]>([
    [label("&MultiZilla"), [
      { text: label("&Accounts…"), key: "Ctrl+Shift+Y", run: () => prefs("accounts") },
      { text: label("&Preferences…"), key: "Ctrl+,", run: () => prefs() },
      { text: label("Settings &wizard…"), run: () => (store.panel = "wizard") },
      "-",
      { text: label("&Quit"), key: "Ctrl+Q", run: () => api.quit() },
    ]],
    [label("Ch&at"), [
      { text: label("&Open chat…"), key: "Ctrl+O", run: () => (store.panel = "open") },
      { text: label("&Join a group or channel…"), run: () => (store.panel = "open") },
      { text: label("New &group…"), disabled: !store.ready.tg, run: () => command(store.active, "/newgroup") },
      { text: label("New c&hannel…"), disabled: !store.ready.tg, run: () => command(store.active, "/newchannel") },
      { text: label("Add &contact…"), disabled: !store.ready.tg, run: () => store.info(t("Type /add +32470… First name Last name")) },
      { text: label("S&tories"), disabled: !store.ready.tg, run: panel("stories") },
      "-",
      { text: label("Send &file…"), disabled: !inChat, run: () => command(store.active, "/file") },
      { text: label("&Emoji, stickers and GIFs…"), key: "Ctrl+E", disabled: !inChat, run: panel("picker") },
      { text: label("&Record voice message"), key: "Ctrl+R", disabled: !inChat, run: () => window.dispatchEvent(new CustomEvent("mz-record")) },
      { text: label("Scheduled &messages"), disabled: !inChat || !tg, run: panel("scheduled") },
      "-",
      { text: label("Shared &media"), disabled: !inChat, run: panel("shared") },
      { text: label("To&pics"), disabled: !c?.forum, run: panel("topics") },
      { text: label("&Members"), disabled: !inChat || c?.kind === "private", run: () => { store.showMembers = !store.showMembers; if (store.showMembers) store.loadMembers(store.active.split("~")[0]); } },
      { text: label("Mana&ge…"), disabled: !inChat || c?.kind === "private", run: () => { store.managing = store.active.split("~")[0]; store.panel = "manage"; } },
      { text: label("&Save conversation…"), key: "Ctrl+S", disabled: !inChat, run: () => saveConversation(store.active) },
      "-",
      { text: c?.archived ? label("Un&archive") : label("&Archive"), disabled: !inChat || !tg, run: () => store.archive(store.active, !c?.archived) },
      { text: c?.muted ? label("&Unmute") : label("M&ute for 8 hours"), disabled: !inChat, run: () => store.setMuted(store.active, c?.muted ? 0 : 8 * 3600) },
      { text: label("&Delete or leave…"), disabled: !inChat, run: () => command(store.active, "/delete") },
    ]],
    [label("&Edit"), [
      { text: label("&Copy"), key: "Ctrl+C", run: () => document.execCommand("copy") },
      { text: label("Select &all"), key: "Ctrl+A", run: () => document.execCommand("selectAll") },
      "-",
      { text: label("&Find in this chat…"), key: "Ctrl+F", disabled: !inChat, run: () => { store.searchIn = store.active; store.panel = "search"; } },
      { text: label("&Search in all chats…"), key: "Ctrl+Shift+F", run: () => { store.searchIn = null; store.panel = "search"; } },
    ]],
    [label("C&ontacts"), [
      { text: label("&Import Google Contacts…"), run: panel("contacts") },
      { text: label("&Friends map"), key: "Ctrl+Shift+K", disabled: !store.contacts.length, run: panel("map") },
      { text: label("&Keywords and notify when online…"), run: () => prefs("watch") },
    ]],
    [label("&View"), [
      { text: label("Show &archived chats"), key: "Ctrl+Shift+A", check: store.showArchived, run: () => (store.showArchived = !store.showArchived) },
      { text: label("Show &timestamps"), check: cfg("show_time"), run: () => toggle("show_time") },
      { text: label("&Collapse consecutive messages"), check: cfg("collapse_msgs"), run: () => toggle("collapse_msgs") },
      { text: label("Friends and groups on the &right"), check: cfg("sidebar_right"), run: () => toggle("sidebar_right") },
      { text: label("Chat &header"), check: store.config.show_header !== false, run: () => store.setConfig({ show_header: store.config.show_header === false }) },
      "-",
      { text: label("Emoticons: &system emoji"), check: store.config.emoticons !== "emesene", run: () => emoticons("system") },
      { text: label("Emoticons: &emesene (classic smileys)"), check: store.config.emoticons === "emesene", run: () => emoticons("emesene") },
      "-",
      { text: label("&Larger text"), key: "Ctrl++", run: () => store.setConfig({ font_size: Math.min(20, Number(store.config.font_size ?? 10) + 1) }) },
      { text: label("&Smaller text"), key: "Ctrl+-", run: () => store.setConfig({ font_size: Math.max(7, Number(store.config.font_size ?? 10) - 1) }) },
      { text: label("&Normal text size"), key: "Ctrl+0", run: () => store.setConfig({ font_size: 10 }) },
    ]],
    [label("&Tabs"), [
      { text: label("&Next tab"), key: "Ctrl+PgDn", run: () => store.step(1) },
      { text: label("&Previous tab"), key: "Ctrl+PgUp", run: () => store.step(-1) },
      { text: label("Next &unread tab"), key: "Ctrl+Shift+U", run: () => store.nextUnread() },
      "-",
      { text: label("Move tab &left"), key: "Ctrl+Shift+PgUp", run: () => store.moveTab(-1) },
      { text: label("Move tab &right"), key: "Ctrl+Shift+PgDn", run: () => store.moveTab(1) },
      "-",
      { text: label("&Close tab"), key: "Ctrl+W", run: () => store.closeTab(store.active), disabled: store.active === HOME },
      { text: label("Close a&ll tabs"), key: "Ctrl+Shift+W", run: () => store.closeTabs("all") },
    ]],
    [label("&Help"), [
      { text: label("&Commands and keys"), run: () => { store.activate(HOME); for (const l of HELP) store.info(t(l)); } },
      { text: label("Open &log file"), run: openLog },
      { text: label("Open &settings folder"), run: () => openPath(store.settingsDir).catch((e) => store.error(String(e))) },
      "-",
      { text: label("&About {app}", { app: "MultiZilla" }), run: () => (store.panel = "about") },
    ]],
  ]);

  function choose(item: Item) {
    open = null;
    if (item !== "-" && !item.disabled) item.run?.();
  }
</script>

<svelte:window onclick={(e) => { if (!(e.target as Element).closest(".menubar")) open = null; }} />

<div class="menubar" role="menubar" tabindex="-1">
  {#each menus as [name, items]}
    <div class="menu">
      <button
        class:open={open === name}
        onclick={() => (open = open === name ? null : name)}
        onmouseenter={() => { if (open) open = name; }}
      >{name}</button>
      {#if open === name}
        <div class="drop" role="menu">
          {#each items as item}
            {#if item === "-"}
              <hr />
            {:else}
              <button role="menuitem" disabled={item.disabled} onclick={() => choose(item)}>
                <span class="check">{item.check ? "✓" : ""}</span>
                <span class="text">{item.text}</span>
                <span class="key">{item.key ?? ""}</span>
              </button>
            {/if}
          {/each}
        </div>
      {/if}
    </div>
  {/each}
</div>

<style>
  .menubar { display: flex; background: var(--panel); border-bottom: 1px solid var(--sep); padding: 0 2px; }
  .menu { position: relative; }
  .menu > button { border: 0; background: none; padding: 4px 9px; border-radius: 0; }
  .menu > button.open, .menu > button:hover { background: var(--select); }
  .drop {
    position: absolute; top: 100%; left: 0; z-index: 50; min-width: 320px; padding: 3px 0;
    background: var(--list-bg); border: 1px solid var(--sep); box-shadow: 0 4px 14px rgba(0, 0, 0, 0.18);
  }
  .drop button {
    display: grid; grid-template-columns: 18px 1fr auto; width: 100%; text-align: left;
    border: 0; border-radius: 0; background: none; padding: 4px 12px 4px 6px; gap: 4px;
  }
  .drop button:hover:not(:disabled) { background: var(--select); }
  .key { color: var(--list-off); padding-left: 18px; }
  .check { text-align: center; }
  hr { border: 0; border-top: 1px solid var(--sep); margin: 3px 0; }
</style>
