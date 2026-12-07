<script lang="ts">
  // Friends at the top (you sent them something in the last days), then acquaintances
  // and groups; archived chats behind "► Archived (n)". With two networks every chat
  // says which one it belongs to.
  import type { Chat } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";
  import { menu, type MenuItem } from "../lib/contextmenu.svelte";

  const both = $derived(store.ready.tg && store.ready.dc);
  const query = $derived(store.filter.trim().toLowerCase());

  const visible = $derived.by(() => {
    const all = store.sortedChats();
    const matches = (c: Chat) => !query || c.title.toLowerCase().includes(query) || (c.username ?? "").toLowerCase().includes(query);
    const shown = all.filter((c) => matches(c) && store.folderMatch(c) && (query || store.showArchived || !c.archived));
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

  // folders: Telegram's own chat folders, Discord DMs and each Discord server
  const servers = $derived.by(() => {
    const seen = new Map<string, string>();
    for (const c of Object.values(store.chats)) if (c.guild && c.server) seen.set(c.guild, c.server);
    return [...seen.entries()].sort((a, b) => a[1].localeCompare(b[1]));
  });

  function context(e: MouseEvent, c: Chat) {
    const items: MenuItem[] = [
      { text: label("&Open chat…").replace("…", ""), run: () => store.addTab(c.key) },
      { text: c.pinned ? t("Unpin") : t("Pin"), run: () => store.setPinned(c.key, !c.pinned) },
    ];
    if (c.muted) items.push({ text: t("Unmute"), run: () => store.setMuted(c.key, 0) });
    else {
      items.push({ text: t("Mute for 1 hour"), run: () => store.setMuted(c.key, 3600) });
      items.push({ text: t("Mute for 8 hours"), run: () => store.setMuted(c.key, 8 * 3600) });
      items.push({ text: t("Mute for 2 days"), run: () => store.setMuted(c.key, 2 * 86400) });
      items.push({ text: t("Mute forever"), run: () => store.setMuted(c.key, 366 * 86400) });
    }
    if (c.net === "tg") items.push({ text: c.archived ? t("Unarchive") : t("Archive"), run: () => store.archive(c.key, !c.archived) });
    if (c.unread || c.mentions) items.push({ text: t("Mark as read"), run: async () => { await store.addTab(c.key, false); store.markRead(c.key); } });
    items.push("-");
    if (c.kind === "private" || c.kind === "bot") {
      const list = (store.config.notify_online as string[]) ?? [];
      const on = list.includes(c.key);
      items.push({ text: on ? t("Don't notify when online") : t("Notify when online"), run: () => store.setConfig({ notify_online: on ? list.filter((k) => k !== c.key) : [...list, c.key] }) });
      items.push({ text: t("Who is {name}?", { name: c.title }), run: async () => {
        const r = await store.run<Record<string, unknown>>("whois", c.key);
        if (r) { store.whois = r; store.panel = "whois"; }
      } });
      items.push({ text: t("Block…"), run: () => store.confirm(t("Block {name}? They can no longer send you messages.", { name: c.title }), t("Block"), () => store.run("block", c.key, { on: true }), true) });
    } else {
      items.push({ text: t("Members"), run: async () => { await store.addTab(c.key); store.showMembers = true; store.loadMembers(c.key); } });
      items.push({ text: t("Manage…"), run: () => { store.managing = c.key; store.panel = "manage"; } });
    }
    items.push({ text: c.kind === "private" || c.kind === "bot" ? t("Delete chat…") : t("Leave…"), run: () =>
      store.confirm(c.kind === "private" || c.kind === "bot" ? t("Delete the whole conversation with {name}? This can't be undone.", { name: c.title }) : t("Leave {name}?", { name: c.title }),
        t("Yes"), async () => { if ((await store.run(c.kind === "private" || c.kind === "bot" ? "delete_chat" : "leave", c.key)) !== null) store.closeTab(c.key); }, true) });
    menu(e, items);
  }
</script>

<aside class="sidebar">
  {#if store.folders.length || servers.length}
    <select class="folder" bind:value={store.folder} title={t("Chat folder")}>
      <option value="all">{t("All chats")}</option>
      {#if store.folders.length}<optgroup label="Telegram">{#each store.folders as f}<option value="tg:{f.id}">{f.title}</option>{/each}</optgroup>{/if}
      {#if servers.length}
        <optgroup label="Discord">
          <option value="dc:dm">{t("Discord: direct messages")}</option>
          {#each servers as [id, name]}<option value="dc:g:{id}">{t("Discord: {server}", { server: name })}</option>{/each}
        </optgroup>
      {/if}
    </select>
  {/if}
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
            <span class="av" class:story={c.stories}><Avatar name={c.title} photo={c.photo} online={c.online} /></span>
            <span class="name">
              {#if c.pinned}<span class="pin">📌</span>{/if}{c.title}
              {#if tag(c)}<span class="tag">{tag(c)}</span>{/if}
            </span>
            {#if c.unread > 0}<span class="badge" class:mention={c.mentions > 0} class:quiet={c.muted}>{c.unread}</span>{/if}
          </button>
        {/each}
      {/if}
    {/each}
    {#if visible.archived && !query}
      <button class="row archived" onclick={() => (store.showArchived = !store.showArchived)}>{store.showArchived ? "▼" : "►"} {t("Archived ({n})", { n: visible.archived })}</button>
    {/if}
  </div>
</aside>

<style>
  .sidebar { display: flex; flex-direction: column; background: var(--list-bg); color: var(--list-fg); min-width: 0; min-height: 0; height: 100%; overflow: hidden; }
  .search { margin: 6px; }
  .folder { margin: 6px 6px 0; padding: 2px 4px; font-size: 12px; }
  .av { display: inline-flex; border-radius: 50%; }
  .av.story { box-shadow: 0 0 0 2px var(--accent); }
  .list { overflow-y: auto; flex: 1; min-height: 0; }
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
