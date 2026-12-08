<script lang="ts">
  // "Remove the Telegram account @geoffrey?": the same question wherever an account is
  // removed, right below what you clicked. It says what goes and what stays, and stays
  // until you answer (no button that changes its text and times out).
  import { removeAccount, removeQuestion, type AccountRow } from "../lib/accounts";
  import { t } from "../lib/i18n.svelte";

  let { row, onclose, ondone }: { row: AccountRow; onclose: () => void; ondone?: () => void | Promise<void> } = $props();
  const q = $derived(removeQuestion(row));
  let busy = $state(false);
  let box: HTMLDivElement | undefined = $state();
  // the safe answer has the focus: Enter by accident removes nothing
  $effect(() => { box?.querySelector<HTMLButtonElement>("button.cancel")?.focus(); });

  async function remove() {
    busy = true;
    const gone = await removeAccount(row);
    busy = false;
    if (gone) await ondone?.();
    onclose();
  }
</script>

<div class="remove" role="alertdialog" tabindex="-1" aria-label={q.title} bind:this={box} onkeydown={(e) => { if (e.key === "Escape" && !busy) { e.stopPropagation(); onclose(); } }}>
  <b>{q.title}</b>
  <p>{q.text}</p>
  <div class="buttons">
    <button class="danger" onclick={remove} disabled={busy}>{busy ? t("Removing…") : t("Remove")}</button>
    <button class="cancel" onclick={onclose} disabled={busy}>{t("Cancel")}</button>
  </div>
</div>

<style>
  .remove { border: 1px solid var(--error); border-radius: 4px; padding: 8px 10px; margin: 4px 0 8px; background: var(--strip); }
  .remove p { margin: 4px 0 8px; }
  .buttons { display: flex; gap: 6px; }
  .danger { border-color: var(--error); color: var(--error); font-weight: 600; }
</style>
