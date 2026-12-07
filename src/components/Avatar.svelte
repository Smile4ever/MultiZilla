<script lang="ts">
  // A profile photo, or as in Telegram the initials on a colour.
  import { convertFileSrc } from "@tauri-apps/api/core";

  let { name, photo = null, size = 28, online = false }: { name: string; photo?: string | null; size?: number; online?: boolean } = $props();

  const src = $derived(!photo ? null : /^(https?:|data:)/.test(photo) ? photo : convertFileSrc(photo));
  const initials = $derived(
    name.split(/[\s›#]+/).filter(Boolean).slice(0, 2).map((w) => [...w][0]?.toUpperCase() ?? "").join("") || "?",
  );
  const colour = $derived(`var(--p${[...name].reduce((a, c) => a + c.charCodeAt(0), 0) % 9})`);
  let broken = $state(false);
</script>

<span class="avatar" style:width="{size}px" style:height="{size}px" style:font-size="{size * 0.4}px">
  {#if src && !broken}
    <img {src} alt="" onerror={() => (broken = true)} />
  {:else}
    <span class="initials" style:background={colour}>{initials}</span>
  {/if}
  {#if online}<span class="online"></span>{/if}
</span>

<style>
  .avatar { position: relative; display: inline-block; flex: none; }
  img, .initials { width: 100%; height: 100%; border-radius: 50%; object-fit: cover; display: block; }
  .initials { color: #fff; display: flex; align-items: center; justify-content: center; font-weight: 600; }
  .online {
    position: absolute; right: -1px; bottom: -1px; width: 30%; height: 30%;
    background: #2ea043; border: 2px solid var(--list-bg); border-radius: 50%;
  }
</style>
