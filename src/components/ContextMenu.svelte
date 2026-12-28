<script lang="ts">
  // The right-click menu. Keyboard: ↑/↓ choose, Enter runs, Esc closes. On Android (a long
  // press) it comes up from the bottom, over the whole width, with a message's quick reactions
  // on top; a tap beside it or Back closes it.
  import { ctx } from "../lib/contextmenu.svelte";
  import { store } from "../lib/store.svelte";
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
  {#if store.mobile}<div class="shade"></div>{/if}
  <div class="ctx" class:sheet={store.mobile} bind:this={el} style:left={store.mobile ? undefined : `${pos.x}px`} style:top={store.mobile ? undefined : `${pos.y}px`} role="menu">
    {#if store.mobile && ctx.quick.length}
      <div class="quick">
        {#each ctx.quick as q}<button role="menuitem" onclick={() => { ctx.open = false; q.run(); }}>{q.text}</button>{/each}
      </div>
    {/if}
    {#each ctx.items as item, i}
      {#if item === "-"}<hr />{:else}
        <button role="menuitem" disabled={item.disabled} class:bold={item.bold} class:hi={hi === i} onmouseenter={() => { if (!store.mobile) hi = i; }} onclick={() => { ctx.open = false; item.run(); }}>{item.text}</button>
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
  .shade { position: fixed; inset: 0; z-index: 99; background: rgba(0, 0, 0, 0.4); }
  .sheet {
    left: 0; right: 0; bottom: 0; max-width: 560px; max-height: 80%; margin: 0 auto; overflow-y: auto; overscroll-behavior: contain;
    padding: 8px 0; border-width: 1px 0 0; border-radius: 14px 14px 0 0; animation: up 0.16s ease-out;
  }
  .sheet > button { min-height: 48px; padding: 8px 20px; }
  /* the menu comes up under the finger that is still down: that is no choice yet */
  .sheet button:hover:not(:disabled) { background: none; }
  .sheet button:active:not(:disabled) { background: var(--select); }
  .quick { display: flex; justify-content: space-around; padding: 0 8px 6px; margin-bottom: 4px; border-bottom: 1px solid var(--sep); }
  .quick button { width: auto; min-width: 48px; min-height: 48px; padding: 0; text-align: center; font-size: 1.7em; line-height: 1; }
  @keyframes up { from { transform: translateY(24px); opacity: 0.4; } }
  @media (prefers-reduced-motion: reduce) { .sheet { animation: none; } }
</style>
