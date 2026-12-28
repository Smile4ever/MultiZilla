<script lang="ts">
  // The viewer: a photo, video, GIF, sticker or PDF over the whole window. ← and →
  // (or ◀ ▶) browse all photos and videos of the chat, Esc closes. A Telegram video plays
  // while it is still downloading (the local stream); a photo shows its progress.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { save } from "@tauri-apps/plugin-dialog";
  import { api, isTgFile, openPath, type Media } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { size, stamp } from "../lib/time";
  import { enginePlaysMedia, picture, saveOptions } from "../lib/media";

  const v = $derived(store.viewer!);
  const item = $derived(v.items[v.index]);
  const md = $derived(item.media);
  let loading = $state(false);

  // photos: the full file (download if needed); videos too when they don't stream (a plugin's)
  $effect(() => {
    const m = md;
    if (m.path || !m.file || /^https?:/.test(m.file) || ((m.kind === "video" || m.kind === "gif") && isTgFile(m.file))) return;
    loading = true;
    api.download(m.file, true).then((p) => { if (p) m.path = p; }).catch((e) => store.error(String(e))).finally(() => (loading = false));
  });

  function url(m: Media): string | null {
    if (m.kind === "video" || m.kind === "gif") return m.path && !/^https?:/.test(m.path) ? convertFileSrc(m.path) : store.streamUrl(m);
    const p = m.path ?? m.preview;
    if (!p) return null;
    return /^(https?:|data:)/.test(p) ? p : convertFileSrc(p);
  }

  function go(d: number) {
    const n = v.items.length;
    store.viewer = { items: v.items, index: (v.index + d + n) % n };
  }

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") { e.stopPropagation(); store.closeViewer(); }
    else if (e.key === "ArrowLeft") go(-1);
    else if (e.key === "ArrowRight") go(1);
  }

  // a finger: left and right for the next and previous one, down closes. Not on a video (its
  // controls slide too) and not with two fingers.
  let from: { x: number; y: number } | null = null;
  function touch(e: TouchEvent) {
    const one = e.touches.length === 1 && !(e.target instanceof HTMLVideoElement);
    from = one ? { x: e.touches[0].clientX, y: e.touches[0].clientY } : null;
  }
  function lift(e: TouchEvent) {
    if (!from) return;
    const dx = e.changedTouches[0].clientX - from.x, dy = e.changedTouches[0].clientY - from.y;
    from = null;
    if (Math.abs(dx) > 50 && Math.abs(dx) > 1.5 * Math.abs(dy)) { if (v.items.length > 1) go(dx < 0 ? 1 : -1); }
    else if (dy > 90 && dy > 1.5 * Math.abs(dx)) store.closeViewer();
  }

  async function external() {
    const p = md.path ?? (md.file && !/^https?:/.test(md.file) ? await api.download(md.file, true) : md.file);
    if (!p) return;
    if (/^https?:/.test(p)) openUrl(p);
    else openPath(p);
  }

  async function saveAs() {
    const p = md.path ?? (md.file && !/^https?:/.test(md.file) ? await api.download(md.file, true) : md.file);
    if (!p) return;
    const dst = await save(saveOptions(md, p, `${md.kind}-${item.msg?.id ?? ""}`));
    if (!dst) return;
    try {
      const where = await api.saveFile(p, dst);
      store.flash(t("Saved: {file}", { file: where }));
    } catch (e) {
      store.error(String(e));
    }
  }

  const pct = $derived(md.file && store.progress[md.file] && !md.path ? Math.round((store.progress[md.file].done / Math.max(1, store.progress[md.file].size)) * 100) : null);
</script>

<svelte:window onkeydown={key} />

<div class="viewer" role="dialog" aria-label={t("Viewer")}>
  <div class="bar">
    <span class="who">{item.msg?.sender ?? ""} <span class="muted">{item.msg ? stamp(item.msg.date, "datum") : ""}</span></span>
    <span class="muted">{v.index + 1} / {v.items.length}{md.size ? ` · ${size(md.size)}` : ""}</span>
    <span class="grow"></span>
    <button onclick={external}>{t("External")}</button>
    <button onclick={saveAs}>{t("Save…")}</button>
    <button onclick={() => store.closeViewer()} aria-label="close">✕</button>
  </div>
  <!-- a click beside the photo or video closes the viewer (Escape does the same) -->
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="stage" ontouchstart={touch} ontouchend={lift} ontouchcancel={() => (from = null)} onclick={(e) => { if (e.target === e.currentTarget) store.closeViewer(); }}>
    {#if v.items.length > 1}<button class="nav left" onclick={() => go(-1)}>◀</button>{/if}
    {#key md}
      {#if md.mime === "application/pdf" && md.path}
        <iframe title={md.name} src={url(md)}></iframe>
      {:else if (md.kind === "video" || md.kind === "gif") && !enginePlaysMedia}
        <!-- a web engine without video (Servo): the system's player -->
        <div class="noplay">
          {#if picture(md)}<img src={picture(md)} alt={md.name} />{/if}
          <button onclick={external}>{t("Play in your own player")}</button>
        </div>
      {:else if (md.kind === "video" || md.kind === "gif") && url(md)}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video src={url(md)} controls autoplay loop={md.kind === "gif"} muted={md.kind === "gif"}></video>
      {:else if url(md)}
        <img src={url(md)} alt={md.name} class:blur={!md.path && loading} />
      {:else}
        <p class="muted">{t("Loading…")}</p>
      {/if}
    {/key}
    {#if pct !== null}<div class="progress"><i style:width="{pct}%"></i></div>{/if}
    {#if v.items.length > 1}<button class="nav right" onclick={() => go(1)}>▶</button>{/if}
  </div>
  {#if item.msg?.text}<div class="caption selectable">{item.msg.text}</div>{/if}
</div>

<style>
  .viewer { position: fixed; inset: 0; z-index: 60; background: rgba(10, 10, 12, 0.94); color: #eee; display: flex; flex-direction: column; }
  .bar { display: flex; gap: 8px; align-items: center; padding: 6px 10px; }
  .bar button { background: #2a2c30; color: #eee; border-color: #444; }
  .noplay { display: flex; flex-direction: column; align-items: center; gap: 10px; max-width: 100%; max-height: 100%; }
  .noplay img { max-width: 100%; max-height: calc(100% - 40px); object-fit: contain; }
  .noplay button { background: #2a2c30; color: #eee; border-color: #444; padding: 6px 14px; }
  .grow { flex: 1; }
  .stage { flex: 1; min-height: 0; position: relative; display: flex; align-items: center; justify-content: center; }
  img, video { max-width: calc(100% - 100px); max-height: 100%; object-fit: contain; }
  img.blur { filter: blur(6px); }
  iframe { width: calc(100% - 100px); height: 100%; border: 0; background: #fff; }
  .nav { position: absolute; top: 50%; transform: translateY(-50%); font-size: 22px; background: rgba(40, 40, 44, 0.8); color: #eee; border: 0; padding: 14px 10px; }
  .left { left: 8px; }
  .right { right: 8px; }
  .progress { position: absolute; bottom: 12px; left: 30%; right: 30%; height: 4px; background: #444; border-radius: 2px; overflow: hidden; }
  .progress i { display: block; height: 100%; background: #7fa8ff; }
  /* a touch screen: the picture gets the whole width, a swipe replaces the arrows */
  :global(.mobile) .nav { display: none; }
  :global(.mobile) :is(.stage > img, .stage > video, iframe) { max-width: 100%; }
  :global(.mobile) iframe { width: 100%; }
  :global(.mobile) .who { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  :global(.mobile) .bar button { min-width: 44px; }
  .caption { padding: 8px 16px 14px; text-align: center; max-height: 20vh; overflow-y: auto; }
</style>
