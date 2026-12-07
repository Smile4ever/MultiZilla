<script lang="ts">
  // The main window: menu bar; friends and groups next to the conversation; tabs at the
  // bottom; status bar. Panels (preferences, wizard, search, …) appear in the window, one
  // at a time; questions appear as a bar above the input line, never as extra windows.
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { store, HOME } from "./lib/store.svelte";
  import { label, t } from "./lib/i18n.svelte";
  import { api } from "./lib/api";
  import { saveConversation } from "./lib/save";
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
  import Members from "./components/Members.svelte";
  import Viewer from "./components/Viewer.svelte";
  import Player from "./components/Player.svelte";
  import AskBar from "./components/AskBar.svelte";
  import Search from "./components/Search.svelte";
  import SharedMedia from "./components/SharedMedia.svelte";
  import Picker from "./components/Picker.svelte";
  import Topics from "./components/Topics.svelte";
  import Stories from "./components/Stories.svelte";
  import Scheduled from "./components/Scheduled.svelte";
  import Forward from "./components/Forward.svelte";
  import Whois from "./components/Whois.svelte";
  import NewGroup from "./components/NewGroup.svelte";
  import Manage from "./components/Manage.svelte";
  import Contacts from "./components/Contacts.svelte";
  import FriendsMap from "./components/FriendsMap.svelte";

  let started = $state(false);
  let width = $state(260);
  let dropping = $state(false);

  onMount(async () => {
    try {
      await store.init();
    } catch (e) {
      // still open the window: the menus, preferences and wizard must keep working
      store.error(String(e));
    }
    width = Number(store.config.sash ?? 0) > 120 ? Number(store.config.sash) : 260;
    started = true;
    const win = getCurrentWindow();
    // closing: to the tray, or quit (also the hidden Discord window)
    win.onCloseRequested(async (e) => {
      e.preventDefault();
      if (store.config.close_to_tray) await win.hide();
      else await api.quit();
    });
    win.onResized(async () => {
      if (store.config.minimize_to_tray && (await win.isMinimized())) await win.hide();
    });
    // files dragged onto the window: send them to the open chat
    getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") dropping = store.active !== HOME;
      else if (p.type === "leave") dropping = false;
      else if (p.type === "drop") {
        dropping = false;
        if (store.active !== HOME && p.paths.length) store.sendFiles(store.active, p.paths);
      }
    });
  });

  // the tray icon: a red dot with unread messages, and the count in the tooltip and title
  $effect(() => {
    if (!started) return;
    const n = store.unreadCount();
    const tip = n ? t("MultiZilla – {n} unread chats", { n }) : "MultiZilla";
    api.setTray(n, store.notifyOn(), tip).catch(() => {});
    getCurrentWindow().setTitle(n ? `(${n}) MultiZilla` : "MultiZilla").catch(() => {});
  });

  // keyboard shortcuts of the menus
  function keys(e: KeyboardEvent) {
    const ctrl = e.ctrlKey || e.metaKey;
    if (!ctrl) return;
    const k = e.key.toLowerCase();
    const prefs = (page: string) => { store.prefsPage = page; store.panel = "prefs"; };
    const inChat = store.active !== HOME;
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
      q: () => api.quit(),
      e: () => { if (inChat) store.panel = "picker"; },
      r: () => { if (inChat) window.dispatchEvent(new CustomEvent("mz-record")); },
      s: () => { if (inChat) saveConversation(store.active); },
      f: () => { store.searchIn = e.shiftKey || !inChat ? null : store.active; store.panel = "search"; },
    };
    if (e.shiftKey && k === "y") return run(() => prefs("accounts"));
    if (e.shiftKey && k === "u") return run(() => store.nextUnread());
    if (e.shiftKey && k === "a") return run(() => (store.showArchived = !store.showArchived));
    if (e.shiftKey && k === "k") return run(() => { if (store.contacts.length) store.panel = "map"; });
    if (k === "k") return run(() => document.querySelector<HTMLInputElement>(".search")?.focus());
    if (k === "tab") return run(() => store.step(e.shiftKey ? -1 : 1));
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

  const close = () => (store.panel = null);
  const titles = $derived<Record<string, string>>({
    search: store.searchIn ? t("Search in {chat}", { chat: store.title(store.searchIn) }) : t("Search in all chats"),
    shared: t("Shared media of {chat}", { chat: store.title(store.active) }),
    picker: t("Emoji, stickers and GIFs"),
    topics: t("Topics of {chat}", { chat: store.title(store.active) }),
    stories: t("Stories"),
    scheduled: t("Scheduled messages"),
    forward: t("Forward to…"),
    whois: t("Who is it?"),
    newgroup: t("New group or channel"),
    manage: t("Manage {chat}", { chat: store.title(store.managing ?? "") }),
    contacts: t("Google Contacts"),
    map: t("Friends map"),
  });
</script>

<svelte:window onkeydown={keys} />

<div class="app">
  <Menubar />
  <div class="main" class:right={store.config.sidebar_right} style:grid-template-columns={store.config.sidebar_right ? `1fr 4px ${width}px` : `${width}px 4px 1fr`}>
    <Sidebar />
    <div class="sash" role="separator" onpointerdown={drag}></div>
    <section class="chat" class:dropping>
      {#if store.active !== HOME}
        <ChatHeader chat={store.active} />
      {:else}
        <header class="home">
          <b>MultiZilla</b>
          {#each ["tg", "dc"] as const as n}
            {#if store.identity[n]}<span class="muted">· {n === "tg" ? "Telegram" : "Discord"}: {store.identity[n]?.name}</span>{/if}
          {/each}
          {#if store.demo}<span class="demo">{t("demo mode: made-up chats")}</span>{/if}
        </header>
      {/if}
      <div class="body">
        {#key store.active}
          <MessageList chat={store.active} />
        {/key}
        {#if store.showMembers && store.active !== HOME && store.chats[store.active.split("~")[0]]?.kind !== "private"}
          <Members chat={store.active} />
        {/if}
      </div>
      {#if store.ask}<AskBar />{/if}
      <InputLine chat={store.active} />
      {#if dropping}<div class="drop">{t("Drop to send to {chat}", { chat: store.title(store.active) })}</div>{/if}
    </section>
  </div>
  {#if store.player}<Player />{/if}
  <Tabs />
  <StatusBar />
</div>

{#if started && store.panel === "prefs"}
  <Overlay title={label("&Preferences…").replace("…", "")} onclose={close}><Prefs /></Overlay>
{:else if started && store.panel === "wizard"}
  <Overlay title={t("{app} – settings wizard", { app: "MultiZilla" })} onclose={store.isNew ? undefined : close}><Wizard /></Overlay>
{:else if started && store.panel === "open"}
  <Overlay title={label("&Open chat…").replace("…", "")} onclose={close}><OpenChat /></Overlay>
{:else if started && store.panel === "about"}
  <Overlay title={label("&About {app}", { app: "MultiZilla" })} onclose={close}>
    <div class="about">
      <h2>MultiZilla 0.4</h2>
      <p>{t("Telegram and Discord side by side, in the style of ChatZilla.")}</p>
      <p class="muted">Tauri · Svelte · Rust · TDLib</p>
      <p class="muted selectable">{t("Settings and session: {folder}", { folder: store.settingsDir })}</p>
    </div>
  </Overlay>
{:else if started && store.panel}
  <Overlay title={titles[store.panel] ?? ""} onclose={close}>
    {#if store.panel === "search"}<Search />
    {:else if store.panel === "shared"}<SharedMedia />
    {:else if store.panel === "picker"}<Picker />
    {:else if store.panel === "topics"}<Topics />
    {:else if store.panel === "stories"}<Stories />
    {:else if store.panel === "scheduled"}<Scheduled />
    {:else if store.panel === "forward"}<Forward />
    {:else if store.panel === "whois"}<Whois />
    {:else if store.panel === "newgroup"}<NewGroup />
    {:else if store.panel === "manage"}<Manage />
    {:else if store.panel === "contacts"}<Contacts />
    {:else if store.panel === "map"}<FriendsMap />
    {/if}
  </Overlay>
{/if}
{#if store.viewer}<Viewer />{/if}
<ContextMenu />

<style>
  .app { display: grid; grid-template-rows: auto minmax(0, 1fr) auto auto auto; height: 100vh; overflow: hidden; }
  /* the window never scrolls as a whole: only the friends list and the messages do */
  .main { display: grid; min-height: 0; grid-template-rows: minmax(0, 1fr); }
  .main.right :global(.sidebar) { order: 3; }
  .main.right .sash { order: 2; }
  .main.right .chat { order: 1; }
  .sash { cursor: col-resize; background: var(--sep); }
  .chat { display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--bg); position: relative; }
  .body { flex: 1; display: flex; min-height: 0; }
  .body > :global(.messages) { flex: 1; }
  .home { padding: 8px 12px; background: var(--header-bg); border-bottom: 1px solid var(--sep); display: flex; gap: 8px; flex-wrap: wrap; }
  .demo { background: var(--attention); padding: 0 6px; border-radius: 3px; }
  .about { padding: 6px 24px 18px; max-width: 460px; }
  .drop { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; background: rgba(58, 106, 208, 0.18); border: 3px dashed var(--accent); font-size: 18px; pointer-events: none; }
</style>
