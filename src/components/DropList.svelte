<script lang="ts" module>
  export type DropItem = { value: string; text: string };
  export type DropGroup = { label: string; items: DropItem[] };
</script>

<script lang="ts">
  import { ctx } from "../lib/contextmenu.svelte";

  // A drop-down list of our own: the webview's <select> pop-up does not scroll, and real
  // lists (chat folders, IRC networks) are long. Esc or a click beside it closes it.
  let { groups, text, value = "", title = "", onpick }: {
    groups: DropGroup[];
    /** what the closed list shows */
    text: string;
    /** the chosen item (marked in the open list) */
    value?: string;
    title?: string;
    onpick: (value: string) => void;
  } = $props();

  let open = $state(false);
  // Android's back button closes the open list
  $effect(() => {
    if (!open) return;
    const close = () => (open = false);
    ctx.drop = close;
    return () => { if (ctx.drop === close) ctx.drop = null; };
  });
  function pick(v: string) {
    open = false;
    onpick(v);
  }
  function keys(e: KeyboardEvent) {
    if (e.key === "Escape" && open) { e.preventDefault(); e.stopPropagation(); open = false; }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="drop" onkeydown={keys}>
  <button class="btn" {title} aria-haspopup="listbox" aria-expanded={open} onclick={() => (open = !open)}>
    <span class="text">{text}</span><span class="caret">▾</span>
  </button>
  {#if open}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div class="shade" onclick={() => (open = false)}></div>
    <div class="list" role="listbox">
      {#each groups as g}
        {#if g.label}<div class="group">{g.label}</div>{/if}
        {#each g.items as c (c.value)}
          <button role="option" aria-selected={value === c.value} class:chosen={value === c.value} onclick={() => pick(c.value)}>{c.text}</button>
        {/each}
      {/each}
    </div>
  {/if}
</div>

<style>
  .drop { position: relative; min-width: 0; }
  .btn { display: flex; width: 100%; height: 100%; align-items: center; gap: 4px; padding: 2px 6px; text-align: left; background: var(--input-bg); color: var(--input-fg); }
  .text { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .caret { color: var(--list-off); }
  .shade { position: fixed; inset: 0; z-index: 49; }
  .list {
    position: absolute; z-index: 50; left: 0; min-width: 100%; top: 100%; margin-top: 2px; max-height: 60vh; overflow-y: auto;
    padding: 3px 0; background: var(--list-bg); border: 1px solid var(--sep); box-shadow: 0 4px 14px rgba(0, 0, 0, 0.2);
  }
  .group { padding: 5px 8px 2px; font-weight: 600; color: var(--info); }
  .list button { display: block; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 3px 14px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .list button:hover, .list button.chosen { background: var(--select); }
  /* Android: from the bottom of the screen, as the other menus there */
  :global(.mobile) .btn { padding: 2px 12px; }
  :global(.mobile) .shade { background: rgba(0, 0, 0, 0.4); }
  :global(.mobile) .list { position: fixed; left: 0; right: 0; top: auto; bottom: 0; max-width: 560px; max-height: 75%; margin: 0 auto; padding: 8px 0; border-width: 1px 0 0; border-radius: 14px 14px 0 0; overscroll-behavior: contain; }
  :global(.mobile) .list button { min-height: 46px; padding: 6px 20px; }
  :global(.mobile) .group { padding: 10px 20px 2px; }
</style>
