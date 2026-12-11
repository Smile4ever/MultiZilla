<script lang="ts">
  import { netName } from "../lib/api";
  // Ctrl+J: type part of a name, ↑/↓ to choose, Enter opens the chat in a tab.
  import { store } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";

  let q = $state("");
  let sel = $state(0);
  let archived = $state(false);
  // at most a number per network, not in total: Telegram's pinned and busy chats would
  // otherwise fill the whole list and push Discord and IRC out of it
  const hits = $derived.by(() => {
    const cap = q ? 50 : 25;
    const per: Record<string, number> = {};
    return store.sortedChats().filter((c) => {
      if (!(archived || !c.archived)) return false;
      if (q && !c.title.toLowerCase().includes(q.toLowerCase()) && !(c.username ?? "").toLowerCase().includes(q.toLowerCase())) return false;
      per[c.net] = (per[c.net] ?? 0) + 1;
      return per[c.net] <= cap;
    });
  });

  function open(key: string) {
    store.panel = null;
    store.addTab(key);
  }

  function key(e: KeyboardEvent) {
    if (e.key === "ArrowDown") { sel = Math.min(sel + 1, hits.length - 1); e.preventDefault(); }
    else if (e.key === "ArrowUp") { sel = Math.max(sel - 1, 0); e.preventDefault(); }
    else if (e.key === "Enter" && hits[sel]) open(hits[sel].key);
  }
</script>

<div class="open">
  <!-- svelte-ignore a11y_autofocus -->
  <input bind:value={q} oninput={() => (sel = 0)} onkeydown={key} placeholder={t("Name of a friend, group or channel")} autofocus />
  <label class="check"><input type="checkbox" bind:checked={archived} /> {t("Also archived chats")}</label>
  <div class="hits">
    {#each hits as c, i (c.key)}
      <button class:sel={i === sel} onclick={() => open(c.key)} onmouseenter={() => (sel = i)}>
        <Avatar name={c.title} photo={c.photo} size={22} />
        <span class="name">{c.title}</span>
        <span class="muted">{netName[c.net]}</span>
      </button>
    {/each}
  </div>
  <button class="find" onclick={() => store.openRooms({ query: q.trim() })}>{label("&Join a group or channel…")}</button>
</div>

<style>
  .open { width: 480px; padding: 12px; display: flex; flex-direction: column; gap: 6px; }
  .check { display: flex; gap: 6px; align-items: center; font-size: 0.92rem; }
  .hits { max-height: 50vh; overflow-y: auto; }
  .hits button { display: flex; gap: 8px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 4px 6px; }
  .hits button.sel { background: var(--select); }
  .find { align-self: flex-start; }
  .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
