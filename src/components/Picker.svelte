<script lang="ts">
  // Choosing emoji, stickers and GIFs (Ctrl+E, /sticker, /gif). An emoji goes into your
  // message and the panel closes (Shift+click to pick several); a sticker or saved GIF is
  // sent right away. Stickers and GIFs come from the network: Telegram's own, and those of a
  // plugin whose plugin.json can "stickers" / "gifs" ("gif_search": GIFs found by a search).
  import { convertFileSrc } from "@tauri-apps/api/core";
  import groups from "unicode-emoji-json/data-by-group.json";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { isTg, netOfKey } from "../lib/api";
  import { emojiSupported } from "../lib/emojisupport";

  type Sticker = { file: number | string; emoji: string; width: number; height: number; path: string | null };
  type Gif = { file: number | string; width: number; height: number; duration: number; thumb: string | null; preview: string | null };
  const chat = store.active;
  const net = netOfKey(chat);
  const tg = isTg(net);
  const canStickers = tg || store.pluginCan(net, "stickers");
  const canGifs = tg || store.pluginCan(net, "gifs");
  const gifSearch = store.pluginCan(net, "gif_search");
  let gq = $state("");
  let gifTimer: ReturnType<typeof setTimeout> | undefined;
  let tab = $state<"emoji" | "stickers" | "gifs">("emoji");
  let q = $state("");
  let sets = $state<{ id: string; title: string; thumb: string | null }[]>([]);
  let set = $state<string | null>(null);
  let stickers = $state<Sticker[]>([]);
  let gifs = $state<Gif[]>([]);
  let busy = $state(false);

  const groupNames: Record<string, string> = {
    "Smileys & Emotion": /* i18n */ "Smileys and emotions", "People & Body": /* i18n */ "People and body", "Animals & Nature": /* i18n */ "Animals and nature",
    "Food & Drink": /* i18n */ "Food and drink", "Travel & Places": /* i18n */ "Travel and places", Activities: /* i18n */ "Activities",
    Objects: /* i18n */ "Objects", Symbols: /* i18n */ "Symbols", Flags: /* i18n */ "Flags",
  };
  const recent = $derived<string[]>((store.config.recent_emoji as string[]) ?? []);
  const shown = $derived.by(() => {
    const s = q.trim().toLowerCase();
    type G = { name: string; emojis: { emoji: string; name: string }[] };
    // Android: only what its font can draw (no empty boxes, no sequences falling apart); on
    // the desktops everything, as before (Windows shows flags as letters on purpose)
    const all = (groups as unknown as G[]).map((g) => (store.mobile ? { ...g, emojis: g.emojis.filter((e) => emojiSupported(e.emoji)) } : g));
    if (!s) return all.filter((g) => g.name !== "Component" && g.emojis.length);
    return [{ name: t("Found"), emojis: all.flatMap((g) => g.emojis).filter((e) => e.name.includes(s)).slice(0, 200) }];
  });

  async function loadSets() {
    if (sets.length || !canStickers) return;
    busy = true;
    sets = (await store.run<typeof sets>("sticker_sets", chat)) ?? [];
    busy = false;
    if (sets[0]) openSet(sets[0].id);
  }
  async function openSet(id: string) {
    set = id;
    busy = true;
    stickers = (await store.run<Sticker[]>("sticker_set", chat, { id })) ?? [];
    busy = false;
  }
  async function loadGifs(force = false) {
    if ((gifs.length && !force) || !canGifs) return;
    busy = true;
    gifs = (await store.run<Gif[]>("gifs", chat, gifSearch ? { query: gq } : {})) ?? [];
    busy = false;
  }
  function searchGifs() {
    clearTimeout(gifTimer);
    gifTimer = setTimeout(() => loadGifs(true), 400);
  }
  $effect(() => {
    if (tab === "stickers") loadSets();
    if (tab === "gifs") loadGifs();
  });

  function emoji(e: string, ev: MouseEvent) {
    window.dispatchEvent(new CustomEvent("mz-emoji", { detail: e }));
    store.setConfig({ recent_emoji: [e, ...recent.filter((x) => x !== e)].slice(0, 32) });
    if (!ev.shiftKey) store.panel = null;
  }
  const src = (p: string | null) => (p ? (/^(data:|https?:)/.test(p) ? p : convertFileSrc(p)) : "");
</script>

<div class="picker">
  <nav>
    <button class:on={tab === "emoji"} onclick={() => (tab = "emoji")}>☺ {t("Emoji")}</button>
    {#if canStickers}<button class:on={tab === "stickers"} onclick={() => (tab = "stickers")}>{t("Stickers")}</button>{/if}
    {#if canGifs}<button class:on={tab === "gifs"} onclick={() => (tab = "gifs")}>GIF</button>{/if}
    {#if tab === "emoji"}<input placeholder={t("Search emoji")} bind:value={q} />{/if}
    {#if tab === "gifs" && gifSearch}<input placeholder={t("Search GIFs")} bind:value={gq} oninput={searchGifs} />{/if}
  </nav>
  <div class="body">
    {#if tab === "emoji"}
      {#if recent.length && !q}
        <h4>{t("Recently used")}</h4>
        <div class="grid">{#each recent as e}<button class="e" onclick={(ev) => emoji(e, ev)}>{e}</button>{/each}</div>
      {/if}
      {#each shown as g}
        <h4>{groupNames[g.name] ? t(groupNames[g.name]) : g.name}</h4>
        <div class="grid">{#each g.emojis as e}<button class="e" title={e.name} onclick={(ev) => emoji(e.emoji, ev)}>{e.emoji}</button>{/each}</div>
      {/each}
    {:else if tab === "stickers"}
      <div class="sets">{#each sets as s}<button class:on={set === s.id} title={s.title} onclick={() => openSet(s.id)}>{#if s.thumb}<img src={src(s.thumb)} alt={s.title} />{:else}{s.title.slice(0, 2)}{/if}</button>{/each}</div>
      <div class="stk">
        {#each stickers as s}
          <button onclick={() => { store.sendSticker(chat, s); store.panel = null; }} title={s.emoji}>
            {#if s.path}<img src={src(s.path)} alt={s.emoji} />{:else}{s.emoji}{/if}
          </button>
        {/each}
      </div>
    {:else}
      <div class="stk">
        {#each gifs as g}
          <button onclick={() => { store.sendGif(chat, g); store.panel = null; }}>
            {#if g.thumb || g.preview}<img src={src(g.thumb ?? g.preview)} alt="GIF" />{:else}GIF{/if}
          </button>
        {/each}
      </div>
      {#if !busy && !gifs.length}<p class="muted">{gifSearch ? t("No GIFs found.") : t("No saved GIFs. Save GIFs in the Telegram app to see them here.")}</p>{/if}
    {/if}
    {#if busy}<p class="muted">{t("Loading…")}</p>{/if}
  </div>
</div>

<style>
  .picker { width: 520px; max-width: 92vw; display: flex; flex-direction: column; }
  nav { display: flex; gap: 4px; padding: 6px; border-bottom: 1px solid var(--sep); }
  nav input { flex: 1; }
  nav button.on { background: var(--select); border-color: var(--accent); }
  .body { height: 52vh; overflow-y: auto; overflow-x: hidden; padding: 4px 8px 8px; }
  /* a phone: the picker fills the screen (Overlay), its emoji all of what is left */
  @media (max-width: 700px) {
    .picker { min-height: 0; }
    .body { height: auto; flex: 1; min-height: 0; }
  }
  h4 { margin: 8px 0 4px; font-size: 0.92rem; color: var(--info); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(34px, 1fr)); }
  .e { font-size: 22px; padding: 2px; border: 0; background: none; line-height: 1.2; }
  .e:hover { background: var(--select); }
  :global(.mobile) nav { flex-wrap: wrap; }
  :global(.mobile) nav input { min-width: 45%; }
  :global(.mobile) .grid { grid-template-columns: repeat(auto-fill, minmax(46px, 1fr)); }
  :global(.mobile) .e { font-size: 28px; min-height: 46px; padding: 0; }
  :global(.mobile) .sets button { width: 48px; height: 48px; }
  .sets { display: flex; gap: 4px; overflow-x: auto; padding-bottom: 6px; border-bottom: 1px solid var(--sep); margin-bottom: 6px; }
  .sets button { width: 40px; height: 40px; padding: 2px; flex: none; }
  .sets button.on { border-color: var(--accent); background: var(--select); }
  .sets img { width: 100%; height: 100%; object-fit: contain; }
  .stk { display: grid; grid-template-columns: repeat(auto-fill, minmax(90px, 1fr)); gap: 4px; }
  .stk button { aspect-ratio: 1; padding: 2px; border: 0; background: none; }
  .stk button:hover { background: var(--select); }
  .stk img { width: 100%; height: 100%; object-fit: contain; }
</style>
