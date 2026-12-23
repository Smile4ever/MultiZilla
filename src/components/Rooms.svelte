<script lang="ts">
  // Join a group or channel, on every network: Telegram's public groups and channels, an IRC
  // server's channel list (LIST, kept for 10 minutes), the directory of every plugin whose
  // plugin.json says it has one ("rooms": Matrix's public rooms, on its own server or
  // another), or a Discord invite. Type to search; Enter or a click joins.
  import { api, isDc, isTg, netName, netOfKey } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { errText } from "../lib/actions";
  import { onDestroy, untrack } from "svelte";

  interface Room { id: string; name: string; topic: string; members?: number; joined?: boolean; server?: string; key?: string }
  interface Source { value: string; net: string; server: string; label: string }
  interface Answer { rooms: Room[]; total?: number; partial?: boolean; next?: string | null }

  // a plugin with a directory ("rooms.directory" in its plugin.json), and the servers it offers
  const hasDir = (net: string) => Boolean(store.roomsOf(net)?.directory);
  const servers = (net: string) => store.roomsOf(net)?.servers ?? null;
  // where to look: Telegram, Discord, every IRC server and every plugin account with a
  // directory, when connected
  const sources = $derived.by(() => {
    const out: Source[] = [];
    // every Telegram account ("tg", "tg-2", …)
    for (const n of store.tgNets().filter((x) => store.ready[x])) {
      const me = store.identity[n]?.username;
      out.push({ value: n, net: n, server: "", label: me && n !== "tg" ? `${netName[n]} (@${me})` : netName[n] });
    }
    // every Discord account ("dc", "dc-2", …): invites only
    for (const n of store.dcNets().filter((x) => store.ready[x])) {
      const me = store.identity[n]?.username;
      out.push({ value: n, net: n, server: "", label: me && n !== "dc" ? `${netName[n]} (@${me})` : netName[n] });
    }
    if (store.ready.irc) {
      for (const s of (store.config.irc_servers as Record<string, unknown>[]) ?? []) {
        const name = String(s.name || s.host || "");
        if (name) out.push({ value: `irc:${name}`, net: "irc", server: name, label: t("IRC: {server}", { server: name }) });
      }
    }
    // every account of a plugin with a directory ("matrix", "matrix-2", …)
    for (const p of store.plugins.filter((x) => x.id !== "irc" && !isDc(x.id) && !isTg(x.id) && hasDir(x.id) && store.ready[x.id])) {
      const me = store.identity[p.id]?.username;
      out.push({ value: p.id, net: p.id, server: "", label: me ? `${p.name} (${me})` : p.name });
    }
    return out;
  });

  // start with what was asked, else the network of the chat in front
  function first(): string {
    const want = store.rooms;
    if (want?.net && hasDir(want.net)) return want.net;
    if (want?.net === "irc" && want.server) return `irc:${want.server}`;
    if (isTg(want?.net) || isDc(want?.net)) return want!.net!;
    const c = store.chats[store.active];
    const n = c ? netOfKey(c.key) : "";
    if (n === "irc" && c?.server) return `irc:${c.server}`;
    if (isTg(n) || isDc(n) || hasDir(n)) return n;
    return "";
  }

  let source = $state(first());
  const src = $derived(sources.find((s) => s.value === source) ?? sources[0]);
  let query = $state(store.rooms?.query ?? "");
  // a plugin with servers: the directory of another server
  let hs = $state("");
  let rooms = $state<Room[]>([]);
  let total = $state<number | null>(null);
  let partial = $state(false);
  let next = $state<string | null>(null);
  let busy = $state(false);
  let error = $state("");
  let sel = $state(0);
  let asked = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function load(more = false) {
    if (!src) return;
    const n = ++asked;
    // Discord has no list of servers to join, only invites
    if (isDc(src.net)) {
      rooms = []; total = null; partial = false; next = null; busy = false; error = "";
      return;
    }
    busy = true;
    error = "";
    try {
      const args: Record<string, unknown> = { query: query.trim(), server: servers(src.net) ? hs.trim() : src.server };
      if (more && next) args.since = next;
      const r = await api.act<Answer>("directory", null, args, src.net);
      if (n !== asked) return;
      rooms = more ? [...rooms, ...r.rooms] : r.rooms;
      total = r.total ?? null;
      partial = Boolean(r.partial);
      next = r.next ?? null;
      if (!more) sel = 0;
      // IRC still sending its list: look again in a moment
      clearTimeout(timer);
      if (partial) timer = setTimeout(() => load(), 3000);
    } catch (e) {
      if (n === asked) { error = errText(e); rooms = []; total = null; partial = false; }
    } finally {
      if (n === asked) busy = false;
    }
  }

  // a new search a moment after typing stops
  function typed() {
    clearTimeout(timer);
    timer = setTimeout(() => load(), 350);
  }

  $effect(() => {
    // again when the network changes
    void src?.value;
    rooms = [];
    next = null;
    untrack(() => load());
  });
  onDestroy(() => clearTimeout(timer));

  async function join(r: Room) {
    if (!src) return;
    store.panel = null;
    store.rooms = null;
    if (r.joined && r.key) return store.addTab(r.key);
    await store.joinFromInfo(src.net, src.net === "irc" ? src.server : null, r.id);
  }

  // a name that is not in the list yet: join it all the same
  const typedName = $derived.by(() => {
    const q = query.trim();
    if (!q || !src || rooms.some((r) => r.id.toLowerCase() === q.toLowerCase())) return "";
    if (src.net === "irc") return /^[#&]/.test(q) ? q : /^[^\s,]+$/.test(q) ? `#${q}` : "";
    if (isDc(src.net)) return /^(https?:\/\/)?(discord\.gg|(www\.)?discord(app)?\.com\/invite)\/\S+$/.test(q) || /^[\w-]{2,}$/.test(q) ? q : "";
    if (isTg(src.net)) return /^(https?:\/\/)?t\.me\/\S+$/.test(q) || /^@\w{4,}$/.test(q) ? q : "";
    // a plugin: what its plugin.json calls a whole room name
    const names = store.roomsOf(src.net)?.names;
    try { return names && new RegExp(names).test(q) ? q : ""; } catch { return ""; }
  });

  function key(e: KeyboardEvent) {
    if (e.key === "ArrowDown") { sel = Math.min(sel + 1, rooms.length - 1); e.preventDefault(); }
    else if (e.key === "ArrowUp") { sel = Math.max(sel - 1, 0); e.preventDefault(); }
    else if (e.key === "Enter") {
      if (rooms[sel]) join(rooms[sel]);
      else if (typedName) join({ id: typedName, name: typedName, topic: "" });
    }
  }
</script>

<div class="rooms">
  {#if !sources.length}
    <p>{t("No network is connected yet.")}</p>
    <p><button onclick={() => store.openAddAccount()}>{t("Add an account…")}</button></p>
  {:else}
    <div class="bar">
      <select bind:value={source} aria-label={t("Network")}>
        {#each sources as s (s.value)}<option value={s.value}>{s.label}</option>{/each}
      </select>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="q" type="search" bind:value={query} oninput={typed} onkeydown={key} placeholder={isDc(src?.net) ? t("Invite link (discord.gg/…)") : isTg(src?.net) ? t("Name, @name or t.me link") : t("Search by name or topic")} autofocus />
    </div>
    {#if src && servers(src.net)}
      <label class="row muted small">{t("Rooms of another server (optional)")}
        <input bind:value={hs} placeholder={t("your own server")} onchange={() => load()} /></label>
      <div class="servers">
        <button class:on={!hs.trim()} onclick={() => { hs = ""; load(); }}>{t("your own server")}</button>
        {#each servers(src.net) ?? [] as m (m.name)}
          <button class:on={hs.trim() === m.name} title={m.about ? t(m.about) : undefined} onclick={() => { hs = m.name; load(); }}>{m.name}</button>
        {/each}
      </div>
    {/if}

    <p class="muted small status">
      {#if isDc(src?.net)}{t("Discord servers can only be joined with an invite.")}
      {:else if isTg(src?.net) && !busy && query.trim().length < 2}{t("Type at least two letters to search Telegram's public groups and channels.")}
      {:else if busy && !rooms.length}{src?.net === "irc" ? t("Asking the server for its channel list…") : t("Searching…")}
      {:else if partial}{t("Still receiving the list: {n} channels so far…", { n: total ?? rooms.length })}
      {:else if total != null}{t("{n} found", { n: total.toLocaleString() })}{#if rooms.length < total}{t(", the busiest {n} shown", { n: rooms.length })}{/if}
      {/if}
    </p>
    {#if error}<p class="error-text">{error}</p>{/if}

    <div class="list" role="listbox" aria-label={t("Channels")}>
      {#if typedName}
        <button class="item" class:sel={!rooms.length} onclick={() => join({ id: typedName, name: typedName, topic: "" })}>
          <b>{t("Join {chat}", { chat: typedName })}</b>
        </button>
      {/if}
      {#each rooms as r, i (r.id + i)}
        <button class="item" class:sel={i === sel} role="option" aria-selected={i === sel} onclick={() => join(r)} onmouseenter={() => (sel = i)} title={r.topic}>
          <span class="name"><b>{r.name}</b>{#if r.name !== r.id}<span class="muted"> {r.id}</span>{/if}</span>
          <span class="count muted">{r.joined ? t("joined") : r.members != null ? t("{n} users", { n: Number(r.members).toLocaleString() }) : ""}</span>
          {#if r.topic}<span class="topic muted">{r.topic}</span>{/if}
        </button>
      {:else}
        {#if !busy && !error && !typedName && !(isDc(src?.net) || (isTg(src?.net) && query.trim().length < 2))}<p class="muted small empty">{t("No channels found.")}</p>{/if}
      {/each}
      {#if next && !partial}
        <button class="more" onclick={() => load(true)} disabled={busy}>{t("More…")}</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .rooms { width: 640px; max-width: 90vw; padding: 10px 14px 14px; display: flex; flex-direction: column; gap: 6px; }
  .bar { display: flex; gap: 6px; }
  .q { flex: 1; }
  .row { display: flex; gap: 8px; align-items: center; }
  .row input { flex: 1; }
  .servers { display: flex; flex-wrap: wrap; gap: 4px; margin: 2px 0 4px; }
  .servers button { font-size: 0.92rem; padding: 1px 8px; border-radius: 10px; }
  .servers button.on { background: var(--select); font-weight: 600; }
  .status { margin: 0; min-height: 1.2em; }
  .list { height: 55vh; overflow-y: auto; border: 1px solid var(--sep); border-radius: 4px; }
  .item { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 0 10px; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 4px 8px; }
  .item.sel { background: var(--select); }
  .name, .topic { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .topic { grid-column: 1 / -1; font-size: 0.92rem; }
  .count { font-size: 0.92rem; white-space: nowrap; }
  .empty { padding: 8px; }
  .more { margin: 6px auto; display: block; }
</style>
