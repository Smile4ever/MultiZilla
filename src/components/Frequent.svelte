<script lang="ts">
  // The chats you use most, at the top of MultiZilla's own tab: a click opens one. What
  // counts and how it fades: lib/frequent.ts.
  import { netName, type Chat } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { label, t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";
  import { menu } from "../lib/contextmenu.svelte";

  const list = $derived(store.frequentChats(12));
  const several = $derived(new Set(list.map((c) => c.net)).size > 1);

  function context(e: MouseEvent, c: Chat) {
    menu(e, [
      { text: label("&Open chat…").replace("…", ""), run: () => store.addTab(c.key) },
      { text: t("Remove from frequent chats"), run: () => store.forgetUsage(c.key) },
      "-",
      { text: t("Hide frequent chats"), run: () => store.setConfig({ home_frequent: false }) },
    ]);
  }
</script>

{#if list.length}
  <section class="frequent" aria-label={t("Frequent chats")}>
    <div class="heading">{t("Frequent chats")}</div>
    <div class="grid">
      {#each list as c (c.key)}
        <button class="card" class:unread={c.unread > 0 && !c.muted} title={c.title} onclick={() => store.addTab(c.key)} oncontextmenu={(e) => context(e, c)}>
          <Avatar name={c.title} photo={c.photo} online={c.online} size={32} />
          <span class="name">
            <span class="title">{c.title}</span>
            <span class="last">{several ? `${netName[c.net] ?? c.net}${c.last_text ? " · " : ""}` : ""}{c.last_text}</span>
          </span>
          {#if c.unread > 0}<span class="badge" class:mention={c.mentions > 0} class:quiet={c.muted}>{c.unread}</span>{/if}
        </button>
      {/each}
    </div>
  </section>
{/if}

<style>
  .frequent { flex: none; padding: 6px 12px 8px; border-bottom: 1px solid var(--sep); background: var(--bg); max-height: 40%; overflow-y: auto; }
  .heading { font-weight: 600; font-size: 0.92rem; color: var(--info); margin-bottom: 4px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 4px; }
  .card {
    display: flex; align-items: center; gap: 8px; min-width: 0; text-align: left;
    border: 1px solid var(--sep); border-radius: 6px; background: var(--list-bg); color: var(--list-fg); padding: 5px 8px; font-size: var(--font-size);
  }
  .card:hover { background: var(--strip); }
  .card:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .name { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .title, .last { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .last { color: var(--list-off); font-size: 0.85em; line-height: 1.25; min-height: 1.25em; }
  .unread .title { font-weight: 600; }
  .badge { background: var(--accent); color: #fff; border-radius: 9px; padding: 0 6px; font-size: 0.85rem; }
  .badge.mention { background: var(--activity); }
  .badge.quiet { background: var(--list-off); }
</style>
