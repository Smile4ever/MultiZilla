<script lang="ts">
  // Scheduled messages of this chat (/scheduled): send now or delete.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { stamp } from "../lib/time";
  import type { Message } from "../lib/api";

  const chat = store.active;
  let list = $state<Message[] | null>(null);
  const load = async () => (list = (await store.run<Message[]>("scheduled", chat)) ?? []);
  load();

  async function now(m: Message) {
    if (await store.done("send_now", chat, { id: m.id })) load();
  }
  async function remove(m: Message) {
    await store.remove(m, true);
    load();
  }
</script>

<div class="sched">
  {#if list === null}<p class="muted">{t("Loading…")}</p>{/if}
  {#each list ?? [] as m (m.id)}
    <div class="row">
      <span class="when">⏰ {m.scheduled ? stamp(m.scheduled, "datum") : ""}</span>
      <span class="text">{m.text || m.media[0]?.kind}</span>
      <button onclick={() => now(m)}>{t("Send now")}</button>
      <button onclick={() => remove(m)}>{t("Delete")}</button>
    </div>
  {/each}
  {#if list && !list.length}<p class="muted">{t("No scheduled messages. Plan one with ⏰ next to the input line, or /schedule 18:30 text.")}</p>{/if}
</div>

<style>
  .sched { width: 560px; max-width: 90vw; max-height: 60vh; overflow-y: auto; padding: 8px; }
  .row { display: flex; gap: 8px; align-items: center; padding: 4px 0; border-bottom: 1px solid var(--sep); }
  .when { white-space: nowrap; color: var(--info); }
  .text { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
