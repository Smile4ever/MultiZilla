<script lang="ts">
  // The main window: menu bar; friends and groups next to the conversation; tabs at the
  // bottom; status bar. Panels (preferences, wizard, search, …) appear in the window, one
  // at a time; a question is a small popup in the middle of the conversation, messages for
  // you (errors, something done) a bar above the input line; never extra windows.
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { store, HOME, MAP, PREFS, RELEASES, isChat } from "./lib/store.svelte";
  import { label, t } from "./lib/i18n.svelte";
  import { api } from "./lib/api";
  import { saveConversation } from "./lib/save";
  import appIcon from "../src-tauri/icons/128x128.png";
  import Menubar from "./components/Menubar.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import ChatHeader from "./components/ChatHeader.svelte";
  import PinnedBar from "./components/PinnedBar.svelte";
  import MessageList from "./components/MessageList.svelte";
  import Frequent from "./components/Frequent.svelte";
  import HomeHeader from "./components/HomeHeader.svelte";
  import InputLine from "./components/InputLine.svelte";
  import Tabs from "./components/Tabs.svelte";
  import StatusBar from "./components/StatusBar.svelte";
  import Overlay from "./components/Overlay.svelte";
  import Prefs from "./components/Prefs.svelte";
  import Wizard from "./components/Wizard.svelte";
  import OpenChat from "./components/OpenChat.svelte";
  import Rooms from "./components/Rooms.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";
  import { ctx, fallbackMenu, trimCopy } from "./lib/contextmenu.svelte";
  import Members from "./components/Members.svelte";
  import Viewer from "./components/Viewer.svelte";
  import Player from "./components/Player.svelte";
  import AskPopup from "./components/AskPopup.svelte";
  import Notices from "./components/Notices.svelte";
  import CallBar from "./components/CallBar.svelte";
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
  import AddAccount from "./components/AddAccount.svelte";
  import Contacts from "./components/Contacts.svelte";
  import FriendsMap from "./components/FriendsMap.svelte";
  import Choose from "./components/Choose.svelte";

  const GITHUB = "https://github.com/Smile4ever/MultiZilla";
  let checkingUpdate = $state(false);
  let started = $state(false);
  // the core doesn't answer the very first question: say so instead of an empty window
  let slowStart = $state(false);
  setTimeout(() => { if (!started) slowStart = true; }, 4000);
  let width = $state(260);
  let dropping = $state(false);

  // A narrow screen (a phone, or a narrow window): the chat list fills the screen, choosing a
  // chat shows the conversation instead, and Back (Android's back button too) returns to it.
  const narrowQuery = window.matchMedia("(max-width: 700px)");
  store.narrow = narrowQuery.matches;
  narrowQuery.addEventListener("change", (e) => (store.narrow = e.matches));
  // the same, a phone on its side or an upright tablet: no room for the member list beside the
  // conversation
  const smallQuery = window.matchMedia("(max-width: 700px), (max-height: 500px) and (pointer: coarse), (max-width: 1000px) and (pointer: coarse)");
  store.small = smallQuery.matches;
  smallQuery.addEventListener("change", (e) => (store.small = e.matches));
  // Android's back button (MainActivity.kt asks this first): closes what is on top, an open
  // menu first. False when there is nothing to go back from: Android then leaves the app.
  // Not through the page's history: the WebView skips entries added without a tap, so after
  // a back that only closed a menu, the next one left the app instead of the conversation.
  function back(): boolean {
    if (ctx.open) ctx.open = false;
    else if (ctx.drop) ctx.drop();
    else if (ctx.bar) ctx.bar = false;
    else if (store.ask) store.ask = null;
    else if (store.viewer) store.closeViewer();
    else if (store.panel && !(store.panel === "wizard" && store.isNew)) {
      if (store.panel === "choose") store.choice = null;
      store.panel = null;
    }
    // a page of Preferences: back to its list of pages
    else if (store.narrow && store.active === PREFS && !store.prefsMenu) store.prefsMenu = true;
    else if (store.narrow && !store.listOpen) store.listOpen = true;
    // the chat list: what you were looking for first
    else if (store.filter) store.filter = "";
    else return false;
    return true;
  }
  (window as unknown as { mzBack: () => boolean }).mzBack = back;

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
    // minimizing (to the tray, or not at all from the taskbar button) is handled in Rust
    // files dragged onto the window: send them to the open chat
    getCurrentWebview()
      .onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") dropping = isChat(store.active);
      else if (p.type === "leave") dropping = false;
      else if (p.type === "drop") {
        dropping = false;
        if (isChat(store.active) && p.paths.length) store.sendFiles(store.active, p.paths);
      }
      })
      // Android has no dropping of files
      .catch((e) => console.warn("drag and drop:", e));
  });

  // the tray icon: a red dot with unread messages, and the count in the tooltip and title
  $effect(() => {
    if (!started) return;
    const n = store.unreadCount();
    const tip = n ? t("MultiZilla – {n} unread chats", { n }) : "MultiZilla";
    api.setTray(n, store.notifyOn(), tip).catch(() => {});
    getCurrentWindow().setTitle(n ? `(${n}) MultiZilla` : "MultiZilla").catch(() => {});
  });

  // Esc in a search or text field with something in it empties it first (a second Esc
  // closes the panel). Captured before the panels' own Esc.
  function escapeClears(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    const el = e.target;
    if (!(el instanceof HTMLInputElement) || !["text", "search", ""].includes(el.type) || !el.value) return;
    e.preventDefault();
    e.stopPropagation();
    el.value = "";
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }
  $effect(() => {
    window.addEventListener("keydown", escapeClears, true);
    return () => window.removeEventListener("keydown", escapeClears, true);
  });

  // keyboard shortcuts of the menus
  function keys(e: KeyboardEvent) {
    const ctrl = e.ctrlKey || e.metaKey;
    // F6 / Shift+F6: from the list of friends to the conversation to the input line
    if (e.key === "F6") {
      e.preventDefault();
      const zones = [".sidebar .search", ".messages", ".input textarea"].map((s) => document.querySelector<HTMLElement>(s)).filter((x): x is HTMLElement => !!x);
      const now = zones.findIndex((z) => z.contains(document.activeElement));
      zones[(now + (e.shiftKey ? -1 : 1) + zones.length) % zones.length]?.focus();
      return;
    }
    // Alt+← / Alt+→: back and forward through the tabs you looked at
    if (e.altKey && !ctrl && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      e.preventDefault();
      if (e.key === "ArrowLeft") store.goBack();
      else store.goForward();
      return;
    }
    // Alt+1 … Alt+9: that tab (9: the last one)
    if (e.altKey && !ctrl && /^[1-9]$/.test(e.key)) {
      e.preventDefault();
      store.goToTab(Number(e.key));
      return;
    }
    if (!ctrl) return;
    const k = e.key.toLowerCase();
    const prefs = (page: string) => store.openPrefs(page);
    const inChat = isChat(store.active);
    const actions: Record<string, () => void> = {
      o: () => { store.panel = null; store.focusInput(); },
      j: () => (store.panel = "open"),
      ",": () => store.openPrefs(),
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
    if (e.shiftKey && k === "k") return run(() => { if (store.contacts.length) store.addTab(MAP); });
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

  // the member list: groups, and channels whose members you may see (not private chats)
  const membersFit = $derived.by(() => {
    const base = store.active.split("~")[0];
    const c = store.chats[base];
    if (!c || store.active === HOME) return false;
    return c.kind === "group" || (c.kind === "channel" && !!store.facts[base]?.can_members);
  });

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
    addaccount: t("Add an account"),
    rooms: label("&Join a group or channel…").replace("…", ""),
    members: t("Members"),
  });
</script>

<svelte:window onkeydown={keys} oncontextmenu={fallbackMenu} oncopy={trimCopy} onmouseup={(e) => { if (e.button === 3) { e.preventDefault(); store.goBack(); } else if (e.button === 4) { e.preventDefault(); store.goForward(); } }} />

<div class="app" class:narrow={store.narrow} class:mobile={store.mobile}>
  {#if store.mobile}
  <!-- Android: one bar, as its other chat apps have it: back to the chat list, the chat with its
       buttons, and the ⋮ menu -->
  {@const conversation = !store.narrow || !store.listOpen}
  <div class="top appbar">
    {#if store.narrow && conversation}
      {@const to = store.active === PREFS && !store.prefsMenu ? t("Preferences") : t("Chats")}
      <button class="tolist" onclick={back} title={to} aria-label={to}>←</button>
    {/if}
    {#if conversation && isChat(store.active) && store.chats[store.active.split("~")[0]]}
      <ChatHeader chat={store.active} bar />
    {:else}
      <span class="name">{conversation ? store.title(store.active) : "MultiZilla"}</span>
    {/if}
    <Menubar />
  </div>
  {:else}
  <div class="top">
    {#if store.narrow && !store.listOpen}
      <button class="tolist" onclick={() => (store.listOpen = true)} title={t("Chats")} aria-label={t("Chats")}>☰</button>
    {/if}
    <Menubar />
  </div>
  {/if}
  {#if store.config.tabs_top}<Tabs top />{/if}
  <div class="main" class:right={store.config.sidebar_right} class:list={store.narrow && store.listOpen} style:grid-template-columns={store.narrow ? "minmax(0, 1fr)" : store.config.sidebar_right ? `1fr 4px ${width}px` : `${store.mobile ? Math.max(width, 280) : width}px 4px minmax(0, 1fr)`}>
    {#if !store.narrow || store.listOpen}<Sidebar />{/if}
    {#if !store.narrow}<div class="sash" role="separator" onpointerdown={drag}></div>{/if}
    {#if !store.narrow || !store.listOpen}
    <section class="chat" class:dropping>
      {#if store.mobile && isChat(store.active)}
        <PinnedBar chat={store.active} />
      {:else if store.mobile && store.active !== HOME}
        <!-- its name is in the bar at the top -->
      {:else if store.active === MAP || store.active === PREFS}
        <header class="home"><b>{store.title(store.active)}</b></header>
      {:else if isChat(store.active)}
        <ChatHeader chat={store.active} />
      {:else}
        <!-- MultiZilla's version and every plugin in use: version, connected, as whom -->
        <HomeHeader />
      {/if}
      <div class="body">
        {#if store.active === MAP}
          <FriendsMap />
        {:else if store.active === PREFS}
          {#if started}<Prefs />{/if}
        {:else if store.active === HOME}
          <!-- MultiZilla's own tab: the chats you use most, above its info lines -->
          <div class="homebody">
            {#if started && store.config.home_frequent !== false}<Frequent />{/if}
            <MessageList chat={HOME} />
          </div>
        {:else}
          {#key store.active}
            <MessageList chat={store.active} />
          {/key}
        {/if}
        {#if store.showMembers && membersFit && isChat(store.active) && !store.small}
          <Members chat={store.active} />
        {/if}
      </div>
      {#if store.call}<CallBar />{/if}
      <Notices />
      {#if store.active !== PREFS}<InputLine chat={isChat(store.active) ? store.active : HOME} />{/if}
      {#if dropping}<div class="drop">{t("Drop to send to {chat}", { chat: store.title(store.active) })}</div>{/if}
      {#if store.ask}<AskPopup fixed={store.mobile} />{/if}
    </section>
    {/if}
  </div>
  <!-- a phone showing the chat list: no conversation to put them in -->
  {#if store.narrow && store.listOpen}
    {#if store.call}<CallBar />{/if}
    <Notices />
    {#if store.ask}<AskPopup fixed />{/if}
  {/if}
  {#if store.player}<Player />{/if}
  {#if !store.config.tabs_top}<Tabs />{/if}
  <!-- a phone shows the network states with the chat list; the conversation gets the room -->
  {#if !store.mobile || (store.narrow ? store.listOpen : !store.small)}<StatusBar />{/if}
</div>

{#if !started && slowStart}
  <div class="slow" role="alert">
    <b>{t("MultiZilla is not answering while starting.")}</b>
    <p>{t("The interface is waiting for MultiZilla's core. Its log says where it stopped: multizilla.log in {folder}.", { folder: "%LOCALAPPDATA%\\org.itsafeature.MultiZilla\\logs" })}</p>
  </div>
{/if}
{#if started && store.panel === "wizard"}
  <Overlay title={t("{app} – settings wizard", { app: "MultiZilla" })} onclose={store.isNew ? undefined : close}><Wizard /></Overlay>
{:else if started && store.panel === "choose" && store.choice}
  <Overlay title={store.choice.title} onclose={() => { store.choice = null; close(); }}><Choose /></Overlay>
{:else if started && store.panel === "open"}
  <Overlay title={label("&Open chat…").replace("…", "")} onclose={close}><OpenChat /></Overlay>
{:else if started && store.panel === "about"}
  <Overlay title={label("&About {app}", { app: "MultiZilla" })} onclose={close}>
    <div class="about">
      <div class="head">
        <img class="logo" src={appIcon} alt="" width="48" height="48" />
        <div>
          <h2>MultiZilla {store.version}</h2>
          <div class="muted selectable">{t("Built on {time}", { time: store.buildTime })}</div>
          {#if store.engine}<div class="muted selectable">{t("Shown with {engine}", { engine: store.engine })}</div>{/if}
        </div>
      </div>
      <p>{t("Telegram, Discord, Matrix and IRC side by side, in the style of ChatZilla.")}</p>
      <p>{t("Made by {author}", { author: "Geoffrey De Belie" })}</p>
      <p><a href={GITHUB} onclick={(e) => { e.preventDefault(); openUrl(GITHUB).catch((err) => store.error(String(err))); }}>{GITHUB}</a></p>
      <!-- a newer release on GitHub: where to get it; otherwise a button to look -->
      <div class="update">
        {#if store.update?.latest}
          {@const url = store.update.url ?? RELEASES}
          <b>{t("MultiZilla {version} is out.", { version: store.update.latest })}</b>
          <a href={url} onclick={(e) => { e.preventDefault(); openUrl(url).catch((err) => store.error(String(err))); }}>{t("Download it from GitHub")}</a>
        {:else}
          <button disabled={checkingUpdate} onclick={async () => { checkingUpdate = true; await store.checkUpdate(true); checkingUpdate = false; }}>{checkingUpdate ? t("Checking…") : t("Check for a new version")}</button>
        {/if}
      </div>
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
    {:else if store.panel === "addaccount"}<AddAccount />
    {:else if store.panel === "rooms"}<Rooms />
    {:else if store.panel === "contacts"}<Contacts />
    {:else if store.panel === "members"}<Members chat={store.active} panel />
    {/if}
  </Overlay>
{/if}
{#if store.viewer}<Viewer />{/if}
<ContextMenu />

<style>
  .app { display: flex; flex-direction: column; height: 100vh; overflow: hidden; }
  .top { display: flex; align-items: stretch; background: var(--panel); }
  .top > :global(.menubar) { flex: 1; min-width: 0; flex-wrap: wrap; }
  .tolist { border: 0; border-bottom: 1px solid var(--sep); border-radius: 0; background: none; padding: 2px 12px; font-size: 1.2em; }
  .appbar { flex: none; min-height: 56px; align-items: center; border-bottom: 1px solid var(--sep); }
  .appbar > :global(.menubar) { flex: none; border: 0; padding: 0; }
  .appbar .tolist { flex: none; width: 48px; min-height: 48px; border: 0; padding: 0; font-size: 1.4em; }
  .appbar .name { flex: 1; min-width: 0; padding: 0 14px; font-weight: 600; font-size: 1.2em; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .appbar .tolist + .name { padding-left: 4px; }
  /* the window never scrolls as a whole: only the friends list and the messages do */
  .main { display: grid; flex: 1 1 0; min-height: 0; grid-template-rows: minmax(0, 1fr); }
  .main.right :global(.sidebar) { order: 3; }
  .main.right .sash { order: 2; }
  .main.right .chat { order: 1; }
  .sash { cursor: col-resize; background: var(--sep); }
  /* a phone with its keyboard open (a short window): the conversation and the input line get
     the room, not the tab bar and the network status */
  /* Android: a long press opens a message's menu (Copy text is in it), not a text selection
     whose handles cover that menu */
  .mobile :global(.messages) { user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; }
  @media (max-height: 560px) {
    .narrow > :global(.tabbar), .narrow > :global(.status), .mobile > :global(.tabbar) { display: none; }
  }
  .chat { display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--bg); position: relative; }
  .body { flex: 1; display: flex; min-height: 0; }
  .body > :global(.messages) { flex: 1; }
  .homebody { flex: 1; display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .homebody > :global(.messages) { flex: 1; min-height: 0; }
  .home { padding: 8px 12px; background: var(--header-bg); border-bottom: 1px solid var(--sep); display: flex; gap: 8px; flex-wrap: wrap; }
  .about { padding: 6px 24px 18px; max-width: 460px; }
  .slow { position: fixed; z-index: 200; left: 50%; top: 40%; transform: translate(-50%, -50%); max-width: 460px; padding: 14px 18px; background: #c62828; color: #fff; border-radius: 6px; box-shadow: 0 6px 24px rgba(0, 0, 0, 0.3); }
  .about .update { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin: 10px 0; }
  .about .head { display: flex; align-items: center; gap: 12px; margin: 12px 0; }
  .about h2 { margin: 0 0 2px; }
  .drop { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; background: rgba(58, 106, 208, 0.18); border: 3px dashed var(--accent); font-size: 18px; pointer-events: none; }
</style>
