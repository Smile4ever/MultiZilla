<script lang="ts">
  // Forwarding a message: choose one or more chats of the same network. To the other
  // network the text goes as a copy.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { api, netName } from "../lib/api";

  let q = $state("");
  let picked = $state<string[]>([]);
  const msgs = store.forwarding;
  const from = msgs[0]?.chat ?? "";
  const list = $derived(store.sortedChats().filter((c) => c.can_send && !c.archived && (!q || c.title.toLowerCase().includes(q.toLowerCase()))).slice(0, 200));

  async function go() {
    const done: string[] = [];
    for (const to of picked) {
      try {
        if (to.slice(0, 2) === from.slice(0, 2)) await api.act("forward", from, { to: to.slice(3), ids: msgs.map((m) => m.id) });
        else for (const m of msgs) await api.sendText(to, `↪ ${m.sender}: ${m.text}`, null);
        done.push(to);
      } catch (e) {
        store.error(String(e));
      }
    }
    store.panel = null;
    // to one chat: show it, with the forwarded message in it; to several, stay here
    if (picked.length === 1 && done.length === 1) await store.addTab(done[0]);
    else if (done.length) store.flash(t("Forwarded to {n} chat(s).", { n: done.length }));
  }
</script>

<div class="fwd">
  <input placeholder={t("Find a friend or group")} bind:value={q} />
  <div class="list">
    {#each list as c (c.key)}
      <label class="row"><input type="checkbox" checked={picked.includes(c.key)} onchange={(e) => (picked = e.currentTarget.checked ? [...picked, c.key] : picked.filter((k) => k !== c.key))} />
        {c.title} <span class="muted">{netName[c.net]}</span></label>
    {/each}
  </div>
  <div class="buttons"><button onclick={() => (store.panel = null)}>{t("Cancel")}</button><button class="primary" disabled={!picked.length} onclick={go}>{t("Forward")}</button></div>
</div>

<style>
  .fwd { width: 420px; max-width: 90vw; padding: 8px; display: flex; flex-direction: column; gap: 6px; }
  .list { max-height: 50vh; overflow-y: auto; }
  .row { display: flex; gap: 6px; align-items: center; padding: 3px 0; }
  .buttons { display: flex; justify-content: flex-end; gap: 6px; }
</style>
