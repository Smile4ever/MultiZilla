<script lang="ts">
  // The mini player above the tabs: the voice message or song that plays, with pause,
  // seeking and closing.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  let audio: HTMLAudioElement;
  const p = $derived(store.player!);

  $effect(() => {
    const toggle = () => { if (audio.paused) audio.play(); else audio.pause(); };
    window.addEventListener("mz-play-toggle", toggle);
    return () => window.removeEventListener("mz-play-toggle", toggle);
  });

  // Windows' media controls (and the media keys on the keyboard) show artist and title
  // instead of the window title, and can pause, play and seek.
  $effect(() => {
    const ms = navigator.mediaSession;
    if (!ms || typeof MediaMetadata === "undefined") return;
    ms.metadata = new MediaMetadata({
      title: p.title,
      artist: p.artist ?? "",
      album: p.album ?? "MultiZilla",
      artwork: p.art ? [{ src: p.art }] : [],
    });
    const set = (a: MediaSessionAction, h: MediaSessionActionHandler | null) => { try { ms.setActionHandler(a, h); } catch { /* not supported */ } };
    set("play", () => audio.play());
    set("pause", () => audio.pause());
    set("stop", () => (store.player = null));
    set("seekto", (d) => { if (d.seekTime !== undefined) audio.currentTime = d.seekTime; });
    set("seekbackward", (d) => (audio.currentTime = Math.max(0, audio.currentTime - (d.seekOffset ?? 10))));
    set("seekforward", (d) => (audio.currentTime = audio.currentTime + (d.seekOffset ?? 10)));
    return () => {
      ms.metadata = null;
      for (const a of ["play", "pause", "stop", "seekto", "seekbackward", "seekforward"] as MediaSessionAction[]) set(a, null);
    };
  });
  $effect(() => {
    const ms = navigator.mediaSession;
    if (ms) ms.playbackState = p.playing ? "playing" : "paused";
  });

  const mmss = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
</script>

<div class="player">
  <!-- svelte-ignore a11y_media_has_caption -->
  <audio
    bind:this={audio}
    src={p.src}
    autoplay
    onplay={() => (p.playing = true)}
    onpause={() => (p.playing = false)}
    onended={() => (store.player = null)}
    ontimeupdate={() => (p.pos = audio.currentTime)}
    onloadedmetadata={() => { if (isFinite(audio.duration)) p.dur = audio.duration; }}
  ></audio>
  <button onclick={() => (audio.paused ? audio.play() : audio.pause())}>{p.playing ? "❚❚" : "▶"}</button>
  <span class="title">♫ {p.artist ? `${p.artist} – ` : ""}{p.title}</span>
  <input type="range" min="0" max={p.dur || 1} step="0.1" value={p.pos} oninput={(e) => (audio.currentTime = Number(e.currentTarget.value))} aria-label={t("Position")} />
  <span class="muted">{mmss(p.pos)} / {mmss(p.dur)}</span>
  <button onclick={() => (store.player = null)} aria-label="close">✕</button>
</div>

<style>
  .player { display: flex; gap: 8px; align-items: center; padding: 3px 10px; background: var(--header-bg); border-top: 1px solid var(--sep); }
  .player button { padding: 0 8px; }
  :global(.mobile) .player button { min-width: 44px; border: 0; background: none; }
  input { min-width: 60px; }
  .title { max-width: 30%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  input { flex: 1; }
</style>
