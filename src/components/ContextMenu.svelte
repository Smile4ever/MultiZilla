<script lang="ts">
  // The right-click menu. Keyboard: ↑/↓ choose, Enter runs, Esc closes.
  import { ctx } from "../lib/contextmenu.svelte";
  let el: HTMLDivElement | undefined = $state();
  let hi = $state(-1);

  // keep it inside the window
  const pos = $derived.by(() => {
    const w = el?.offsetWidth ?? 220, h = el?.offsetHeight ?? 200;
    return { x: Math.min(ctx.x, window.innerWidth - w - 4), y: Math.min(ctx.y, window.innerHeight - h - 4) };
  });
  $effect(() => {
    void ctx.items;
    if (ctx.open) hi = -1;
  });

  function key(e: KeyboardEvent) {
    if (!ctx.open) return;
    const ok = ctx.items.map((it, i) => (it !== "-" && !it.disabled ? i : -1)).filter((i) => i >= 0);
    const at = ok.indexOf(hi);
    const stop = () => { e.preventDefault(); e.stopPropagation(); };
    if (e.key === "Escape") { stop(); ctx.open = false; }
    else if (e.key === "ArrowDown") { stop(); hi = ok[(at + 1) % ok.length] ?? -1; }
    else if (e.key === "ArrowUp") { stop(); hi = ok[(at - 1 + ok.length) % ok.length] ?? -1; }
    else if (e.key === "Enter" && hi >= 0) {
      stop();
      const it = ctx.items[hi];
      ctx.open = false;
      if (it !== "-") it.run();
    }
  }
</script>

<svelte:window onclick={() => (ctx.open = false)} onkeydowncapture={key} onblur={() => (ctx.open = false)} />

{#if ctx.open}
  <div class="ctx" bind:this={el} style:left="{pos.x}px" style:top="{pos.y}px" role="menu">
    {#each ctx.items as item, i}
      {#if item === "-"}<hr />{:else}
        <button role="menuitem" disabled={item.disabled} class:bold={item.bold} class:hi={hi === i} onmouseenter={() => (hi = i)} onclick={() => { ctx.open = false; item.run(); }}>{item.text}</button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .ctx { position: fixed; z-index: 100; min-width: 200px; padding: 3px 0; background: var(--list-bg); border: 1px solid var(--sep); box-shadow: 0 4px 14px rgba(0, 0, 0, 0.2); }
  button { display: block; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 4px 14px; }
  button:hover:not(:disabled), button.hi { background: var(--select); }
  .bold { font-weight: 600; }
  hr { border: 0; border-top: 1px solid var(--sep); margin: 3px 0; }
</style>
