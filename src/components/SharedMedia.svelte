<script lang="ts">
  // Shared media of a chat: photos and videos, files, links, music and voice messages.
  // A photo opens in the viewer; the rest jumps to the message or opens the file.
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { size, stamp } from "../lib/time";
  import type { Found, Media, Message } from "../lib/api";
  import { api, on } from "../lib/api";
  import { fileArrived, picture } from "../lib/media";

  const chat = store.active;
  const tabs: [string, string][] = [["media", t("Photos and videos")], ["files", t("Files")], ["links", t("Links")], ["music", t("Music")], ["voice", t("Voice messages")]];
  let kind = $state("media");
  let items = $state<Message[]>([]);
  let next = $state<string | null>(null);
  let busy = $state(false);

  async function load(more = false) {
    busy = true;
    try {
      const r = await api.act<Found>("shared", chat, { kind, next: more ? next : null });
      items = more ? [...items, ...r.messages] : r.messages;
      next = r.next;
    } catch (e) {
      store.error(String(e));
    } finally {
      busy = false;
    }
  }
  $effect(() => { void kind; load(); });
  // photos and sharp thumbnails start downloading when the list comes; show them as they arrive
  $effect(() => {
    const stop = on<{ id: string; path: string }>("file", ({ id, path }) => {
      for (const m of items) fileArrived(m.media, id, path);
    });
    return () => { stop.then((f) => f()); };
  });

  const thumb = picture;

  function view(m: Message, md: Media) {
    const all = items.flatMap((x) => x.media.filter((y) => ["photo", "video", "gif"].includes(y.kind)).map((y) => ({ media: y, msg: x })));
    store.viewer = { items: all, index: Math.max(0, all.findIndex((x) => x.media === md)) };
  }

  function links(m: Message): string[] {
    return [...new Set(m.html.match(/href="([^"]+)"/g)?.map((h) => h.slice(6, -1).replace(/&amp;/g, "&")) ?? [])];
  }

  function jump(m: Message) {
    store.panel = null;
    store.jumpTo(chat, m.id);
  }
</script>

<div class="shared">
  <nav>{#each tabs as [k, name]}<button class:on={kind === k} onclick={() => (kind = k)}>{name}</button>{/each}</nav>
  <div class="body">
    {#if kind === "media"}
      <div class="grid">
        {#each items as m (m.id)}
          {#each m.media as md}
            <button class="cell" onclick={() => view(m, md)}>
              {#if thumb(md)}<img src={thumb(md)} alt={md.name} />{:else}<span>{md.kind}</span>{/if}
              {#if md.kind === "video"}<span class="play">▶</span>{/if}
            </button>
          {/each}
        {/each}
      </div>
    {:else}
      {#each items as m (m.id)}
        <div class="row">
          <span class="muted">{stamp(m.date, "datum")}</span>
          {#if kind === "links"}
            <span class="what">{#each links(m) as l}<button class="link" onclick={() => openUrl(l)}>{l}</button>{/each}</span>
          {:else}
            <span class="what">{m.media.map((x) => `${x.name || x.kind}${x.size ? ` (${size(x.size)})` : ""}`).join(", ") || m.text}</span>
          {/if}
          <button onclick={() => jump(m)}>{t("Show")}</button>
        </div>
      {/each}
    {/if}
    {#if !busy && !items.length}<p class="muted">{t("Nothing here yet.")}</p>{/if}
    {#if busy}<p class="muted">{t("Loading…")}</p>{/if}
    {#if next && !busy}<button class="more" onclick={() => load(true)}>{t("More")}</button>{/if}
  </div>
</div>

<style>
  .shared { width: 760px; max-width: 92vw; display: flex; flex-direction: column; }
  nav { display: flex; gap: 2px; padding: 6px 8px; border-bottom: 1px solid var(--sep); }
  :global(.mobile) nav { overflow-x: auto; scrollbar-width: none; }
  :global(.mobile) nav button { flex: none; }
  :global(.mobile) .link { min-height: 0; padding: 10px 0; }
  nav button.on { background: var(--select); border-color: var(--accent); }
  .body { max-height: 65vh; overflow-y: auto; padding: 8px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(110px, 1fr)); gap: 4px; }
  .cell { position: relative; aspect-ratio: 1; padding: 0; overflow: hidden; border: 0; background: var(--nickcol); }
  .cell img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .play { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; color: #fff; font-size: 24px; text-shadow: 0 0 5px #000; }
  .row { display: flex; gap: 10px; align-items: center; padding: 4px 0; border-bottom: 1px solid var(--sep); }
  .what { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .link { border: 0; background: none; color: var(--link); padding: 0 6px 0 0; }
  .more { display: block; margin: 8px auto; }
</style>
