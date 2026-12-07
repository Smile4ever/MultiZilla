<script lang="ts">
  // Friends at the top (you sent them something in the last days), then acquaintances
  // and groups; archived chats behind "► Archived (n)". With two networks every chat
  // says which one it belongs to.
  import type { Chat } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";
  import { menu } from "../lib/contextmenu.svelte";

  const both = $derived(store.ready.tg && store.ready.dc);
  const query = $derived(store.filter.trim().toLowerCase());

  const visible = $derived.by(() => {
    const all = store.sortedChats();
    const matches = (c: Chat) => !query || c.title.toLowerCase().includes(query) || (c.username ?? "").toLowerCase().includes(query);
    const shown = all.filter((c) => matches(c) && (query || store.showArchived || !c.archived));
    return {
      friends: shown.filter((c) => (c.kind === "private" || c.kind === "bot") && (c.friend || c.pinned)),
      others: shown.filter((c) => (c.kind === "private" || c.kind === "bot") && !c.friend && !c.pinned),
      groups: shown.filter((c) => c.kind === "group" || c.kind === "channel"),
      archived: all.filter((c) => c.archived).length,
    };
  });

  function tag(c: Chat): string {
    return [both ? (c.net === "tg" ? "Telegram" : "Discord") : "", c.kind === "channel" ? t("channel") : "",
      c.kind === "bot" ? "bot" : "", c.muted ? t("muted") : ""].filter(Boolean).join(", ");
  }

  function context(e: MouseEvent, c: Chat) {
    const items = [
      { text: label("&Open chat…").replace("…", ""), run: () => store.addTab(c.key) },
      { text: c.pinned ? t("Unpin") : t("Pin"), run: () => store.setPinned(c.key, !c.pinned) },
    ];
    if (c.net === "tg") {
      items.push(
        c.muted
          ? { text: t("Unmute"), run: () => store.setMuted(c.key, 0) }
          : { text: t("Mute for 8 hours"), run: () => store.setMuted(c.key, 8 * 3600) },
      );
      if (!c.muted) items.push({ text: t("Mute forever"), run: () => store.setMuted(c.key, 366 * 86400) });
    }
    menu(e, items);
  }
</script>

<aside class="sidebar">
  <input class="search" placeholder={t("Find a friend or group")} bind:value={store.filter} />
  <div class="list">
    {#each [[t("Friends"), visible.friends], [t("Acquaintances"), visible.others], [t("Groups"), visible.groups]] as [heading, list]}
      {#if (list as Chat[]).length}
        <div class="heading">{heading} <span class="muted">({(list as Chat[]).length})</span></div>
        {#each list as Chat[] as c (c.key)}
          <button
            class="row"
            class:active={store.active === c.key}
            class:unread={c.unread > 0 && !c.muted}
            onclick={() => store.addTab(c.key)}
            oncontextmenu={(e) => context(e, c)}
            title={c.title}
          >
            <Avatar name={c.title} photo={c.photo} online={c.online} />
            <span class="name">
              {#if c.pinned}<span class="pin">📌</span>{/if}{c.title}
              {#if tag(c)}<span class="tag">{tag(c)}</span>{/if}
            </span>
            {#if c.unread > 0}<span class="badge" class:mention={c.mentions > 0} class:quiet={c.muted}>{c.unread}</span>{/if}
          </button>
        {/each}
      {/if}
    {/each}
    {#if visible.archived && !store.showArchived && !query}
      <button class="row archived" onclick={() => (store.showArchived = true)}>► {t("Archived ({n})", { n: visible.archived })}</button>
    {/if}
  </div>
</aside>

<style>
  .sidebar { display: flex; flex-direction: column; background: var(--list-bg); color: var(--list-fg); min-width: 0; height: 100%; }
  .search { margin: 6px; }
  .list { overflow-y: auto; flex: 1; }
  .heading { padding: 8px 8px 3px; font-weight: 600; font-size: 12px; color: var(--info); }
  .row {
    display: flex; align-items: center; gap: 8px; width: 100%; text-align: left;
    border: 0; border-radius: 0; background: none; padding: 4px 8px; font-size: var(--font-size);
  }
  .row:hover { background: var(--strip); }
  .row.active { background: var(--select); }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .unread .name { font-weight: 600; }
  .tag { color: var(--list-off); font-size: 11px; margin-left: 5px; }
  .pin { font-size: 10px; margin-right: 3px; }
  .badge { background: var(--accent); color: #fff; border-radius: 9px; padding: 0 6px; font-size: 11px; }
  .badge.mention { background: var(--activity); }
  .badge.quiet { background: var(--list-off); }
  .archived { color: var(--list-off); padding: 8px; }
</style>
