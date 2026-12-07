<script lang="ts">
  // The messages of one tab, as in ChatZilla: a column for the time, one for the name,
  // and the markers === (info), -->| (joined) and |<-- (left).
  import { tick } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { openPath, openUrl } from "@tauri-apps/plugin-opener";
  import type { Media, Message } from "../lib/api";
  import { api } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { nickColour, size, stamp } from "../lib/time";
  import { menu, type MenuItem } from "../lib/contextmenu.svelte";
  const mediaKinds: Record<string, string> = {
    photo: /* i18n */ "photo", video: /* i18n */ "video", gif: /* i18n */ "gif", sticker: /* i18n */ "sticker",
    voice: /* i18n */ "voice message", audio: /* i18n */ "audio", file: /* i18n */ "file", location: /* i18n */ "location",
  };

  let { chat }: { chat: string } = $props();
  let box: HTMLDivElement;
  let atBottom = true;

  const list = $derived(store.messages[chat] ?? []);
  const showTime = $derived(store.config.show_time !== false);
  const format = $derived(String(store.config.time_format ?? "datum"));
  const collapse = $derived(store.config.collapse_msgs !== false);
  const QUICK = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

  // new messages: stay at the bottom if you were there
  $effect(() => {
    void list.length;
    void chat;
    tick().then(() => { if (atBottom && box) box.scrollTop = box.scrollHeight; });
  });
  $effect(() => {
    void chat;
    atBottom = true;
  });

  async function scrolled() {
    atBottom = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
    if (box.scrollTop < 60 && store.more[chat] && !store.loading[chat]) {
      const before = box.scrollHeight;
      await store.loadOlder(chat);
      await tick();
      box.scrollTop = box.scrollHeight - before + box.scrollTop;
    }
  }

  function sameSender(a: Message | undefined, b: Message): boolean {
    return !!a && collapse && a.kind === "msg" && b.kind === "msg" && a.sender_id === b.sender_id &&
      a.sender === b.sender && b.date - a.date < 300;
  }

  function marker(m: Message): string {
    return m.kind === "join" ? "-->|" : m.kind === "part" ? "|<--" : m.kind === "msg" ? m.sender : "===";
  }

  // links open in your browser, never inside MultiZilla
  function click(e: MouseEvent) {
    const a = (e.target as Element).closest("a");
    if (a?.href) {
      e.preventDefault();
      openUrl(a.href).catch(() => {});
      return;
    }
    const sp = (e.target as Element).closest(".spoiler");
    if (sp) sp.classList.toggle("open");
  }

  function src(md: Media): string | null {
    const p = md.path ?? md.preview;
    if (!p) return null;
    return /^(https?:|data:)/.test(p) ? p : convertFileSrc(p);
  }

  async function openMedia(md: Media) {
    let path = md.path;
    if (!path && md.file && !/^https?:/.test(md.file)) {
      store.flash(t("Downloading {name}…", { name: md.name || md.kind }));
      path = await api.download(md.file, true).catch((e) => { store.error(String(e)); return null; });
      if (path) md.path = path;
    }
    if (!path) return;
    if (/^https?:/.test(path)) await openUrl(path);
    else await openPath(path);
  }

  function context(e: MouseEvent, m: Message) {
    if (m.kind !== "msg") return;
    const items: MenuItem[] = [
      { text: t("Reply"), run: () => { store.replyTo = m; store.editing = null; } },
      ...QUICK.map((em) => ({ text: `${t("React")} ${em}`, run: () => store.react(m, em) })),
      "-",
      { text: t("Copy text"), run: () => navigator.clipboard.writeText(m.text) },
      { text: m.pinned ? t("Unpin") : t("Pin"), run: () => store.pinMessage(m, !m.pinned) },
    ];
    if (m.out) {
      items.push({ text: t("Edit"), run: () => { store.editing = m; store.replyTo = null; } });
      items.push({ text: t("Delete"), run: () => store.remove(m, true) });
    }
    menu(e, items);
  }
</script>

<!-- links and spoilers inside the messages are clicked here (delegation); the links
     themselves can be reached with the keyboard -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<div class="messages selectable" bind:this={box} onscroll={scrolled} onclick={click} role="log" aria-live="polite">
  {#if store.loading[chat] && !list.length}
    <div class="note muted">{t("Loading…")}</div>
  {/if}
  {#each list as m, i (m.id)}
    {#if store.newFrom[chat] === m.id}
      <div class="newline"><span>{t("new messages")}</span></div>
    {/if}
    <div
      class="row {m.kind}"
      class:mentioned={m.mentioned}
      class:deleted={m.deleted}
      class:cont={sameSender(list[i - 1], m)}
      oncontextmenu={(e) => context(e, m)}
      role="article"
    >
      {#if showTime}<span class="time">{sameSender(list[i - 1], m) ? "" : stamp(m.date, format)}</span>{/if}
      <span class="nick" style:color={m.kind === "msg" ? nickColour(m.sender_id, m.sender, m.out) : undefined}>
        {sameSender(list[i - 1], m) ? "" : marker(m)}
      </span>
      <div class="body">
        {#if m.forwarded !== null}<div class="fwd">↪ {t("forwarded")}{m.forwarded ? ` · ${m.forwarded}` : ""}</div>{/if}
        {#if m.reply}
          <div class="reply">↳ <b>{m.reply.sender || "…"}</b> {m.reply.snippet}</div>
        {/if}
        {#if m.kind === "info" || m.kind === "error"}
          <span class:error-text={m.kind === "error"}>{m.text}</span>
        {:else if m.kind === "join" || m.kind === "part"}
          <span>{m.text || m.sender} {m.kind === "join" ? t("joined") : t("left")}</span>
        {:else}
          {#each m.media as md}
            {#if (md.kind === "photo" || md.kind === "sticker" || md.kind === "gif") && src(md)}
              <button class="media" onclick={() => openMedia(md)} title={md.name}>
                <img
                  src={src(md)}
                  alt={md.name}
                  class:sticker={md.kind === "sticker"}
                  style:aspect-ratio={md.width && md.height ? `${md.width} / ${md.height}` : undefined}
                />
                {#if md.kind === "gif"}<span class="play">▶</span>{/if}
              </button>
            {:else if md.kind !== "location"}
              <button class="file" onclick={() => openMedia(md)}>
                {md.kind === "video" ? "▶" : md.kind === "voice" || md.kind === "audio" ? "♫" : "▤"}
                {md.name || t(mediaKinds[md.kind] ?? md.kind)}{md.size ? ` · ${size(md.size)}` : ""}{md.duration ? ` · ${md.duration}s` : ""}
              </button>
            {/if}
          {/each}
          {#if m.html}<span class="text">{@html m.html}</span>{/if}
          {#if m.edited}<span class="small muted"> ({t("edited")})</span>{/if}
          {#if m.deleted}<span class="small muted"> ({t("deleted")})</span>{/if}
          {#if m.pinned}<span class="small" title={t("Pinned")}> 📌</span>{/if}
          {#if m.out && m.chat.startsWith("tg:")}<span class="small muted"> {m.read ? "✓✓" : "✓"}</span>{/if}
          {#if m.reactions.length}
            <div class="reactions">
              {#each m.reactions as r}
                <button class:mine={r.mine} onclick={() => store.react(m, r.emoji)}>{r.emoji} {r.count}</button>
              {/each}
            </div>
          {/if}
        {/if}
      </div>
    </div>
  {/each}
  {#if store.typing[chat]}
    <div class="typing muted">{t("{name} is typing…", { name: store.typing[chat].name })}</div>
  {/if}
</div>

<style>
  .messages {
    flex: 1; overflow-y: auto; background: var(--bg); color: var(--fg);
    font: var(--font-size) var(--chat-font); padding-bottom: 6px;
  }
  .row { display: grid; grid-template-columns: auto 150px 1fr; align-items: baseline; line-height: 1.45; }
  .row:not(:has(.time)) { grid-template-columns: 150px 1fr; }
  .row.cont { margin-top: -1px; }
  .time { color: var(--time); padding: 1px 8px; white-space: nowrap; font-size: 0.9em; }
  .nick {
    text-align: right; padding: 1px 8px; background: var(--nickcol); border-right: 1px solid var(--sep);
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; align-self: stretch;
  }
  .body { padding: 1px 8px; min-width: 0; overflow-wrap: anywhere; }
  .row.info .nick, .row.service .nick { color: var(--info); }
  .row.error .nick { color: var(--error); }
  .row.join .nick, .row.join .body { color: var(--join); }
  .row.part .nick, .row.part .body { color: var(--part); }
  .row.service .body { color: var(--info); font-style: italic; }
  .row.mentioned { background: var(--hilite); }
  .row.deleted .body { color: var(--list-off); }
  .reply, .fwd { color: var(--quote); font-size: 0.92em; border-left: 3px solid var(--sep); padding-left: 6px; margin: 1px 0; }
  .media { display: block; padding: 0; border: 0; background: none; margin: 3px 0; position: relative; }
  .media img { max-width: min(420px, 100%); max-height: 320px; border-radius: 4px; display: block; background: var(--nickcol); }
  .media img.sticker { max-width: 160px; max-height: 160px; background: none; }
  .play { position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%); color: #fff; font-size: 28px; text-shadow: 0 0 6px #000; }
  .file { display: inline-block; margin: 2px 0; font-size: 0.95em; }
  .small { font-size: 0.85em; }
  .reactions { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 2px; }
  .reactions button { padding: 0 6px; border-radius: 10px; font-size: 0.9em; }
  .reactions button.mine { border-color: var(--accent); background: var(--select); }
  .newline { display: flex; align-items: center; color: var(--activity); font-size: 11px; margin: 4px 0; }
  .newline::before, .newline::after { content: ""; flex: 1; border-top: 1px solid var(--activity); }
  .newline span { padding: 0 8px; }
  .typing, .note { padding: 4px 166px; font-style: italic; }
</style>
