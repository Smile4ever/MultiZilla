<script lang="ts">
  // Tabs at the bottom, as in ChatZilla (or at the top: View menu). They change colour on
  // activity and mentions; middle-click closes; the mouse wheel steps through them; drag
  // one to move it; Ctrl+click selects several (close or pin them together); right-click:
  // close (a pinned one too) / all / others / to the right, pin.
  import { store, HOME, MAP, PREFS } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import { menu, type MenuItem } from "../lib/contextmenu.svelte";
  import Avatar from "./Avatar.svelte";

  let { top = false }: { top?: boolean } = $props();

  // a topic or thread tab ("tg:123~f5") shows the photo of its group
  const chatOf = (key: string) => store.chats[key] ?? store.chats[key.split("~")[0]];

  const pinned = $derived(store.pinnedTabs());
  // MultiZilla's own tab can be hidden (View menu); it still shows while it is the open one
  const shown = $derived(store.tabs.filter((k) => k !== HOME || !store.config.hide_home_tab || store.active === HOME));

  // Ctrl+click: several tabs selected (the open one counts too)
  let selected = $state<string[]>([]);
  $effect(() => {
    // tabs that closed drop out of the selection
    const open = store.tabs;
    if (selected.some((k) => !open.includes(k))) selected = selected.filter((k) => open.includes(k));
  });

  function look(key: string): string {
    const c = store.chats[key];
    if (!c || key === store.active) return "";
    if (c.mentions > 0) return "attention";
    return c.unread > 0 && !c.muted ? "activity" : "";
  }

  function click(e: MouseEvent, key: string) {
    if (moved) return; // the end of a drag, not a click
    if (e.ctrlKey || e.metaKey) {
      if (key === HOME) return;
      const now = selected.length ? selected : store.active !== HOME ? [store.active] : [];
      selected = now.includes(key) ? now.filter((k) => k !== key) : [...now, key];
      return;
    }
    selected = [];
    // a phone: the tab you tap shows its conversation, also the one that is already active
    const list = store.narrow && store.listOpen;
    store.listOpen = false;
    if (key === store.active && (list || store.mobile)) return;
    // a click on the tab you are in: back to the one before. With a double-click action set,
    // wait a moment first: the second click of a double-click is not "back"
    if (key === store.active) {
      if (e.detail > 1) return;
      const dbl = store.config.tab_dblclick && store.config.tab_dblclick !== "none";
      if (!dbl) return store.goBack();
      clearTimeout(backTimer);
      backTimer = setTimeout(() => store.goBack(), 300);
      return;
    }
    store.activate(key);
  }
  let backTimer: ReturnType<typeof setTimeout> | undefined;

  // right-click on Back or Forward: the steps it goes through, as in a browser
  function steps(e: MouseEvent, forward: boolean) {
    const items: MenuItem[] = store.historySteps(forward).map(({ key, index }) => ({
      text: store.title(key),
      run: () => store.goToStep(forward, index),
    }));
    if (items.length) menu(e, items);
    else e.preventDefault();
  }

  function dblclick(key: string) {
    clearTimeout(backTimer);
    const what = store.config.tab_dblclick;
    if (what === "close") store.closeTab(key);
    else if (what === "read") store.markRead(key);
  }

  function context(e: MouseEvent, key: string) {
    if (selected.length > 1 && selected.includes(key)) {
      const many = [...selected];
      const allPinned = many.every((k) => pinned.includes(k));
      menu(e, [
        { text: t("Close {n} tabs", { n: many.length }), run: () => { for (const k of many) store.closeTab(k, true); selected = []; } },
        { text: allPinned ? t("Unpin {n} tabs", { n: many.length }) : t("Pin {n} tabs", { n: many.length }), run: () => {
          for (const k of many) if (pinned.includes(k) === allPinned) store.togglePinTab(k);
          selected = [];
        } },
        { text: t("Mark {n} tabs as read", { n: many.length }), run: () => { for (const k of many) store.markRead(k); } },
        "-",
        { text: t("Clear the selection"), run: () => (selected = []) },
      ]);
      return;
    }
    const own: MenuItem[] = key === HOME
      ? [{ text: t("Hide this tab"), run: () => { store.setConfig({ hide_home_tab: true }); if (store.active === HOME && store.tabs.length > 1) store.step(1); } }, "-"]
      : [{ text: pinned.includes(key) ? t("Unpin tab") : t("Pin tab"), run: () => store.togglePinTab(key) }, "-"];
    menu(e, [
      ...own,
      { text: label("&Close tab"), run: () => store.closeTab(key, true), disabled: key === HOME },
      { text: t("Close the other tabs"), run: () => store.closeTabs("others", key) },
      { text: t("Close the tabs to the right"), run: () => store.closeTabs("right", key) },
      { text: label("Close a&ll tabs"), run: () => store.closeTabs("all") },
      "-",
      { text: store.config.tabs_top ? t("Tabs at the bottom") : t("Tabs at the top"), run: () => store.setConfig({ tabs_top: !store.config.tabs_top }) },
    ]);
  }

  // the mouse wheel over the tabs steps to the next or previous one
  let wheelAt = 0;
  function wheel(e: WheelEvent) {
    const d = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
    if (!d) return;
    e.preventDefault();
    const now = Date.now();
    if (now - wheelAt < 120) return; // one step per notch, also on touchpads
    wheelAt = now;
    store.step(d > 0 ? 1 : -1);
  }

  // the open tab stays in view
  let bar = $state<HTMLDivElement>();
  $effect(() => {
    const key = store.active;
    bar?.querySelector(`[data-key="${CSS.escape(key)}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });

  // dragging a tab: pointer events (the window's own file drop takes HTML drag and drop)
  let dragging = $state<string | null>(null);
  let over = $state<{ key: string; after: boolean } | null>(null);
  let moved = false;
  function down(e: PointerEvent, key: string) {
    if (e.button === 1) {
      e.preventDefault();
      store.closeTab(key);
      return;
    }
    // a finger scrolls the tabs (moving one is in the Tabs menu)
    if (e.button !== 0 || key === HOME || e.pointerType === "touch") return;
    const x0 = e.clientX, y0 = e.clientY;
    moved = false;
    const move = (m: PointerEvent) => {
      if (!moved && Math.hypot(m.clientX - x0, m.clientY - y0) < 6) return;
      moved = true;
      dragging = key;
      const el = document.elementFromPoint(m.clientX, m.clientY)?.closest<HTMLElement>("[data-key]");
      const target = el?.dataset.key;
      if (!el || !target || target === key || target === HOME) { over = null; return; }
      const r = el.getBoundingClientRect();
      over = { key: target, after: m.clientX > r.left + r.width / 2 };
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      if (moved && over) store.moveTabTo(key, over.key, over.after);
      dragging = null;
      over = null;
      // the click that follows the drag is not a click
      setTimeout(() => (moved = false), 0);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
</script>

<div class="tabbar" class:top>
<!-- Back and Forward, as in a browser (also Alt+← / Alt+→ and the mouse's side buttons); right-click: the list of steps -->
<div class="nav">
  <button class="go" disabled={!store.canGoBack()} onclick={() => store.goBack()} oncontextmenu={(e) => steps(e, false)} title={`${label("Go &back")} (Alt+←)`} aria-label={label("Go &back")}>←</button>
  <button class="go" disabled={!store.canGoForward()} onclick={() => store.goForward()} oncontextmenu={(e) => steps(e, true)} title={`${label("Go &forward")} (Alt+→)`} aria-label={label("Go &forward")}>→</button>
</div>
<div class="tabs" class:top role="tablist" bind:this={bar} onwheel={wheel}>
  {#each shown as key (key)}
    <button
      role="tab"
      data-key={key}
      aria-selected={store.active === key}
      class="tab {look(key)}"
      class:active={store.active === key}
      class:pinned={pinned.includes(key)}
      class:selected={selected.includes(key)}
      class:dragging={dragging === key}
      class:before={over?.key === key && !over.after}
      class:after={over?.key === key && over.after}
      onclick={(e) => click(e, key)}
      onpointerdown={(e) => down(e, key)}
      ondblclick={() => dblclick(key)}
      oncontextmenu={(e) => context(e, key)}
      title={store.typing[key] ? `${store.title(key)}: ${t("{name} is typing…", { name: store.typing[key].name })}` : store.title(key)}
    >
      {#if key === HOME}◆{:else if key === MAP}🗺{:else if key === PREFS}⚙{:else}<Avatar name={store.title(key)} photo={chatOf(key)?.photo ?? null} size={18} />{/if}
      <span class="name">{store.title(key)}</span>
      <!-- someone is typing in this conversation -->
      {#if store.typing[key]}<span class="typing" aria-hidden="true"><i></i><i></i><i></i></span>{/if}
    </button>
  {/each}
</div>
</div>

<style>
  /* the buttons stay put while the tabs scroll */
  .tabbar { display: flex; background: var(--tabbar); border-top: 1px solid var(--sep); min-width: 0; }
  .tabbar.top { border-top: 0; border-bottom: 1px solid var(--sep); align-items: flex-end; }
  .nav { display: flex; gap: 1px; padding: 2px 2px 0 4px; flex: none; align-items: flex-start; }
  .top .nav { align-items: flex-end; padding: 2px 2px 2px 4px; }
  /* Android: as tall as a finger, and sliding them scrolls */
  :global(.mobile) .tabbar { background: var(--panel); }
  :global(.mobile) .tabs { scrollbar-width: none; }
  :global(.mobile) .tab { min-height: 42px; padding: 4px 12px; flex: none; max-width: 13em; touch-action: pan-x; }
  /* a phone has its own back button: the tabs get the room */
  @media (max-width: 700px) {
    .nav { display: none; }
  }
  .go {
    border: 1px solid var(--sep); border-radius: 4px; background: var(--tab); color: var(--tab-fg);
    padding: 1px 7px; line-height: 1.3; font-size: 1.05em;
  }
  .go:hover:not(:disabled) { background: var(--tab-sel); }
  .go:disabled { opacity: 0.4; }
  .tabs { display: flex; gap: 2px; padding: 2px 4px 0; overflow-x: auto; flex: 1; min-width: 0; }
  .tabs.top { padding: 2px 4px 0; align-items: flex-end; }
  .tab {
    border: 1px solid var(--sep); border-top: 0; border-radius: 0 0 4px 4px; background: var(--tab); color: var(--tab-fg);
    padding: 3px 10px; max-width: 17em; display: flex; gap: 5px; align-items: center; white-space: nowrap; touch-action: none;
  }
  .top .tab { border-top: 1px solid var(--sep); border-bottom: 0; border-radius: 4px 4px 0 0; }
  /* the current tab is underlined; the thicker border eats padding so its height stays put */
  .tab.active { background: var(--tab-sel); font-weight: 600; border-bottom: 2px solid var(--accent); padding-bottom: 2px; }
  .top .tab.active { padding-bottom: 1px; }
  .tab.activity { color: var(--activity); }
  .tab.attention { background: var(--attention); }
  /* pinned: a bar on the left */
  .tab.pinned { border-left: 3px solid var(--accent); padding-left: 8px; }
  .tab.selected { outline: 2px solid var(--accent); outline-offset: -2px; background: var(--select); }
  .tab.dragging { opacity: 0.5; }
  .tab.before { box-shadow: inset 3px 0 0 var(--accent); }
  .tab.after { box-shadow: inset -3px 0 0 var(--accent); }
  .name { overflow: hidden; text-overflow: ellipsis; }
  /* three dots that bob one after the other while someone types */
  .typing { display: inline-flex; gap: 2px; align-items: center; flex: none; }
  .typing i { width: 4px; height: 4px; border-radius: 50%; background: currentColor; opacity: 0.4; animation: bob 1.2s infinite ease-in-out; }
  .typing i:nth-child(2) { animation-delay: 0.2s; }
  .typing i:nth-child(3) { animation-delay: 0.4s; }
  @keyframes bob {
    0%, 60%, 100% { opacity: 0.4; transform: translateY(0); }
    30% { opacity: 1; transform: translateY(-2px); }
  }
  @media (prefers-reduced-motion: reduce) {
    .typing i { animation: none; opacity: 0.8; }
  }
</style>
