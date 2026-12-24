<script lang="ts">
  // MultiZilla's own notification (Preferences › Notifications › MultiZilla's own): a small
  // window in the corner of the screen. A new message of the same burst replaces what it
  // shows. Click: open the chat; ✕ or after a few seconds: gone.
  import { onMount } from "svelte";
  import { invoke, convertFileSrc } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";

  interface Note { chat: string; title: string; body: string; icon: string | null }

  function fromHash(): Note | null {
    try {
      return JSON.parse(decodeURIComponent(location.hash.replace(/^#notify=/, ""))) as Note;
    } catch {
      return null;
    }
  }

  let note = $state<Note | null>(fromHash());
  let timer: ReturnType<typeof setTimeout> | undefined;
  const done = (chat: string | null) => invoke("notify_done", { chat }).catch(() => {});
  function arm() {
    clearTimeout(timer);
    timer = setTimeout(() => done(null), 7000);
  }
  const pic = $derived(note?.icon ? (/^(https?:|data:)/.test(note.icon) ? note.icon : convertFileSrc(note.icon)) : null);

  onMount(() => {
    arm();
    const un = listen<Note>("notify-show", (e) => { note = e.payload; arm(); });
    // that chat was read (here or elsewhere): the note is old news
    const gone = listen<string>("notify-withdraw", (e) => { if (note?.chat === e.payload) done(null); });
    return () => { un.then((f) => f()); gone.then((f) => f()); clearTimeout(timer); };
  });
</script>

{#if note}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div class="note" role="button" tabindex="0" onclick={() => done(note!.chat)} onmouseenter={() => clearTimeout(timer)} onmouseleave={arm}>
    {#if pic}<img src={pic} alt="" />{:else}<div class="letter">{note.title.slice(0, 1)}</div>{/if}
    <div class="text">
      <b>{note.title}</b>
      <span>{note.body}</span>
    </div>
    <button aria-label="close" onclick={(e) => { e.stopPropagation(); done(null); }}>✕</button>
  </div>
{/if}

<style>
  :global(html), :global(body) { background: transparent; }
  .note {
    position: fixed; inset: 0; display: flex; gap: 10px; align-items: flex-start; padding: 10px 12px; cursor: pointer;
    background: var(--panel); color: var(--fg); border: 1px solid var(--sep); border-left: 4px solid var(--accent);
    font: 13px var(--ui-font); overflow: hidden;
  }
  img, .letter { width: 44px; height: 44px; border-radius: 50%; flex: none; object-fit: cover; }
  .letter { display: flex; align-items: center; justify-content: center; background: var(--accent); color: #fff; font-size: 20px; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .text b { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .text span { white-space: pre-line; overflow: hidden; display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; }
  button { border: 0; background: none; padding: 0 4px; color: var(--list-off); }
</style>
