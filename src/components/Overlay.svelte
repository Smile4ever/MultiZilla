<script lang="ts">
  // A panel in the middle of the window (preferences, wizard, …): one at a time, never
  // a window on top of another. Esc or the ✕ closes it (except the first-start wizard).
  import type { Snippet } from "svelte";

  let { title, onclose, children }: { title: string; onclose?: () => void; children: Snippet } = $props();
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && onclose) onclose(); }} />

<div class="backdrop" role="presentation" onclick={(e) => { if (e.target === e.currentTarget && onclose) onclose(); }}>
  <div class="panel" role="dialog" aria-label={title}>
    <div class="bar">
      <span>{title}</span>
      {#if onclose}<button onclick={onclose} aria-label="close">✕</button>{/if}
    </div>
    {@render children()}
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.3); display: flex; align-items: center; justify-content: center; z-index: 40; }
  .panel { background: var(--panel); color: var(--fg); border: 1px solid var(--sep); border-radius: 6px; box-shadow: 0 10px 40px rgba(0, 0, 0, 0.3); max-width: 92vw; max-height: 90vh; overflow: hidden; display: flex; flex-direction: column; }
  .bar { display: flex; justify-content: space-between; align-items: center; padding: 6px 10px; border-bottom: 1px solid var(--sep); font-weight: 600; }
  .bar button { border: 0; background: none; padding: 0 6px; }
  /* a phone: the panel fills the screen */
  @media (max-width: 700px) {
    .panel { width: 100vw; height: 100%; max-width: 100vw; max-height: 100%; border: 0; border-radius: 0; }
    .panel > :global(:last-child) { flex: 1; min-height: 0; overflow: auto; }
    /* the panels' own widths (the wizard's 560 pixels, …) give way to the screen's */
    .panel > :global(:not(.bar)) { width: auto !important; max-width: 100% !important; box-sizing: border-box; }
    .bar button { padding: 4px 12px; font-size: 1.2em; }
  }
</style>
