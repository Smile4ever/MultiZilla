<script lang="ts">
  // Tabs at the bottom, as in ChatZilla. They change colour on activity and mentions;
  // middle-click closes; right-click: close all / others / to the right, pin.
  import { store, HOME } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import { menu } from "../lib/contextmenu.svelte";

  const pinned = $derived(store.pinnedTabs());

  function state(key: string): string {
    const c = store.chats[key];
    if (!c || key === store.active) return "";
    if (c.mentions > 0) return "attention";
    return c.unread > 0 && !c.muted ? "activity" : "";
  }

  function mouse(e: MouseEvent, key: string) {
    if (e.button === 1) {
      e.preventDefault();
      store.closeTab(key);
    }
  }

  function dblclick(key: string) {
    const what = store.config.tab_dblclick;
    if (what === "close") store.closeTab(key);
    else if (what === "read") store.markRead(key);
  }

  function context(e: MouseEvent, key: string) {
    menu(e, [
      ...(key === HOME ? [] : [{ text: pinned.includes(key) ? t("Unpin tab") : t("Pin tab"), run: () => store.togglePinTab(key) }, "-" as const]),
      { text: label("&Close tab"), run: () => store.closeTab(key), disabled: key === HOME || pinned.includes(key) },
      { text: t("Close the other tabs"), run: () => store.closeTabs("others", key) },
      { text: t("Close the tabs to the right"), run: () => store.closeTabs("right", key) },
      { text: label("Close a&ll tabs"), run: () => store.closeTabs("all") },
    ]);
  }
</script>

<div class="tabs" role="tablist">
  {#each store.tabs as key (key)}
    <button
      role="tab"
      aria-selected={store.active === key}
      class="tab {state(key)}"
      class:active={store.active === key}
      class:pinned={pinned.includes(key)}
      onclick={() => store.activate(key)}
      onmousedown={(e) => mouse(e, key)}
      ondblclick={() => dblclick(key)}
      oncontextmenu={(e) => context(e, key)}
      title={store.title(key)}
    >
      {key === HOME ? "◆" : store.chats[key]?.net === "dc" ? "◉" : "●"}
      {#if !pinned.includes(key)}<span class="name">{store.title(key)}</span>{/if}
    </button>
  {/each}
</div>

<style>
  .tabs { display: flex; gap: 2px; padding: 2px 4px 0; background: var(--tabbar); overflow-x: auto; border-top: 1px solid var(--sep); }
  .tab {
    border: 1px solid var(--sep); border-top: 0; border-radius: 0 0 4px 4px; background: var(--tab); color: var(--tab-fg);
    padding: 3px 10px; max-width: 220px; display: flex; gap: 5px; align-items: center; white-space: nowrap;
  }
  .tab.active { background: var(--tab-sel); font-weight: 600; }
  .tab.activity { color: var(--activity); }
  .tab.attention { background: var(--attention); }
  .tab.pinned { border-bottom: 2px solid var(--accent); padding: 3px 7px; }
  .name { overflow: hidden; text-overflow: ellipsis; }
</style>
