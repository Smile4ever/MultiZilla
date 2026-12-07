<script lang="ts">
  // A new Telegram group or channel: name, description, and the people to add.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  let title = $state("");
  let channel = $state(false);
  let description = $state("");
  let q = $state("");
  let users = $state<string[]>([]);
  $effect(() => {
    const set = (e: Event) => { const d = (e as CustomEvent).detail; title = d.title ?? ""; channel = !!d.channel; };
    window.addEventListener("mz-newgroup", set);
    return () => window.removeEventListener("mz-newgroup", set);
  });
  const people = $derived(store.sortedChats().filter((c) => c.net === "tg" && c.kind === "private" && c.user_id && (!q || c.title.toLowerCase().includes(q.toLowerCase()))).slice(0, 150));

  async function create() {
    const key = await store.run<string>("new_group", null, { title, channel, description, users }, "tg");
    if (key) {
      store.panel = null;
      await store.openKey(key);
    }
  }
</script>

<div class="new">
  <div class="kind">
    <label><input type="radio" checked={!channel} onchange={() => (channel = false)} /> {t("Group")}</label>
    <label><input type="radio" checked={channel} onchange={() => (channel = true)} /> {t("Channel")}</label>
  </div>
  <input placeholder={t("Name")} bind:value={title} />
  <textarea rows="2" placeholder={t("Description (optional)")} bind:value={description}></textarea>
  <b>{channel ? t("Subscribers to add (optional)") : t("Members")}</b>
  <input placeholder={t("Find a friend")} bind:value={q} />
  <div class="list">
    {#each people as c (c.key)}
      <label><input type="checkbox" checked={users.includes(c.user_id!)} onchange={(e) => (users = e.currentTarget.checked ? [...users, c.user_id!] : users.filter((u) => u !== c.user_id))} /> {c.title}</label>
    {/each}
  </div>
  <div class="buttons"><button onclick={() => (store.panel = null)}>{t("Cancel")}</button>
    <button class="primary" disabled={!title.trim() || (!channel && !users.length)} onclick={create}>{t("Create")}</button></div>
</div>

<style>
  .new { width: 440px; max-width: 90vw; padding: 10px; display: flex; flex-direction: column; gap: 6px; }
  .kind { display: flex; gap: 16px; }
  .list { max-height: 34vh; overflow-y: auto; display: flex; flex-direction: column; }
  .buttons { display: flex; justify-content: flex-end; gap: 6px; }
</style>
