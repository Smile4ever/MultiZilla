<script lang="ts">
  // The topics of a forum group (/topics): each opens in a tab of its own.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  type Topic = { key: string; name: string; unread: number; closed: boolean; pinned: boolean; last: string | null };
  const chat = store.active.split("~")[0];
  let topics = $state<Topic[] | null>(null);
  store.run<Topic[]>("topics", chat).then((r) => (topics = r ?? []));

  function open(tp: Topic) {
    store.threadTitles[tp.key] = `${store.chats[chat]?.title ?? ""} › ${tp.name}`;
    store.panel = null;
    store.addTab(tp.key);
  }
</script>

<div class="topics">
  {#if topics === null}<p class="muted">{t("Loading…")}</p>{/if}
  {#each topics ?? [] as tp (tp.key)}
    <button class="row" onclick={() => open(tp)}>
      <span class="name">{tp.pinned ? "📌 " : ""}{tp.closed ? "🔒 " : "# "}{tp.name}</span>
      <span class="muted last">{tp.last ?? ""}</span>
      {#if tp.unread}<span class="badge">{tp.unread}</span>{/if}
    </button>
  {/each}
  {#if topics && !topics.length}<p class="muted">{t("This group has no topics.")}</p>{/if}
</div>

<style>
  .topics { width: 480px; max-width: 90vw; max-height: 60vh; overflow-y: auto; padding: 6px; }
  .row { display: flex; gap: 8px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 6px; border-bottom: 1px solid var(--sep); }
  .row:hover { background: var(--strip); }
  .name { font-weight: 600; white-space: nowrap; }
  .last { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .badge { background: var(--accent); color: #fff; border-radius: 9px; padding: 0 6px; font-size: 0.85rem; }
</style>
