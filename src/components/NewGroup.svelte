<script lang="ts">
  // A new group: name, description and the people to add. On Telegram also a channel; on
  // every network whose plugin can ("new_group" in plugin.json's "can": a Discord group DM,
  // a Matrix room). The network of the open chat when it can, else the first that can.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { isTg, netName, netOfKey } from "../lib/api";

  const nets = store.groupNets();
  const here = store.active.includes(":") ? netOfKey(store.active) : "";
  let net = $state(nets.includes(here) ? here : isTg(here) ? store.tgNet() : (nets[0] ?? store.tgNet()));

  let title = $state("");
  let channel = $state(false);
  // a channel only on Telegram
  const isChannel = $derived(channel && isTg(net));
  let description = $state("");
  let q = $state("");
  let users = $state<string[]>([]);
  $effect(() => {
    const set = (e: Event) => { const d = (e as CustomEvent).detail; title = d.title ?? ""; channel = !!d.channel; };
    window.addEventListener("mz-newgroup", set);
    return () => window.removeEventListener("mz-newgroup", set);
  });
  const people = $derived(store.sortedChats().filter((c) => c.net === net && c.kind === "private" && c.user_id && c.title.trim() && (!q || c.title.toLowerCase().includes(q.toLowerCase()))).slice(0, 150));

  async function create() {
    const key = await store.run<string>("new_group", null, { title, channel: isChannel, description, users }, net);
    if (key) {
      store.panel = null;
      await store.openKey(key);
    }
  }
</script>

<div class="new">
  {#if nets.length > 1}
    <select bind:value={net} onchange={() => (users = [])} aria-label={t("Network")}>
      {#each nets as n (n)}<option value={n}>{netName[n]}</option>{/each}
    </select>
  {/if}
  {#if isTg(net)}
    <div class="kind">
      <label><input type="radio" checked={!channel} onchange={() => (channel = false)} /> {t("Group")}</label>
      <label><input type="radio" checked={channel} onchange={() => (channel = true)} /> {t("Channel")}</label>
    </div>
  {/if}
  <p class="hint">{isChannel
    ? t("In a channel only you, and the admins you choose, can post. Subscribers only read along. Use it for announcements, like a newsletter.")
    : t("In a group everyone can write. Use it to chat together.")}</p>
  <input placeholder={t("Name")} bind:value={title} />
  <textarea rows="2" placeholder={t("Description (optional)")} bind:value={description}></textarea>
  <b>{isChannel ? t("Subscribers to add (optional)") : t("Members")}</b>
  <input placeholder={t("Find a friend")} bind:value={q} />
  <div class="list">
    {#each people as c (c.key)}
      <label><input type="checkbox" checked={users.includes(c.user_id!)} onchange={(e) => (users = e.currentTarget.checked ? [...users, c.user_id!] : users.filter((u) => u !== c.user_id))} /> {c.title}</label>
    {/each}
  </div>
  <div class="buttons"><button onclick={() => (store.panel = null)}>{t("Cancel")}</button>
    <button class="primary" disabled={isTg(net) && (!title.trim() || (!isChannel && !users.length))} onclick={create}>{t("Create")}</button></div>
</div>

<style>
  .new { width: 440px; max-width: 90vw; padding: 10px; display: flex; flex-direction: column; gap: 6px; }
  .kind { display: flex; gap: 16px; }
  .hint { margin: 0; font-size: 0.92rem; opacity: 0.75; }
  .list { max-height: 34vh; overflow-y: auto; display: flex; flex-direction: column; }
  .buttons { display: flex; justify-content: flex-end; gap: 6px; }
</style>
