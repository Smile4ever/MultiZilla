<script lang="ts">
  // A question as a small popup in the middle of the conversation, which dims behind it:
  // inside the window, never a window of its own. Enter = yes, Esc or a click beside it = no.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  /** fixed: over the whole window (a phone showing the chat list, no conversation) */
  let { fixed = false }: { fixed?: boolean } = $props();

  const a = $derived(store.ask!);
  let yes: HTMLButtonElement;
  $effect(() => { void a; queueMicrotask(() => yes?.focus()); });

  function answer(run?: () => void) {
    store.ask = null;
    run?.();
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && store.ask) { e.stopPropagation(); answer(); } }} />

<div class="dim" class:fixed role="presentation" onclick={(e) => { if (e.target === e.currentTarget) answer(); }}>
  <div class="ask" class:danger={a.danger} role="alertdialog" aria-modal="true" aria-label={a.text}>
    <p class="text selectable">{a.text}</p>
    <div class="buttons">
      <button bind:this={yes} class="primary" class:red={a.danger} onclick={() => answer(a.run)}>{a.ok}</button>
      {#if a.alt}<button onclick={() => answer(a.alt?.run)}>{a.alt.text}</button>{/if}
      <button onclick={() => answer()}>{t("Cancel")}</button>
    </div>
  </div>
</div>

<style>
  .dim { position: absolute; inset: 0; z-index: 30; display: flex; align-items: center; justify-content: center; background: rgba(0, 0, 0, 0.25); }
  .dim.fixed { position: fixed; z-index: 45; }
  .ask { max-width: min(440px, 90%); padding: 14px 16px 12px; background: var(--panel); color: var(--fg); border: 1px solid var(--sep); border-top: 4px solid var(--accent); border-radius: 6px; box-shadow: 0 8px 30px rgba(0, 0, 0, 0.3); }
  .ask.danger { border-top-color: #c0392b; }
  .text { margin: 0 0 12px; white-space: pre-line; overflow-wrap: anywhere; }
  .buttons { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
  :global(.mobile) .buttons button { min-width: 84px; }
  .red { background: #c0392b !important; border-color: #c0392b; }
</style>
