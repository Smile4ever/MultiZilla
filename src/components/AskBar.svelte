<script lang="ts">
  // A question in the window itself, above the input line — never a window on top of
  // the window. Enter = yes, Esc = no.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  const a = $derived(store.ask!);
  let yes: HTMLButtonElement;
  $effect(() => { void a; queueMicrotask(() => yes?.focus()); });

  function answer(run?: () => void) {
    store.ask = null;
    run?.();
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && store.ask) { e.stopPropagation(); answer(); } }} />

<div class="ask" class:danger={a.danger} role="alertdialog" aria-label={a.text}>
  <span class="text">{a.text}</span>
  <button bind:this={yes} class="primary" class:red={a.danger} onclick={() => answer(a.run)}>{a.ok}</button>
  {#if a.alt}<button onclick={() => answer(a.alt?.run)}>{a.alt.text}</button>{/if}
  <button onclick={() => answer()}>{t("Cancel")}</button>
</div>

<style>
  .ask { display: flex; gap: 8px; align-items: center; padding: 6px 10px; background: var(--hilite); border-top: 1px solid var(--sep); }
  .text { flex: 1; }
  .red { background: #c0392b !important; border-color: #c0392b; }
</style>
