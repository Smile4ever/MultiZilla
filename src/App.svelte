<script lang="ts">
  // The main window: menu bar; friends and groups next to the conversation; tabs at the
  // bottom; status bar. Panels (preferences, wizard, open chat) appear in the window.
  import { onMount } from "svelte";
  import { store, HOME } from "./lib/store.svelte";
  import { label, t } from "./lib/i18n.svelte";
  import Menubar from "./components/Menubar.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import ChatHeader from "./components/ChatHeader.svelte";
  import MessageList from "./components/MessageList.svelte";
  import InputLine from "./components/InputLine.svelte";
  import Tabs from "./components/Tabs.svelte";
  import StatusBar from "./components/StatusBar.svelte";
  import Overlay from "./components/Overlay.svelte";
  import Prefs from "./components/Prefs.svelte";
  import Wizard from "./components/Wizard.svelte";
  import OpenChat from "./components/OpenChat.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";

  let started = $state(false);
  let width = $state(260);

  onMount(async () => {
    await store.init();
    width = Number(store.config.sash ?? 0) > 120 ? Number(store.config.sash) : 260;
    started = true;
  });

  // keyboard shortcuts of the menus
  function keys(e: KeyboardEvent) {
    const ctrl = e.ctrlKey || e.metaKey;
    if (!ctrl) return;
    const k = e.key.toLowerCase();
    const prefs = (page: string) => { store.prefsPage = page; store.panel = "prefs"; };
    const actions: Record<string, () => void> = {
      o: () => (store.panel = "open"),
      j: () => (store.panel = "open"),
      ",": () => prefs("general"),
      w: () => (e.shiftKey ? store.closeTabs("all") : store.closeTab(store.active)),
      pagedown: () => (e.shiftKey ? store.moveTab(1) : store.step(1)),
      pageup: () => (e.shiftKey ? store.moveTab(-1) : store.step(-1)),
      "+": () => store.setConfig({ font_size: Math.min(20, Number(store.config.font_size ?? 10) + 1) }),
      "=": () => store.setConfig({ font_size: Math.min(20, Number(store.config.font_size ?? 10) + 1) }),
      "-": () => store.setConfig({ font_size: Math.max(7, Number(store.config.font_size ?? 10) - 1) }),
      "0": () => store.setConfig({ font_size: 10 }),
    };
    if (e.shiftKey && k === "y") return run(() => prefs("accounts"));
    if (e.shiftKey && k === "u") return run(() => store.nextUnread());
    if (e.shiftKey && k === "a") return run(() => (store.showArchived = !store.showArchived));
    if (k === "k") return run(() => document.querySelector<HTMLInputElement>(".search")?.focus());
    if (actions[k]) run(actions[k]);

    function run(f: () => void) {
      e.preventDefault();
      f();
    }
  }

  // dragging the line between the sidebar and the conversation
  function drag(e: PointerEvent) {
    const right = store.config.sidebar_right;
    const startX = e.clientX, startW = width;
    const move = (m: PointerEvent) => { width = Math.max(160, Math.min(520, startW + (right ? startX - m.clientX : m.clientX - startX))); };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      store.setConfig({ sash: width });
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
</script>

<svelte:window onkeydown={keys} />

<div class="app">
  <Menubar />
  <div class="main" class:right={store.config.sidebar_right} style:grid-template-columns={store.config.sidebar_right ? `1fr 4px ${width}px` : `${width}px 4px 1fr`}>
    <Sidebar />
    <div class="sash" role="separator" onpointerdown={drag}></div>
    <section class="chat">
      {#if store.active !== HOME}
        <ChatHeader chat={store.active} />
      {:else}
        <header class="home">
          <b>MultiZilla</b>
          {#each ["tg", "dc"] as const as n}
            {#if store.identity[n]}<span class="muted">· {n === "tg" ? "Telegram" : "Discord"}: {store.identity[n]?.name}</span>{/if}
          {/each}
        </header>
      {/if}
      {#key store.active}
        <MessageList chat={store.active} />
      {/key}
      <InputLine chat={store.active} />
    </section>
  </div>
  <Tabs />
  <StatusBar />
</div>

{#if started && store.panel === "prefs"}
  <Overlay title={label("&Preferences…").replace("…", "")} onclose={() => (store.panel = null)}><Prefs /></Overlay>
{:else if started && store.panel === "wizard"}
  <Overlay title={t("{app} – settings wizard", { app: "MultiZilla" })} onclose={store.isNew ? undefined : () => (store.panel = null)}><Wizard /></Overlay>
{:else if started && store.panel === "open"}
  <Overlay title={label("&Open chat…").replace("…", "")} onclose={() => (store.panel = null)}><OpenChat /></Overlay>
{:else if started && store.panel === "about"}
  <Overlay title={label("&About {app}", { app: "MultiZilla" })} onclose={() => (store.panel = null)}>
    <div class="about">
      <h2>MultiZilla 0.4</h2>
      <p>{t("Telegram and Discord side by side, in the style of ChatZilla.")}</p>
      <p class="muted">Tauri · Svelte · Rust · TDLib</p>
      <p class="muted selectable">{t("Settings and session: {folder}", { folder: store.settingsDir })}</p>
    </div>
  </Overlay>
{/if}
<ContextMenu />

<style>
  .app { display: grid; grid-template-rows: auto 1fr auto auto; height: 100vh; }
  .main { display: grid; min-height: 0; }
  .main.right :global(.sidebar) { order: 3; }
  .main.right .sash { order: 2; }
  .main.right .chat { order: 1; }
  .sash { cursor: col-resize; background: var(--sep); }
  .chat { display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--bg); }
  .home { padding: 8px 12px; background: var(--header-bg); border-bottom: 1px solid var(--sep); display: flex; gap: 8px; flex-wrap: wrap; }
  .about { padding: 6px 24px 18px; max-width: 460px; }
</style>
