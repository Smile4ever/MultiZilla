<script lang="ts">
  // Stories of your contacts and channels (Chat › Stories, /stories), of Telegram and of the
  // plugins that can "stories" (Signal). A click shows them one after the other in the viewer.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { stamp } from "../lib/time";
  import Avatar from "./Avatar.svelte";
  import type { Media, Message } from "../lib/api";

  type Entry = { chat: string; title: string; photo: string | null; unseen: boolean; stories: { id: number; date: number }[] };
  type Story = { id: number; date: number; caption: string; media: { kind: string; path?: string | null; file?: string; width?: number; height?: number; duration?: number } };
  let list = $state<Entry[] | null>(null);
  let opening = $state<string | null>(null);
  Promise.all(store.storyNets().map((net) => store.run<Entry[]>("stories", null, {}, net))).then((all) => (list = all.flatMap((r) => r ?? []).sort((a, b) => Number(b.unseen) - Number(a.unseen))));

  async function show(e: Entry) {
    opening = e.chat;
    const items: { media: Media; msg: Message }[] = [];
    for (const s of e.stories) {
      const r = await store.run<Story>("story", e.chat, { id: s.id });
      if (!r || r.media.kind === "unsupported") continue;
      const media: Media = { kind: r.media.kind, name: "", size: 0, width: r.media.width ?? 0, height: r.media.height ?? 0, duration: Math.round(r.media.duration ?? 0),
        preview: null, path: r.media.path ?? null, file: r.media.file ?? null, mime: r.media.kind === "video" ? "video/mp4" : null, waveform: null };
      const msg = { chat: e.chat, id: String(r.id), date: r.date, sender: e.title, text: r.caption } as Message;
      items.push({ media, msg });
    }
    opening = null;
    if (items.length) {
      store.panel = null;
      store.viewer = { items, index: 0 };
    }
  }
  const src = (p: string | null) => (p ? convertFileSrc(p) : null);
</script>

<div class="stories">
  {#if list === null}<p class="muted">{t("Loading…")}</p>{/if}
  {#each list ?? [] as e (e.chat)}
    <button class="row" class:unseen={e.unseen} onclick={() => show(e)} disabled={opening !== null}>
      <Avatar name={e.title} photo={src(e.photo)} size={36} />
      <span class="name">{e.title}</span>
      <span class="muted">{t("{n} stories", { n: e.stories.length })} · {stamp(Math.max(...e.stories.map((s) => s.date)), "datum")}</span>
      {#if opening === e.chat}<span class="muted">…</span>{/if}
    </button>
  {/each}
  {#if list && !list.length}<p class="muted">{t("No stories right now.")}</p>{/if}
</div>

<style>
  .stories { width: 460px; max-width: 90vw; max-height: 60vh; overflow-y: auto; padding: 6px; }
  .row { display: flex; gap: 10px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 6px; }
  .row:hover { background: var(--strip); }
  .row.unseen :global(.avatar) { box-shadow: 0 0 0 2px var(--accent); }
  .name { flex: 1; font-weight: 600; }
</style>
