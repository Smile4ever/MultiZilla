<script lang="ts">
  // The input line: Enter sends, Shift+Enter starts a new line, ↑ edits your last message,
  // Esc cancels a reply or edit. Half-typed messages are kept per tab.
  import { store, HOME } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import { t } from "../lib/i18n.svelte";

  let { chat }: { chat: string } = $props();
  let text = $state("");
  let field: HTMLTextAreaElement;
  let lastTyping = 0;
  let shownFor = "";

  const c = $derived(store.chats[chat]);
  const disabled = $derived(chat === HOME || (c && !c.can_send));

  // a tab keeps its half-typed message
  $effect(() => {
    if (shownFor && shownFor !== chat) store.drafts[shownFor] = text;
    if (shownFor !== chat) {
      shownFor = chat;
      text = store.drafts[chat] ?? "";
      queueMicrotask(() => field?.focus());
    }
  });
  // editing: the text of the message in the field
  $effect(() => {
    if (store.editing) {
      text = store.editing.text;
      field?.focus();
    }
  });

  function help() {
    store.info(t("Commands: /silent text (no notification), //text (a text that starts with /), /close, /help."));
  }

  async function submit() {
    const value = text.trim();
    if (!value || disabled) return;
    if (value === "/help") { help(); text = ""; return; }
    if (value === "/close") { text = ""; store.closeTab(chat); return; }
    text = "";
    store.drafts[chat] = "";
    if (store.editing) {
      const m = store.editing;
      store.editing = null;
      await store.edit(m, value);
    } else {
      await store.send(chat, value);
    }
  }

  function key(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submit();
    } else if (e.key === "Escape") {
      if (store.editing) text = "";
      store.editing = null;
      store.replyTo = null;
    } else if (e.key === "ArrowUp" && !text) {
      const mine = [...(store.messages[chat] ?? [])].reverse().find((m) => m.out && m.kind === "msg");
      if (mine) {
        e.preventDefault();
        store.editing = mine;
      }
    } else if (chat !== HOME && Date.now() - lastTyping > 5000) {
      lastTyping = Date.now();
      api.typing(chat).catch(() => {});
    }
  }
</script>

<div class="input">
  {#if store.replyTo || store.editing}
    <div class="context">
      {#if store.editing}✎ {t("Editing")}{:else}↳ {t("Reply to {name}", { name: store.replyTo?.sender ?? "" })}: {store.replyTo?.text.slice(0, 80)}{/if}
      <button onclick={() => { store.replyTo = null; if (store.editing) text = ""; store.editing = null; }}>✕</button>
    </div>
  {/if}
  <div class="line">
    <textarea
      bind:this={field}
      bind:value={text}
      onkeydown={key}
      rows="1"
      {disabled}
      spellcheck={store.config.spell_check !== false}
      placeholder={disabled ? "" : t("Type a message")}
    ></textarea>
  </div>
</div>

<style>
  .input { border-top: 1px solid var(--sep); background: var(--panel); padding: 4px 6px; }
  .context { display: flex; justify-content: space-between; align-items: center; font-size: 12px; color: var(--info); padding: 0 2px 3px; }
  .context button { padding: 0 6px; }
  .line { display: flex; }
  textarea { flex: 1; resize: none; min-height: 30px; max-height: 140px; font: var(--font-size) var(--chat-font); field-sizing: content; }
</style>
