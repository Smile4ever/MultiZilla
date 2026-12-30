<script lang="ts">
  import { isDc, isTg, netName, type NetId } from "../lib/api";
  // Friends at the top (you sent them something in the last days, or they wrote in the
  // last two), then acquaintances
  // and groups; archived chats behind "► Archived (n)", groups you haven't opened for a
  // while behind "► Rarely read (n)". Channels of one Discord server stand together under
  // it, folded. With two networks every chat says which one it belongs to.
  import type { Chat } from "../lib/api";
  import { byServer, channelName, type Row } from "../lib/chatlist";
  import { store } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";
  import DropList, { type DropGroup } from "./DropList.svelte";
  import { menu, type MenuItem } from "../lib/contextmenu.svelte";

  const both = $derived(Object.values(store.ready).filter(Boolean).length > 1);
  // people and groups each scrolling by themselves (the default), or one list: on a phone one
  // list unless chosen otherwise, two half screens leave too little of each
  const split = $derived(store.small ? store.config.sidebar_split === true : store.config.sidebar_split !== false);
  const preview = $derived(store.config.sidebar_preview !== false);
  const query = $derived(store.filter.trim().toLowerCase());

  // Pinned chats on top, in their own order. Then people: the one you last sent something to
  // first (those you never wrote to after them, by their last message); groups: the last
  // active first. Or everything A to Z (Preferences). Groups with unread messages come
  // right after the pinned ones (see waiting()).
  const alpha = $derived(store.config.sidebar_sort === "alpha");
  const collator = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });
  const person = (c: Chat) => c.kind === "private" || c.kind === "bot";

  /** Groups with something waiting go on top: a mention always (also in a muted group),
   * unread messages when the group is not muted, whatever it notifies for.
   * 0 = mentioned, 1 = unread, 2 = nothing waiting. */
  function waiting(c: Chat): number {
    if (c.mentions > 0) return 0;
    if (c.unread > 0 && !c.muted) return 1;
    return 2;
  }

  /** One section's order: people by what you sent last, groups by their last message. */
  function sorter(people: boolean) {
    return (a: Chat, b: Chat) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      if (a.pinned && a.pin_order !== b.pin_order) return a.pin_order - b.pin_order;
      if (!people && !a.pinned) {
        const wa = waiting(a), wb = waiting(b);
        if (wa !== wb) return wa - wb;
        // waiting groups: the newest message first, also in A-Z mode
        if (wa < 2) return b.rank - a.rank;
      }
      if (alpha) return collator.compare(a.title, b.title);
      return (people ? (b.sent ?? 0) - (a.sent ?? 0) : 0) || b.rank - a.rank;
    };
  }

  const visible = $derived.by(() => {
    const all = Object.values(store.chats);
    const matches = (c: Chat) => !query || c.title.toLowerCase().includes(query) || (c.username ?? "").toLowerCase().includes(query);
    const shown = all.filter((c) => matches(c) && store.folderMatch(c) && (query || store.showArchived || !c.archived));
    // someone who wrote in the last two days stands with your friends too
    const recent = Date.now() / 1000 - 2 * 86400;
    const close = (c: Chat) => c.friend || c.pinned || c.rank >= recent;
    // a search looks everywhere: no "rarely read" block then
    const rule = store.rareRule();
    const rare = (c: Chat) => !query && store.isRare(c, rule);
    const groups = shown.filter((c) => !person(c)).sort(sorter(false));
    return {
      friends: shown.filter((c) => person(c) && close(c)).sort(sorter(true)),
      others: shown.filter((c) => person(c) && !close(c)).sort(sorter(true)),
      groups: groups.filter((c) => !rare(c)),
      rare: groups.filter(rare),
      archived: all.filter((c) => c.archived).length,
    };
  });

  function tag(c: Chat): string {
    return [both ? netName[c.net] : "", c.kind === "channel" ? t("channel") : "",
      c.kind === "bot" ? "bot" : "", c.muted ? t("muted") : ""].filter(Boolean).join(", ");
  }

  // folders: Telegram's own chat folders, Discord DMs and each Discord server
  // Discord's servers, per account ("dc", "dc-2", …)
  const servers = $derived.by(() => {
    const per = new Map<NetId, Map<string, string>>();
    for (const c of Object.values(store.chats)) {
      if (!isDc(c.net)) continue;
      if (!per.has(c.net)) per.set(c.net, new Map());
      if (c.guild && c.server) per.get(c.net)!.set(c.guild, c.server);
    }
    return store.dcNets().filter((n) => per.has(n)).map((net) => ({ net, list: [...per.get(net)!.entries()].sort((a, b) => a[1].localeCompare(b[1])) }));
  });
  const ircServers = $derived(
    [...new Set(Object.values(store.chats).filter((c) => c.net === "irc" && c.server).map((c) => c.server!))].sort((a, b) => a.localeCompare(b)),
  );

  // the folder list (DropList: the webview's <select> pop-up does not scroll)
  const groups = $derived.by(() => {
    const out: DropGroup[] = [{ label: "", items: [{ value: "all", text: t("All chats") }] }];
    for (const [net, list] of Object.entries(store.folders).sort(([a], [b]) => a.localeCompare(b))) {
      if (list?.length) out.push({ label: netName[net], items: list.map((f) => ({ value: `${net}:${f.id}`, text: f.title })) });
    }
    for (const { net, list } of servers) {
      // one account: as before; more: each under its own name ("Discord 2")
      const name = servers.length > 1 ? netName[net] : "Discord";
      out.push({ label: name, items: [
        { value: `${net}:dm`, text: t("{net}: direct messages", { net: name }) },
        ...list.map(([id, server]) => ({ value: `${net}:g:${id}`, text: `${name}: ${server}` })),
      ] });
    }
    if (ircServers.length) out.push({ label: "IRC", items: [
      ...(ircServers.length > 1 ? [{ value: "irc", text: t("IRC: all servers") }] : []),
      ...ircServers.map((name) => ({ value: `irc:s:${name}`, text: t("IRC: {server}", { server: name }) })),
    ] });
    // every other network (Matrix, plugins) under its own name, as Discord and IRC: all of
    // its chats, and per server when its chats name one
    // (not Telegram, IRC and Discord, built-in plugins with folders of their own above)
    for (const p of store.plugins.filter((x) => x.type !== "feature" && !isTg(x.id) && !isDc(x.id) && x.id !== "irc")) {
      const chats = Object.values(store.chats).filter((c) => c.net === p.id);
      if (!chats.length) continue;
      const names = [...new Set(chats.map((c) => c.server).filter((s): s is string => Boolean(s)))].sort((a, b) => a.localeCompare(b));
      out.push({ label: p.name, items: [
        { value: `net:${p.id}`, text: t("{net}: all chats", { net: p.name }) },
        ...(names.length > 1 ? names.map((s) => ({ value: `net:${p.id}:s:${s}`, text: `${p.name}: ${s}` })) : []),
      ] });
    }
    return out;
  });
  const current = $derived(groups.flatMap((g) => g.items).find((c) => c.value === store.folder)?.text ?? t("All chats"));

  // the keyboard: ↓ from the search field into the list, ↑/↓/Home/End through it, Enter in
  // the search field opens the first match, Esc back to the search field
  function keys(e: KeyboardEvent) {
    const aside = e.currentTarget as HTMLElement;
    const rows = [...aside.querySelectorAll<HTMLButtonElement>(".list .row")];
    const search = aside.querySelector<HTMLInputElement>(".search");
    const t = e.target as HTMLElement;
    if (t === search) {
      if (e.key === "ArrowDown" && rows.length) { e.preventDefault(); rows[0].focus(); }
      else if (e.key === "Enter" && rows.length && store.filter.trim()) { e.preventDefault(); rows[0].click(); }
      return;
    }
    const i = rows.indexOf(t as HTMLButtonElement);
    if (i < 0) return;
    const go = (j: number) => { e.preventDefault(); rows[Math.max(0, Math.min(rows.length - 1, j))]?.focus(); };
    if (e.key === "ArrowDown") go(i + 1);
    else if (e.key === "ArrowUp") { if (i === 0) { e.preventDefault(); search?.focus(); } else go(i - 1); }
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(rows.length - 1);
    else if (e.key === "PageDown") go(i + 10);
    else if (e.key === "PageUp") go(i - 10);
    else if (e.key === "Escape") { e.preventDefault(); search?.focus(); }
  }

  // a server's channels: together under it, unless the folder is that one server already
  const grouping = $derived(!/^dc(-\d+)?:g:/.test(store.folder));
  const tree = (list: Chat[]): Row[] => (grouping ? byServer(list) : list.map((chat) => ({ kind: "chat", chat })));
  const openServers = $derived(new Set(store.openServers()));

  /** Right-click on a server or on "Rarely read": the same for all of its chats. */
  function bulkMenu(e: MouseEvent, chats: Chat[], server?: { net: string; guild: string; name: string }) {
    const keys = chats.map((c) => c.key);
    const items: MenuItem[] = [];
    if (server) items.push({ text: t("Show only {server}", { server: server.name }), run: () => (store.folder = `${server.net}:g:${server.guild}`) }, "-");
    items.push({ text: t("Mark all as read ({n})", { n: chats.filter((c) => c.unread || c.mentions).length }), run: () => store.markAllRead(keys) });
    items.push({ text: t("Mute all for 8 hours"), run: () => store.muteAll(keys, 8 * 3600) });
    items.push({ text: t("Mute all forever"), run: () => store.muteAll(keys, 366 * 86400) });
    if (chats.some((c) => c.muted)) items.push({ text: t("Unmute all"), run: () => store.muteAll(keys, 0) });
    menu(e, items);
  }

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
    if (isTg(c.net) || store.pluginCan(c.net, "archive")) items.push({ text: c.archived ? t("Unarchive") : t("Archive"), run: () => store.archive(c.key, !c.archived) });
    if (c.unread || c.mentions) items.push({ text: t("Mark as read"), run: async () => { await store.addTab(c.key, false); store.markRead(c.key); } });
    items.push("-");
    if (c.kind === "private" || c.kind === "bot") {
      const list = store.notifyOnline();
      const on = list.includes(c.key);
      items.push({ text: on ? t("Don't notify when online") : t("Notify when online"), run: () => store.setConfig({ notify_online: on ? list.filter((k) => k !== c.key) : [...list, c.key] }) });
      items.push({ text: t("Who is {name}?", { name: c.title }), run: async () => {
        const r = await store.run<Record<string, unknown>>("whois", c.key);
        if (r) { store.whois = r; store.panel = "whois"; }
      } });
      items.push({ text: t("Block…"), run: () => store.confirm(t("Block {name}? They can no longer send you messages.", { name: c.title }), t("Block"), () => store.run("block", c.key, { on: true }), true) });
    } else {
      const every = store.groupNotify(c.key) === "all";
      items.push({ text: every ? t("Notify only when mentioned") : t("Notify for every message"), run: () => store.setGroupNotify(c.key, every ? "mentions" : "all") });
      items.push({ text: t("Members"), run: async () => { await store.addTab(c.key); store.toggleMembers(true); } });
      items.push({ text: t("Manage…"), run: () => { store.managing = c.key; store.panel = "manage"; } });
    }
    items.push({ text: c.kind === "private" || c.kind === "bot" ? t("Delete chat…") : t("Leave…"), run: () => c.net === "irc" && c.kind === "group" ? store.leaveIrc(c) :
      store.confirm(c.kind === "private" || c.kind === "bot" ? t("Delete the whole conversation with {name}? This can't be undone.", { name: c.title }) : t("Leave {name}?", { name: c.title }),
        t("Yes"), async () => { if (await store.done(c.kind === "private" || c.kind === "bot" ? "delete_chat" : "leave", c.key)) store.closeTab(c.key); }, true) });
    menu(e, items);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside class="sidebar" onkeydown={keys}>
  <div class="above">
  {#if groups.length > 1}
    <div class="folder"><DropList {groups} text={current} value={store.folder} title={t("Chat folder")} onpick={(v) => (store.folder = v)} /></div>
  {/if}
  <div class="find">
    <input class="search" placeholder={t("Find a friend or group")} bind:value={store.filter} />
    {#if store.filter}<button class="clear" title={t("Clear (Esc)")} onclick={(e) => { store.filter = ""; (e.currentTarget.previousElementSibling as HTMLInputElement | null)?.focus(); }}>✕</button>{/if}
  </div>
  </div>
  {#snippet rows(list: Chat[], inServer = false)}
    {#each list as c (c.key)}
      <button
        class="row"
        class:sub={inServer}
        class:active={store.active === c.key}
        class:unread={c.unread > 0 && !c.muted}
        onclick={() => store.addTab(c.key)}
        oncontextmenu={(e) => context(e, c)}
        title={c.title}
      >
        <span class="av" class:story={c.stories}><Avatar name={c.title} photo={c.photo} online={c.online} size={store.mobile ? 44 : 28} /></span>
        <span class="name">
          <span class="title">
            {#if c.pinned}<span class="pin">📌</span>{/if}{inServer ? channelName(c) : c.title}
            {#if tag(c) && !store.mobile}<span class="tag">{tag(c)}</span>{/if}
          </span>
          <!-- Android: the network under the name, so that both have room -->
          {#if store.mobile}
            {@const under = [tag(c), preview ? c.last_text : ""].filter(Boolean).join(" · ")}
            {#if under}<span class="last">{under}</span>{/if}
          {:else if preview && c.last_text}<span class="last">{c.last_text}</span>{/if}
        </span>
        {#if c.unread > 0}<span class="badge" class:mention={c.mentions > 0} class:quiet={c.muted}>{c.unread}</span>{/if}
      </button>
    {/each}
  {/snippet}
  {#snippet section(heading: string, list: Chat[])}
    {#if list.length}
      <div class="heading">{heading} <span class="muted">({list.length})</span></div>
      {@render rows(list)}
    {/if}
  {/snippet}
  <!-- groups: a Discord server is one foldable row with its channels under it -->
  {#snippet grouped(list: Chat[])}
    {#each tree(list) as r (r.kind === "chat" ? r.chat.key : `server:${r.id}`)}
      {#if r.kind === "chat"}
        {@render rows([r.chat])}
      {:else}
        {@const open = openServers.has(r.id) || !!query}
        <button class="row server" class:unread={r.unread > 0} onclick={() => store.toggleServer(r.id)} oncontextmenu={(e) => bulkMenu(e, r.chats, r)}
          title={open ? t("Fold {server}", { server: r.name }) : t("Unfold {server}", { server: r.name })} aria-expanded={open}>
          <span class="fold">{open ? "▼" : "►"}</span>
          <span class="av"><Avatar name={r.name} photo={r.photo} size={store.mobile ? 44 : 28} /></span>
          <span class="name"><span class="title">{r.name} {#if r.net !== "dc" && store.dcNets().length > 1}<span class="tag">{netName[r.net]}</span> {/if}<span class="tag">{t("{n} channels", { n: r.chats.length })}</span></span></span>
          {#if r.unread > 0 || r.mentions > 0}<span class="badge" class:mention={r.mentions > 0}>{r.unread || r.mentions}</span>{/if}
        </button>
        {#if open}{@render rows(r.chats, true)}{/if}
      {/if}
    {/each}
  {/snippet}
  {#snippet groupSection(heading: string, list: Chat[])}
    {#if list.length}
      <div class="heading">{heading} <span class="muted">({list.length})</span></div>
      {@render grouped(list)}
    {/if}
  {/snippet}
  {#snippet rareRow()}
    {#if visible.rare.length}
      {@const unread = visible.rare.filter((c) => !c.muted).reduce((n, c) => n + c.unread, 0)}
      <button class="row archived" onclick={() => (store.showRare = !store.showRare)} oncontextmenu={(e) => bulkMenu(e, visible.rare)}
        title={t("Groups you haven't opened for {n} days (Preferences › Appearance)", { n: store.rareRule().days })}>
        <span class="name">{store.showRare ? "▼" : "►"} {t("Rarely read ({n})", { n: visible.rare.length })}</span>
        {#if unread > 0}<span class="badge quiet">{unread}</span>{/if}
      </button>
      {#if store.showRare}{@render grouped(visible.rare)}{/if}
    {/if}
  {/snippet}
  {#snippet archivedRow()}
    {#if visible.archived && !query}
      <button class="row archived" onclick={() => (store.showArchived = !store.showArchived)}>{store.showArchived ? "▼" : "►"} {t("Archived ({n})", { n: visible.archived })}</button>
    {/if}
  {/snippet}
  {#if split}
    <!-- as in the Python version: people on top, groups below, each scrolling by itself;
         no people (a folder or search shows only groups): the groups move up -->
    {#if visible.friends.length || visible.others.length || !(visible.groups.length || visible.rare.length || visible.archived)}
      <div class="list people" style:flex-grow={visible.groups.length || visible.rare.length ? 1 : 2}>
        {@render section(t("Friends"), visible.friends)}
        {@render section(t("Acquaintances"), visible.others)}
      </div>
    {/if}
    {#if visible.groups.length || visible.rare.length || visible.archived}
      <div class="list groups">
        {@render groupSection(t("Groups"), visible.groups)}
        {@render rareRow()}
        {@render archivedRow()}
      </div>
    {/if}
  {:else}
    <div class="list">
      {@render section(t("Friends"), visible.friends)}
      {@render section(t("Acquaintances"), visible.others)}
      {@render groupSection(t("Groups"), visible.groups)}
      {@render rareRow()}
      {@render archivedRow()}
    </div>
  {/if}
</aside>

<style>
  .sidebar { display: flex; flex-direction: column; background: var(--list-bg); color: var(--list-fg); min-width: 0; min-height: 0; height: 100%; overflow: hidden; }
  .find { position: relative; margin: 6px; display: flex; }
  .search { flex: 1; min-width: 0; padding-right: 24px; }
  .clear { position: absolute; right: 2px; top: 50%; transform: translateY(-50%); border: 0; background: none; padding: 0 6px; color: var(--list-off); }
  .clear:hover { color: var(--fg); }
  .folder { margin: 6px 6px 0; font-size: 0.92rem; }
  .av { display: inline-flex; border-radius: 50%; }
  .av.story { box-shadow: 0 0 0 2px var(--accent); }
  .list { overflow-y: auto; flex: 1; min-height: 0; }
  .list.people, .list.groups { flex-basis: 0; }
  .list.people + .list.groups { border-top: 2px solid var(--sep); }
  .heading { padding: 8px 8px 3px; font-weight: 600; font-size: 0.92rem; color: var(--info); }
  .row {
    display: flex; align-items: center; gap: 8px; width: 100%; text-align: left;
    border: 0; border-radius: 0; background: none; padding: 4px 8px; font-size: var(--font-size);
  }
  /* only with a pointer that hovers: a touch screen keeps the last row you tapped "hovered" */
  @media (hover: hover) { .row:hover { background: var(--strip); } }
  .row:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .row.active { background: var(--select); }
  .name { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .title, .last { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .last { color: var(--list-off); font-size: 0.85em; line-height: 1.25; }
  .unread .title { font-weight: 600; }
  .tag { color: var(--list-off); font-size: 0.85rem; margin-left: 5px; }
  .pin { font-size: 0.77rem; margin-right: 3px; }
  .badge { background: var(--accent); color: #fff; border-radius: 9px; padding: 0 6px; font-size: 0.85rem; }
  .badge.mention { background: var(--activity); }
  .badge.quiet { background: var(--list-off); }
  .archived { color: var(--list-off); padding: 8px; }
  /* a Discord server's row, and its channels indented under it */
  .server .fold { width: 1em; color: var(--list-off); font-size: 0.8em; }
  .server .title { font-weight: 600; }
  .row.sub { padding-left: 26px; }
  /* Android: rows for a finger; the folder and the search field share a line */
  :global(.mobile) .above { display: flex; flex-direction: row-reverse; gap: 6px; padding: 6px 8px; }
  :global(.mobile) .find { flex: 3; min-width: 0; margin: 0; }
  :global(.mobile) .folder { flex: 2; min-width: 0; margin: 0; }
  :global(.mobile) .search { padding-right: 44px; }
  :global(.mobile) .clear { min-width: 44px; }
  :global(.mobile) .heading { padding: 10px 14px 4px; }
  :global(.mobile) .row { min-height: 60px; gap: 12px; padding: 6px 14px; }
  :global(.mobile) .row:active { background: var(--strip); }
  :global(.mobile) .row.archived { min-height: 48px; }
  :global(.mobile) .row.sub { padding-left: 40px; }
  :global(.mobile) .badge { min-width: 22px; line-height: 22px; border-radius: 11px; text-align: center; }
</style>
