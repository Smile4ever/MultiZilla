<script lang="ts">
  // Android: the pinned message on a line of its own under the bar at the top (on a desktop it
  // is part of the chat's header). A tap jumps to it.
  import { store } from "../lib/store.svelte";

  let { chat }: { chat: string } = $props();
  const pinned = $derived(store.pinnedIn(chat));
</script>

{#if pinned}
  <button class="pinned" onclick={() => store.jumpTo(chat, pinned.id)}>📌 <b>{pinned.sender}:</b> {pinned.text || pinned.media[0]?.kind}</button>
{/if}

<style>
  .pinned {
    flex: none; width: 100%; min-height: 40px; padding: 6px 14px; text-align: left; border: 0; border-bottom: 1px solid var(--sep); border-radius: 0;
    background: var(--panel); color: var(--header-lab); font-size: 0.92rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  }
</style>
