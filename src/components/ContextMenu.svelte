<script lang="ts">
  import { ctx } from "../lib/contextmenu.svelte";
  let el: HTMLDivElement | undefined = $state();

  // keep it inside the window
  const pos = $derived.by(() => {
    const w = el?.offsetWidth ?? 220, h = el?.offsetHeight ?? 200;
    return { x: Math.min(ctx.x, window.innerWidth - w - 4), y: Math.min(ctx.y, window.innerHeight - h - 4) };
  });
</script>

<svelte:window onclick={() => (ctx.open = false)} onkeydown={(e) => { if (e.key === "Escape") ctx.open = false; }} onblur={() => (ctx.open = false)} />

{#if ctx.open}
  <div class="ctx" bind:this={el} style:left="{pos.x}px" style:top="{pos.y}px" role="menu">
    {#each ctx.items as item}
      {#if item === "-"}<hr />{:else}
        <button role="menuitem" disabled={item.disabled} onclick={() => { ctx.open = false; item.run(); }}>{item.text}</button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .ctx { position: fixed; z-index: 100; min-width: 200px; padding: 3px 0; background: var(--list-bg); border: 1px solid var(--sep); box-shadow: 0 4px 14px rgba(0, 0, 0, 0.2); }
  button { display: block; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 4px 14px; }
  button:hover:not(:disabled) { background: var(--select); }
  hr { border: 0; border-top: 1px solid var(--sep); margin: 3px 0; }
</style>
