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
  <span class="title">♫ {p.title}</span>
  <input type="range" min="0" max={p.dur || 1} step="0.1" value={p.pos} oninput={(e) => (audio.currentTime = Number(e.currentTarget.value))} aria-label={t("Position")} />
  <span class="muted">{mmss(p.pos)} / {mmss(p.dur)}</span>
  <button onclick={() => (store.player = null)} aria-label="close">✕</button>
</div>

<style>
  .player { display: flex; gap: 8px; align-items: center; padding: 3px 10px; background: var(--header-bg); border-top: 1px solid var(--sep); }
  .player button { padding: 0 8px; }
  .title { max-width: 30%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  input { flex: 1; }
</style>
