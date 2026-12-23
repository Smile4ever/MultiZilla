<script lang="ts">
  // Searching: in all your chats at once (Ctrl+Shift+F, /search), or in the whole history
  // of one chat (Ctrl+F). A click on a result jumps to the message.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { stamp } from "../lib/time";
  import type { Found, Message, NetId } from "../lib/api";
  import { api, netOfKey } from "../lib/api";

  let q = $state("");
  let results = $state<Message[]>([]);
  let next = $state<Record<NetId, string | null>>({ tg: null, dc: null, irc: null });
  let busy = $state(false);
  let searched = $state(false);
  let field: HTMLInputElement;
  const scope = store.searchIn;

  $effect(() => {
    queueMicrotask(() => field?.focus());
    const start = (e: Event) => { q = String((e as CustomEvent).detail ?? ""); if (q) find(); };
    window.addEventListener("mz-search", start);
    return () => window.removeEventListener("mz-search", start);
  });

  async function find(more = false) {
    if (!q.trim()) return;
    busy = true;
    searched = true;
    if (!more) results = [];
    // all chats: Telegram, Discord and the plugins that can search (plugin.json "can")
    const plugins = store.plugins.filter((p) => p.can?.includes("search")).map((p) => p.id);
    const nets: NetId[] = scope ? [netOfKey(scope)] : [...store.tgNets(), ...store.dcNets(), ...plugins].filter((n) => store.ready[n]);
    for (const n of nets) {
      if (more && !next[n]) continue;
      try {
        const r = await api.act<Found>("search", scope, { query: q.trim(), next: more ? next[n] : null }, n);
        results = [...results, ...r.messages].sort((a, b) => b.date - a.date);
        next[n] = r.next;
      } catch (e) {
        store.error(String(e));
      }
    }
    busy = false;
  }

  function open(m: Message) {
    store.panel = null;
    store.jumpTo(m.chat, m.id);
  }

  function mark(text: string): string {
    const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
    const words = q.trim().split(/\s+/).filter(Boolean).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
    if (!words.length) return esc(text);
    return esc(text).replace(new RegExp(`(${words.join("|")})`, "gi"), "<mark>$1</mark>");
  }
</script>

<div class="search">
  <form onsubmit={(e) => { e.preventDefault(); find(); }}>
    <input bind:this={field} bind:value={q} placeholder={scope ? t("Search in {chat}", { chat: store.title(scope) }) : t("Search in all chats")} />
    <button class="primary" disabled={busy}>{t("Search")}</button>
  </form>
  <div class="list">
    {#each results as m (m.chat + m.id)}
      <button class="hit" onclick={() => open(m)}>
        <span class="where">{scope ? "" : `${store.title(m.chat)} · `}<b>{m.sender}</b> <span class="muted">{stamp(m.date, "datum")}</span></span>
        <!-- eslint-disable-next-line svelte/no-at-html-tags -->
        <span class="snip">{@html mark((m.text || m.media[0]?.name || m.media[0]?.kind || "").slice(0, 240))}</span>
      </button>
    {:else}
      {#if searched && !busy}<p class="muted">{t("Nothing found.")}</p>{/if}
    {/each}
    {#if busy}<p class="muted">{t("Searching…")}</p>{/if}
    {#if !busy && Object.values(next).some(Boolean)}<button class="more" onclick={() => find(true)}>{t("More results")}</button>{/if}
  </div>
</div>

<style>
  .search { width: 640px; max-width: 90vw; padding: 10px; display: flex; flex-direction: column; gap: 8px; }
  form { display: flex; gap: 6px; }
  form input { flex: 1; }
  .list { max-height: 60vh; overflow-y: auto; }
  .hit { display: block; width: 100%; text-align: left; border: 0; border-bottom: 1px solid var(--sep); border-radius: 0; background: none; padding: 6px 4px; }
  .hit:hover { background: var(--strip); }
  .where { display: block; font-size: 0.92rem; }
  .snip { display: block; overflow: hidden; text-overflow: ellipsis; }
  .snip :global(mark) { background: var(--hilite); color: inherit; }
  .more { margin: 8px auto; display: block; }
</style>
