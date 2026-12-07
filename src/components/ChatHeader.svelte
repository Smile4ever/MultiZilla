<script lang="ts">
  // Above a chat: photo, name, kind and network, the main facts and the pinned message.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";

  let { chat }: { chat: string } = $props();
  const c = $derived(store.chats[chat]);
  const pinned = $derived([...(store.messages[chat] ?? [])].reverse().find((m) => m.pinned));
  const kinds: Record<string, string> = { private: /* i18n */ "private", group: /* i18n */ "group", channel: /* i18n */ "channel", bot: /* i18n */ "bot" };
</script>

{#if c && store.config.show_header !== false}
  <header class="head">
    <Avatar name={c.title} photo={c.photo} size={40} online={c.online} />
    <div class="facts">
      <div class="title">{c.title}</div>
      <div class="line">
        <span class="lab">{t(kinds[c.kind] ?? c.kind)}</span>
        {#if c.username}<span class="val">@{c.username}</span>{/if}
        {#if c.server}<span class="lab">{t("Server")}</span><span class="val">{c.server}</span>{/if}
        <span class="lab">{t("Network")}</span><span class="val">{c.net === "tg" ? "Telegram" : "Discord"}</span>
        {#if c.muted}<span class="val">{t("muted")}</span>{/if}
      </div>
      {#if pinned}
        <div class="line pinned" title={pinned.text}>📌 <b>{pinned.sender}:</b> {pinned.text || pinned.media[0]?.kind}</div>
      {/if}
    </div>
  </header>
{/if}

<style>
  .head { display: flex; gap: 10px; align-items: center; padding: 6px 10px; background: var(--header-bg); border-bottom: 1px solid var(--sep); }
  .facts { min-width: 0; flex: 1; }
  .title { font-weight: 600; font-size: 1.15em; color: var(--header-lab); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line { display: flex; flex-wrap: wrap; gap: 4px; align-items: center; margin-top: 2px; font-size: 12px; }
  .lab { color: var(--header-lab); font-weight: 600; }
  .val { background: var(--header-val); padding: 0 6px; border-radius: 3px; }
  .pinned { color: var(--header-lab); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; display: block; }
</style>
