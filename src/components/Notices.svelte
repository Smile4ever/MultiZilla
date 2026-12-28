<script lang="ts">
  // Messages for you above the input line, where you look: an error (red, stays until ✕)
  // or something done (goes by itself). MultiZilla's tab keeps the errors as well.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
</script>

<div class="notices" role="status" aria-live="polite">
  {#each store.notices as n (n.id)}
    <div class="notice" class:error={n.kind === "error"} role={n.kind === "error" ? "alert" : undefined}>
      <span class="text selectable">{n.kind === "error" ? "⚠ " : ""}{n.text}</span>
      <button class="x" onclick={() => store.dismiss(n.id)} title={t("Close")} aria-label={t("Close")}>✕</button>
    </div>
  {/each}
</div>

<style>
  .notice { display: flex; gap: 8px; align-items: center; padding: 6px 10px; background: var(--hilite); border-top: 1px solid var(--sep); }
  .notice.error { border-left: 4px solid var(--error); }
  .notice.error .text { color: var(--error); font-weight: 600; }
  .text { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  :global(.mobile) .x { min-width: 44px; }
  .x { border: 0; background: none; padding: 0 6px; }
</style>
