<script lang="ts">
  // The menu bar, as in ChatZilla: MultiZilla, Chat, Edit, Contacts, Tabs, Help. Accounts live
  // in Preferences (MultiZilla › Accounts…), so there is no menu per network; what the View
  // menu held is in Preferences › Appearance.
  import { store, HOME, MAP, isChat } from "../lib/store.svelte";
  import { label as plainLabel, t } from "../lib/i18n.svelte";
  import { api } from "../lib/api";
  import { command, HELP } from "../lib/commands";
  import { saveConversation } from "../lib/save";
  import { ctx } from "../lib/contextmenu.svelte";

  type Item = { text: string; key?: string; run?: () => void; check?: boolean; disabled?: boolean } | "-";
  let open = $state<string | null>(null);
  /** on a phone: the list of menus under ⋮ is open */
  const ALL = "\u0000all";
  // shared, so that Android's back button can close the open menu (App.svelte)
  $effect(() => { ctx.bar = open !== null; });
  $effect(() => { if (!ctx.bar) open = null; });
  /** the highlighted item of the open menu (keyboard) */
  let hi = $state(-1);
  /** Alt is held: the access keys show underlined, as in Windows */
  let alt = $state(false);

  // label(): the text without its "&", remembering which letter it marked
  const access = new Map<string, string>();
  function label(text: string, vars?: Record<string, string | number>): string {
    const raw = t(text, vars);
    const plain = plainLabel(text, vars);
    const at = raw.search(/&(?=\S)/);
    if (at >= 0) access.set(plain, raw[at + 1].toLowerCase());
    return plain;
  }
  /** the text split around its access key, to underline it */
  function parts(text: string): [string, string, string] {
    const k = access.get(text);
    const i = k ? text.toLowerCase().indexOf(k) : -1;
    return i < 0 ? [text, "", ""] : [text.slice(0, i), text[i], text.slice(i + 1)];
  }

  const cfg = (k: string) => Boolean(store.config[k]);
  const toggle = (k: string) => store.setConfig({ [k]: !store.config[k] });
  const prefs = (page?: string) => store.openPrefs(page);
  const inChat = $derived(isChat(store.active));
  const c = $derived(store.chats[store.active.split("~")[0]]);
  const tg = $derived(store.active.startsWith("tg:"));
  const panel = (p: typeof store.panel) => () => (store.panel = p);
  const openOwn = (what: "log" | "settings" | "settings_dir") => () => api.openOwn(what).catch((e) => store.error(String(e)));

  const menus = $derived<[string, Item[]][]>([
    [label("&MultiZilla"), [
      { text: label("&Accounts…"), key: "Ctrl+Shift+Y", run: () => prefs("accounts") },
      { text: label("A&dd an account…"), run: () => store.openAddAccount() },
      { text: label("&Preferences…"), key: "Ctrl+,", run: () => prefs() },
      { text: label("Appea&rance…"), run: () => prefs("look") },
      { text: label("Settings &wizard…"), run: () => (store.panel = "wizard") },
      "-",
      { text: label("&Quit"), key: "Ctrl+Q", run: () => api.quit() },
    ]],
    [label("Ch&at"), [
      { text: label("&Open chat…"), key: "Ctrl+J", run: () => (store.panel = "open") },
      { text: label("&Join a group or channel…"), run: () => store.openRooms() },
      { text: label("New &group…"), disabled: !store.groupNets().length, run: () => command(store.active, "/newgroup") },
      { text: label("New c&hannel…"), disabled: !store.ready.tg, run: () => command(store.active, "/newchannel") },
      { text: label("Add &contact…"), disabled: !store.ready.tg, run: () => store.info(t("Type /add +32470… First name Last name")) },
      { text: label("S&tories"), disabled: !store.storyNets().length, run: panel("stories") },
      "-",
      { text: label("Send &file…"), disabled: !inChat, run: () => command(store.active, "/file") },
      { text: label("&Emoji, stickers and GIFs…"), key: "Ctrl+E", disabled: !inChat, run: panel("picker") },
      { text: label("&Record voice message"), key: "Ctrl+R", disabled: !inChat, run: () => window.dispatchEvent(new CustomEvent("mz-record")) },
      { text: label("Send &later…"), disabled: !inChat || !tg, run: () => window.dispatchEvent(new CustomEvent("mz-schedule")) },
      { text: label("Scheduled &messages"), disabled: !inChat || !tg, run: panel("scheduled") },
      "-",
      { text: label("Shared &media"), disabled: !inChat, run: panel("shared") },
      { text: label("To&pics"), disabled: !c?.forum, run: panel("topics") },
      { text: label("&Members"), disabled: !inChat || c?.kind === "private", check: store.showMembers, run: () => store.toggleMembers() },
      { text: label("Mana&ge…"), disabled: !inChat || c?.kind === "private", run: () => { store.managing = store.active.split("~")[0]; store.panel = "manage"; } },
      { text: label("&Save conversation…"), key: "Ctrl+S", disabled: !inChat, run: () => saveConversation(store.active) },
      "-",
      { text: c?.archived ? label("Un&archive") : label("&Archive"), disabled: !inChat || !(tg || (c && store.pluginCan(c.net, "archive"))), run: () => store.archive(store.active, !c?.archived) },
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
      { text: label("&Friends map"), key: "Ctrl+Shift+K", disabled: !store.contacts.length, run: () => store.addTab(MAP) },
      { text: label("&Keywords and notify when online…"), run: () => prefs("watch") },
    ]],
    [label("&Tabs"), [
      { text: label("Go &back"), key: "Alt+←", disabled: !store.canGoBack(), run: () => store.goBack() },
      { text: label("Go &forward"), key: "Alt+→", disabled: !store.canGoForward(), run: () => store.goForward() },
      ...store.recentTabs().map((k) => ({ text: t("Recent: {chat}", { chat: store.title(k) }), run: () => store.activate(k) })),
      "-",
      { text: label("&Next tab"), key: "Ctrl+PgDn", run: () => store.step(1) },
      { text: label("&Previous tab"), key: "Ctrl+PgUp", run: () => store.step(-1) },
      { text: label("Next &unread tab"), key: "Ctrl+Shift+U", run: () => store.nextUnread() },
      "-",
      { text: label("Move tab &left"), key: "Ctrl+Shift+PgUp", run: () => store.moveTab(-1) },
      { text: label("Move tab &right"), key: "Ctrl+Shift+PgDn", run: () => store.moveTab(1) },
      "-",
      { text: label("Tabs at the &top"), check: cfg("tabs_top"), run: () => toggle("tabs_top") },
      "-",
      { text: label("&Close tab"), key: "Ctrl+W", run: () => store.closeTab(store.active), disabled: store.active === HOME },
      { text: label("Close a&ll tabs"), key: "Ctrl+Shift+W", run: () => store.closeTabs("all") },
    ]],
    [label("&Help"), [
      { text: label("&Commands and keys"), run: () => { store.activate(HOME); for (const l of HELP) store.info(t(l)); } },
      { text: label("Open &log file"), run: openOwn("log") },
      { text: label("Open se&ttings file"), run: openOwn("settings") },
      { text: label("Open &settings folder"), run: openOwn("settings_dir") },
      "-",
      { text: label("&About {app}", { app: "MultiZilla" }), run: () => (store.panel = "about") },
    ]],
  ]);

  // Android: what you do with the open chat first, without a level in between; and only what is
  // possible now (a long grey list is all scrolling on a phone)
  const here = $derived<Item[]>(!store.mobile || !inChat || (store.narrow && store.listOpen) ? [] : possible([
    { text: label("Shared &media"), run: panel("shared") },
    { text: label("To&pics"), disabled: !c?.forum || store.active.includes("~"), run: panel("topics") },
    { text: label("&Members"), disabled: !c || c.kind === "private" || c.kind === "bot", run: () => (store.panel = "members") },
    { text: label("Mana&ge…"), disabled: !["owner", "admin"].includes(store.facts[c?.key ?? ""]?.role ?? ""), run: () => { store.managing = c!.key; store.panel = "manage"; } },
    { text: c?.muted ? label("&Unmute") : label("M&ute for 8 hours"), run: () => store.setMuted(c!.key, c?.muted ? 0 : 8 * 3600) },
    { text: label("&Close tab"), run: () => store.closeTab(store.active, true) },
    "-",
  ]));
  function possible(items: Item[]): Item[] {
    const left = items.filter((it) => it === "-" || !it.disabled);
    return left.filter((it, i) => it !== "-" || (i > 0 && left[i - 1] !== "-"));
  }

  /** Keeps an open menu on screen: shifted left when it would stick out on the right (Tabs and
   *  Help on a phone), and scrolling when it is taller than the space below the bar. */
  function fit(node: HTMLElement) {
    const place = () => {
      node.style.left = "0px";
      node.style.maxHeight = "";
      const r = node.getBoundingClientRect();
      const over = r.right - (window.innerWidth - 4);
      if (over > 0) node.style.left = `${-Math.min(over, r.left - 4)}px`;
      node.style.maxHeight = `${Math.max(120, window.innerHeight - r.top - 8)}px`;
    };
    place();
    window.addEventListener("resize", place);
    return { destroy: () => window.removeEventListener("resize", place) };
  }

  function choose(item: Item) {
    open = null;
    hi = -1;
    if (item !== "-" && !item.disabled) item.run?.();
  }

  // the keyboard: Alt+letter or F10 opens a menu; arrows, Enter, Esc and the letters inside it
  const usable = (items: Item[]) => items.map((it, i) => (it !== "-" && !it.disabled ? i : -1)).filter((i) => i >= 0);
  function openAt(i: number) {
    const n = menus.length;
    const [name, items] = menus[(i + n) % n];
    open = name;
    hi = usable(items)[0] ?? -1;
  }
  function keydown(e: KeyboardEvent) {
    if (e.key === "Alt") alt = true;
    if (!open) {
      if (e.key === "F10" && !e.shiftKey) { e.preventDefault(); openAt(0); return; }
      if (e.altKey && !e.ctrlKey && e.key.length === 1) {
        const i = menus.findIndex(([name]) => access.get(name) === e.key.toLowerCase());
        if (i >= 0) { e.preventDefault(); openAt(i); }
      }
      return;
    }
    const idx = menus.findIndex(([name]) => name === open);
    const items = menus[idx]?.[1] ?? [];
    const ok = usable(items);
    const at = ok.indexOf(hi);
    const stop = () => { e.preventDefault(); e.stopPropagation(); };
    if (e.key === "ArrowDown") { stop(); hi = ok[(at + 1) % ok.length] ?? -1; }
    else if (e.key === "ArrowUp") { stop(); hi = ok[(at - 1 + ok.length) % ok.length] ?? -1; }
    else if (e.key === "ArrowRight") { stop(); openAt(idx + 1); }
    else if (e.key === "ArrowLeft") { stop(); openAt(idx - 1); }
    else if (e.key === "Enter" || e.key === " ") { stop(); if (hi >= 0) choose(items[hi]); }
    else if (e.key === "Escape" || e.key === "F10") { stop(); open = null; hi = -1; }
    else if (e.key.length === 1 && !e.ctrlKey) {
      const i = items.findIndex((it) => it !== "-" && !it.disabled && access.get(it.text) === e.key.toLowerCase());
      if (i >= 0) { stop(); choose(items[i]); }
    }
  }
</script>

<svelte:window
  onclick={(e) => { if (!e.composedPath().some((n) => n instanceof Element && n.classList.contains("menubar"))) open = null; }}
  onkeydowncapture={keydown}
  onkeyup={(e) => { if (e.key === "Alt") alt = false; }}
  onblur={() => (alt = false)}
/>

{#snippet entries(items: Item[])}
  {#each items as item, i}
    {#if item === "-"}
      <hr />
    {:else}
      <button role="menuitem" disabled={item.disabled} class:hi={hi === i} onclick={() => choose(item)} onmouseenter={() => (hi = i)}>
        <span class="check">{item.check ? "✓" : ""}</span>
        <span class="text">{#each [parts(item.text)] as [a, k, b]}{a}<u>{k}</u>{b}{/each}</span>
        <span class="key">{item.key ?? ""}</span>
      </button>
    {/if}
  {/each}
{/snippet}

{#if !store.mobile}
<div class="menubar" class:alt role="menubar" tabindex="-1">
  {#each menus as [name, items]}
    <div class="menu">
      <button
        class:open={open === name}
        onclick={() => { open = open === name ? null : name; hi = -1; }}
        onmouseenter={() => { if (open) { open = name; hi = -1; } }}
      >{#each [parts(name)] as [a, k, b]}{a}<u>{k}</u>{b}{/each}</button>
      {#if open === name}
        <div class="drop" role="menu" use:fit>
          {@render entries(items)}
        </div>
      {/if}
    </div>
  {/each}
</div>
{:else}
<!-- a phone: one ⋮ button at the end, its menus one level deeper (no room for six in a row) -->
<div class="menubar compact" role="menubar" tabindex="-1">
  <div class="menu">
    <button class="more" class:open={open !== null} title={t("Menu")} aria-label={t("Menu")} onclick={() => { open = open === null ? ALL : null; hi = -1; }}>⋮</button>
    {#if open !== null}
      {@const items = menus.find(([name]) => name === open)?.[1]}
      <div class="drop" role="menu" use:fit>
        {#if items}
          <button class="up" onclick={() => { open = ALL; hi = -1; }}>‹ {open}</button>
          <hr />
          <!-- Copy and Select all: a long press does that here -->
          {@render entries(possible(open === label("&Edit") ? items.slice(3) : items))}
        {:else}
          {@render entries(here)}
          {#each menus as [name] (name)}
            <button role="menuitem" onclick={() => { open = name; hi = -1; }}><span class="check"></span><span class="text">{name}</span><span class="key sub">›</span></button>
          {/each}
        {/if}
      </div>
    {/if}
  </div>
</div>
{/if}

<style>
  .menubar { display: flex; flex-wrap: wrap; background: var(--panel); border-bottom: 1px solid var(--sep); padding: 0 2px; }
  .menu { position: relative; }
  .menu > button { border: 0; background: none; padding: 4px 9px; border-radius: 0; }
  .menu > button.open, .menu > button:hover { background: var(--select); }
  .drop {
    position: absolute; top: 100%; left: 0; z-index: 50; min-width: min(320px, calc(100vw - 8px)); padding: 3px 0;
    background: var(--list-bg); border: 1px solid var(--sep); box-shadow: 0 4px 14px rgba(0, 0, 0, 0.18);
    max-width: calc(100vw - 8px); overflow-y: auto; overscroll-behavior: contain;
  }
  /* a touch screen has no keyboard shortcuts to show: room for the text instead */
  @media (pointer: coarse) {
    .key { display: none; }
    .key.sub { display: inline; padding-left: 18px; }
  }
  .compact { flex-wrap: nowrap; align-items: center; }
  .compact .menu > button.more { font-size: 1.35em; line-height: 1; min-width: 48px; min-height: 48px; padding: 0; border-radius: 24px; }
  .drop button.up { display: block; font-weight: 600; }
  .drop button {
    display: grid; grid-template-columns: 18px 1fr auto; width: 100%; text-align: left;
    border: 0; border-radius: 0; background: none; padding: 4px 12px 4px 6px; gap: 4px;
  }
  .drop button:hover:not(:disabled), .drop button.hi { background: var(--select); }
  u { text-decoration: none; }
  .alt u, .drop u { text-decoration: underline; }
  .key { color: var(--list-off); padding-left: 18px; }
  .check { text-align: center; }
  hr { border: 0; border-top: 1px solid var(--sep); margin: 3px 0; }
  /* fingers, not a mouse pointer: rows a finger can hit (after the rules above, to win) */
  @media (pointer: coarse) {
    .drop button { padding: 12px 14px 12px 6px; min-height: 46px; align-items: center; }
    /* no keyboard: no access keys to underline */
    .drop u { text-decoration: none; }
  }
</style>
