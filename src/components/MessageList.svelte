<script lang="ts">
  // The messages of one tab, as in ChatZilla: a column for the time, one for the name,
  // and the markers === (info), -->| (joined) and |<-- (left). Pointing at a message shows
  // a bar with quick reactions, Reply and a menu with everything else.
  import { tick } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { openPath, openUrl } from "@tauri-apps/plugin-opener";
  import { save } from "@tauri-apps/plugin-dialog";
  import type { Media, Message } from "../lib/api";
  import { api } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { nickColour, size, stamp } from "../lib/time";
  import { menu, type MenuItem } from "../lib/contextmenu.svelte";
  import { emesene, onlyEmoji } from "../lib/emoticons";
  const mediaKinds: Record<string, string> = {
    photo: /* i18n */ "photo", video: /* i18n */ "video", gif: /* i18n */ "gif", sticker: /* i18n */ "sticker",
    voice: /* i18n */ "voice message", audio: /* i18n */ "audio", file: /* i18n */ "file", location: /* i18n */ "location",
  };

  let { chat }: { chat: string } = $props();
  let box: HTMLDivElement;
  let atBottom = true;
  let hover = $state<string | null>(null);
  let pollPick = $state<Record<string, string[]>>({});

  const list = $derived(store.messages[chat] ?? []);
  const showTime = $derived(store.config.show_time !== false);
  const format = $derived(String(store.config.time_format ?? "datum"));
  const collapse = $derived(store.config.collapse_msgs !== false);
  const emo = $derived(store.config.emoticons === "emesene");
  const QUICK = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

  // photos of one album are shown together, in the first message of the album
  const albumHead = $derived.by(() => {
    const head: Record<string, string> = {};
    for (const m of list) if (m.album && !head[m.album]) head[m.album] = m.id;
    return head;
  });
  function albumMedia(m: Message): Media[] {
    if (!m.album) return m.media;
    if (albumHead[m.album] !== m.id) return [];
    return list.filter((x) => x.album === m.album).flatMap((x) => x.media);
  }

  // new messages: stay at the bottom if you were there
  $effect(() => {
    void list.length;
    void chat;
    tick().then(() => { if (atBottom && box && !store.highlight) box.scrollTop = box.scrollHeight; });
  });
  $effect(() => {
    void chat;
    atBottom = true;
  });
  // jumped to a message: scroll it into view
  $effect(() => {
    const id = store.highlight;
    if (!id) return;
    tick().then(() => box?.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "center" }));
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

  async function localPath(md: Media): Promise<string | null> {
    if (md.path) return md.path;
    if (!md.file || /^https?:/.test(md.file)) return md.file;
    store.flash(t("Downloading {name}…", { name: md.name || md.kind }));
    const path = await api.download(md.file, true).catch((e) => { store.error(String(e)); return null; });
    if (path) md.path = path;
    return path;
  }

  async function openMedia(md: Media) {
    if (["photo", "video", "gif", "sticker"].includes(md.kind) || md.mime === "application/pdf") {
      store.openViewer(chat, md);
      return;
    }
    if (md.kind === "voice" || md.kind === "audio") {
      play(md);
      return;
    }
    const path = await localPath(md);
    if (!path) return;
    if (/^https?:/.test(path)) return openUrl(path);
    // a program or script: ask first
    if (await api.isRisky(path)) {
      store.confirm(t("{name} may be a program or script. Open it anyway? Only do this if you trust the sender.", { name: md.name || path }), t("Open"), () => openPath(path), true);
      return;
    }
    await openPath(path);
  }

  async function saveAs(md: Media) {
    const path = await localPath(md);
    if (!path) return;
    const dst = await save({ defaultPath: md.name || `${md.kind}` });
    if (!dst) return;
    try {
      await api.saveFile(path, dst);
      store.flash(t("Saved: {file}", { file: dst }));
    } catch (e) {
      store.error(String(e));
    }
  }

  async function play(md: Media) {
    const key = `${md.file ?? md.path}`;
    if (store.player?.key === key) {
      window.dispatchEvent(new CustomEvent("mz-play-toggle"));
      return;
    }
    const path = await localPath(md);
    if (!path) return;
    const url = /^https?:/.test(path) ? path : convertFileSrc(path);
    store.player = { key, title: md.name || t(mediaKinds[md.kind] ?? md.kind), src: url, playing: true, pos: 0, dur: md.duration };
  }

  async function link(m: Message) {
    const l = await store.run<string>("link", m.chat, { id: m.id });
    if (l) {
      await navigator.clipboard.writeText(l);
      store.flash(t("Link copied: {link}", { link: l }));
    }
  }

  async function comments(m: Message) {
    const key = await store.run<string>("comments", m.chat, { id: m.id });
    if (key) store.threadTitles[key] = `${store.title(m.chat)} › ${t("comments")}`;
    await store.openKey(key);
  }

  function items(m: Message): MenuItem[] {
    const out: MenuItem[] = [
      { text: t("Reply"), run: () => { store.replyTo = m; store.editing = null; } },
      ...QUICK.map((em) => ({ text: `${t("React")} ${em}`, run: () => store.react(m, em) })),
      "-",
      { text: t("Forward…"), run: () => { store.forwarding = [m]; store.panel = "forward"; } },
      { text: t("Copy text"), run: () => navigator.clipboard.writeText(m.text) },
      { text: t("Copy link"), run: () => link(m) },
      { text: m.pinned ? t("Unpin") : t("Pin"), run: () => store.pinMessage(m, !m.pinned) },
    ];
    for (const md of m.media) if (md.kind !== "location") out.push({ text: t("Save {name} as…", { name: md.name || t(mediaKinds[md.kind] ?? md.kind) }), run: () => saveAs(md) });
    if (m.poll && m.poll.options.some((o) => o.chosen) && !m.poll.closed && !m.poll.quiz) out.push({ text: t("Retract vote"), run: () => store.vote(m, []) });
    if (m.poll && m.out && !m.poll.closed) out.push({ text: t("Stop poll"), run: () => store.run("stop_poll", m.chat, { id: m.id }) });
    if (m.sender_id && !m.out) out.push({ text: t("Who is {name}?", { name: m.sender }), run: async () => {
      const r = await store.run<Record<string, unknown>>("whois", m.chat, { user: m.sender_id });
      if (r) { store.whois = r; store.panel = "whois"; }
    } });
    out.push("-");
    if (m.out) out.push({ text: t("Edit"), run: () => { store.editing = m; store.replyTo = null; } });
    if (m.out || store.facts[chat]?.role === "admin" || store.facts[chat]?.role === "owner")
      out.push({ text: t("Delete"), run: () => store.confirm(t("Delete this message for everyone?"), t("Delete"), () => store.remove(m, true), true) });
    return out;
  }

  function context(e: MouseEvent, m: Message) {
    if (m.kind !== "msg") return;
    menu(e, items(m));
  }

  function vote(m: Message, id: string) {
    if (!m.poll || m.poll.closed) return;
    if (!m.poll.multiple) {
      store.vote(m, [id]);
      return;
    }
    const cur = pollPick[m.id] ?? m.poll.options.filter((o) => o.chosen).map((o) => o.id);
    pollPick[m.id] = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
  }

  function button(m: Message, kind: string, data: string, text: string) {
    if (kind === "callback") store.pressButton(m, data);
    else if (kind === "url") store.confirm(t("Open this link? {url}", { url: data }), t("Open"), () => openUrl(data));
    else if (kind === "copy") { navigator.clipboard.writeText(data); store.flash(t("Copied: {text}", { text: data })); }
    else store.flash(text);
  }

  function html(m: Message): string {
    return emo ? emesene(m.html) : m.html;
  }

  function bars(w: number[] | null): number[] {
    if (!w?.length) return Array(40).fill(8);
    const n = 48;
    return Array.from({ length: n }, (_, i) => w[Math.floor((i * w.length) / n)] ?? 0);
  }

  function pct(md: Media): number | null {
    const p = md.file ? store.progress[md.file] : undefined;
    return p && !md.path ? Math.round((p.done / Math.max(1, p.size)) * 100) : null;
  }

  const mmss = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
</script>

<!-- links and spoilers inside the messages are clicked here (delegation); the links
     themselves can be reached with the keyboard -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<div class="messages selectable" style:--time-w={format === "uur" ? "4.2em" : format === "seconden" ? "5.6em" : "7.8em"} bind:this={box} onscroll={scrolled} onclick={click} role="log" aria-live="polite">
  {#if store.loading[chat] && !list.length}
    <div class="note muted">{t("Loading…")}</div>
  {/if}
  {#each list as m, i (m.id)}
    {#if !(m.album && albumHead[m.album] !== m.id && !m.text)}
    {#if store.newFrom[chat] === m.id}
      <div class="newline"><span>{t("new messages")}</span></div>
    {/if}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="row {m.kind}"
      class:mentioned={m.mentioned}
      class:deleted={m.deleted}
      class:flash={store.highlight === m.id}
      class:cont={sameSender(list[i - 1], m)}
      data-id={m.id}
      oncontextmenu={(e) => context(e, m)}
      onmouseenter={() => (hover = m.id)}
      onmouseleave={() => { if (hover === m.id) hover = null; }}
      role="article"
    >
      {#if showTime}
        <button class="time" title={t("Reply")} onclick={() => { if (m.kind === "msg") { store.replyTo = m; store.editing = null; } }}>
          {sameSender(list[i - 1], m) ? "" : stamp(m.date, format)}
        </button>
      {/if}
      <span class="nick" style:color={m.kind === "msg" ? nickColour(m.sender_id, m.sender, m.out) : undefined}>
        {sameSender(list[i - 1], m) ? "" : marker(m)}
      </span>
      <div class="body">
        {#if m.forwarded !== null}<div class="fwd">↪ {t("forwarded")}{m.forwarded ? ` · ${m.forwarded}` : ""}</div>{/if}
        {#if m.reply}
          <button class="reply" onclick={() => store.jumpTo(chat, m.reply!.id)}>↳ <b>{m.reply.sender || "…"}</b> {m.reply.snippet}</button>
        {/if}
        {#if m.kind === "info" || m.kind === "error"}
          <span class:error-text={m.kind === "error"}>{m.text}</span>
        {:else if m.kind === "join" || m.kind === "part"}
          <span>{m.text || m.sender} {m.kind === "join" ? t("joined") : t("left")}</span>
        {:else}
          {@const media = albumMedia(m)}
          {#if media.length}
          <div class="media-row" class:album={media.length > 1}>
          {#each media as md}
            {#if (md.kind === "photo" || md.kind === "sticker" || md.kind === "gif" || md.kind === "video") && src(md)}
              <button class="media" onclick={() => openMedia(md)} title={md.name}>
                <img
                  src={src(md)}
                  alt={md.name}
                  class:sticker={md.kind === "sticker"}
                  style:aspect-ratio={md.width && md.height ? `${md.width} / ${md.height}` : undefined}
                />
                {#if md.kind === "gif" || md.kind === "video"}<span class="play">▶</span>{/if}
                {#if md.duration}<span class="dur">{mmss(md.duration)}</span>{/if}
              </button>
            {:else if md.kind === "voice" || md.kind === "audio"}
              <button class="voice" class:on={store.player?.key === `${md.file ?? md.path}` && store.player?.playing} onclick={() => play(md)}>
                <span class="pp">{store.player?.key === `${md.file ?? md.path}` && store.player?.playing ? "❚❚" : "▶"}</span>
                {#if md.kind === "voice"}
                  <span class="wave">{#each bars(md.waveform) as b}<i style:height="{3 + b * 0.6}px"></i>{/each}</span>
                {:else}
                  <span class="song">♫ {md.name || t("audio")}</span>
                {/if}
                <span class="muted">{mmss(md.duration)}</span>
              </button>
            {:else if md.kind !== "location"}
              <button class="file" onclick={() => openMedia(md)}>
                {md.kind === "video" ? "▶" : md.mime === "application/pdf" ? "📄" : "▤"}
                {md.name || t(mediaKinds[md.kind] ?? md.kind)}{md.size ? ` · ${size(md.size)}` : ""}{md.duration ? ` · ${md.duration}s` : ""}
                {#if pct(md) !== null}<span class="bar"><i style:width="{pct(md)}%"></i></span>{/if}
              </button>
            {/if}
          {/each}
          </div>
          {/if}
          {#if m.poll}
            {@const p = m.poll}
            {@const voted = p.options.some((x) => x.chosen) || p.closed}
            <div class="poll">
              <div class="q">📊 <b>{p.question}</b> <span class="muted small">{p.quiz ? t("quiz") : p.multiple ? t("multiple answers") : ""}{p.anonymous ? "" : ` · ${t("public")}`}{p.closed ? ` · ${t("closed")}` : ""}</span></div>
              {#each p.options as o}
                <button class="opt" class:chosen={o.chosen || pollPick[m.id]?.includes(o.id)} class:correct={voted && o.correct} disabled={p.closed || (!p.multiple && voted)} onclick={() => vote(m, o.id)}>
                  <span class="fill" style:width="{voted ? o.percent : 0}%"></span>
                  <span class="label">{p.multiple ? (o.chosen || pollPick[m.id]?.includes(o.id) ? "☑" : "☐") : o.chosen ? "◉" : "○"} {o.text}</span>
                  {#if voted}<span class="n">{o.percent}% · {o.votes}</span>{/if}
                </button>
              {/each}
              <div class="muted small">{t("{n} votes", { n: p.total })}
                {#if p.multiple && pollPick[m.id] && !p.closed}<button class="vote" onclick={() => { store.vote(m, pollPick[m.id]); delete pollPick[m.id]; }}>{t("vote")}</button>{/if}
              </div>
            </div>
          {/if}
          {#if m.html && !m.poll}<span class="text" class:big={onlyEmoji(m.text) && !m.media.length}>{@html html(m)}</span>{/if}
          {#if m.edited}<span class="small muted"> ({t("edited")})</span>{/if}
          {#if m.deleted}<span class="small muted"> ({t("deleted")})</span>{/if}
          {#if m.scheduled}<span class="small muted"> ⏰ {stamp(m.scheduled, "datum")}</span>{/if}
          {#if m.pinned}<span class="small" title={t("Pinned")}> 📌</span>{/if}
          {#if m.out && m.chat.startsWith("tg:")}<span class="small muted"> {m.read ? "✓✓" : "✓"}</span>{/if}
          {#if m.buttons.length}
            <div class="buttons">
              {#each m.buttons as row}
                <div class="brow">{#each row as b}<button onclick={() => button(m, b.kind, b.data, b.text)}>{b.text}{b.kind === "url" ? " ↗" : ""}</button>{/each}</div>
              {/each}
            </div>
          {/if}
          {#if m.comments !== null}
            <button class="comments" onclick={() => comments(m)}>💬 {m.comments ? t("{n} comments", { n: m.comments }) : t("comments")}</button>
          {/if}
          {#if m.reactions.length}
            <div class="reactions">
              {#each m.reactions as r}
                <button class:mine={r.mine} onclick={() => store.react(m, r.emoji)}>{r.emoji} {r.count}</button>
              {/each}
            </div>
          {/if}
        {/if}
      </div>
      {#if hover === m.id && m.kind === "msg" && !m.deleted}
        <div class="hoverbar">
          {#each QUICK.slice(0, 4) as em}<button title={t("React")} onclick={() => store.react(m, em)}>{em}</button>{/each}
          <button title={t("Reply")} onclick={() => { store.replyTo = m; store.editing = null; }}>↳</button>
          <button title={t("More")} onclick={(e) => menu(e, items(m))}>⋯</button>
        </div>
      {/if}
    </div>
    {/if}
  {/each}
  {#if store.typing[chat]}
    <div class="typing muted">{t("{name} is typing…", { name: store.typing[chat].name })}</div>
  {/if}
</div>

<style>
  .messages {
    flex: 1; min-height: 0; overflow-y: auto; background: var(--bg); color: var(--fg);
    font: var(--font-size) var(--chat-font); padding-bottom: 6px; padding-top: 14px;
  }
  .row { display: grid; grid-template-columns: var(--time-w) 150px 1fr; align-items: start; line-height: 1.45; position: relative; }
  .row:not(:has(.time)) { grid-template-columns: 150px 1fr; }
  .row:hover { background: var(--strip); }
  .row.cont { margin-top: -1px; }
  .time { color: var(--time); padding: 1px 8px; white-space: nowrap; font-size: 0.9em; border: 0; background: none; border-radius: 0; text-align: left; font-family: inherit; overflow: hidden; }
  .time:hover { text-decoration: underline; background: none !important; }
  .nick {
    text-align: right; padding: 1px 8px; background: var(--nickcol); border-right: 1px solid var(--sep);
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; align-self: stretch; font-variant-ligatures: none;
  }
  .body { padding: 1px 8px; min-width: 0; overflow-wrap: anywhere; }
  .row.info .nick, .row.service .nick { color: var(--info); }
  .row.error .nick { color: var(--error); }
  .row.join .nick, .row.join .body { color: var(--join); }
  .row.part .nick, .row.part .body { color: var(--part); }
  .row.service .body { color: var(--info); font-style: italic; }
  .row.mentioned { background: var(--hilite); }
  .row.deleted .body { color: var(--list-off); }
  .row.flash { animation: flash 2.4s ease-out; }
  @keyframes flash { 0%, 40% { background: var(--attention); } 100% { background: transparent; } }
  .reply, .fwd { display: block; color: var(--quote); font-size: 0.92em; border: 0; border-left: 3px solid var(--sep); border-radius: 0; background: none; padding: 0 0 0 6px; margin: 1px 0; text-align: left; }
  .reply:hover { text-decoration: underline; }
  .media-row { display: flex; flex-wrap: wrap; gap: 3px; }
  .media-row.album .media img { max-height: 200px; max-width: 260px; }
  .media { display: block; padding: 0; border: 0; background: none; margin: 3px 0; position: relative; }
  .media img { max-width: min(420px, 100%); max-height: 320px; border-radius: 4px; display: block; background: var(--nickcol); }
  .media img.sticker { max-width: 160px; max-height: 160px; background: none; }
  .play { position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%); color: #fff; font-size: 28px; text-shadow: 0 0 6px #000; }
  .dur { position: absolute; right: 4px; bottom: 4px; color: #fff; background: rgba(0, 0, 0, 0.55); font-size: 11px; padding: 0 4px; border-radius: 3px; }
  .file { display: inline-flex; gap: 6px; align-items: center; margin: 2px 0; font-size: 0.95em; }
  .bar { width: 60px; height: 4px; background: var(--sep); border-radius: 2px; overflow: hidden; }
  .bar i { display: block; height: 100%; background: var(--accent); }
  .voice { display: inline-flex; gap: 8px; align-items: center; margin: 3px 0; padding: 3px 10px; border-radius: 14px; }
  .voice.on { border-color: var(--accent); }
  .pp { width: 1.2em; text-align: center; }
  .wave { display: inline-flex; align-items: center; gap: 1px; height: 24px; }
  .wave i { width: 2px; background: var(--accent); border-radius: 1px; }
  .small { font-size: 0.85em; }
  .text.big { font-size: 2.2em; line-height: 1.2; }
  .text :global(img.emo) { width: 1.35em; height: 1.35em; vertical-align: -0.3em; }
  .text.big :global(img.emo) { width: 1.6em; height: 1.6em; }
  .poll { border: 1px solid var(--sep); border-radius: 6px; padding: 6px 8px; margin: 3px 0; max-width: 460px; }
  .opt { position: relative; display: flex; justify-content: space-between; width: 100%; text-align: left; margin: 3px 0; overflow: hidden; }
  .opt .fill { position: absolute; left: 0; top: 0; bottom: 0; background: var(--select); z-index: 0; }
  .opt .label, .opt .n { position: relative; z-index: 1; }
  .opt.chosen { border-color: var(--accent); }
  .opt.correct { border-color: #2ea043; }
  .opt:disabled { opacity: 1; cursor: default; }
  .vote { margin-left: 8px; padding: 0 8px; }
  .buttons { margin: 3px 0; max-width: 460px; }
  .brow { display: flex; gap: 3px; margin-top: 3px; }
  .brow button { flex: 1; }
  .comments { display: block; margin-top: 3px; border: 0; background: none; color: var(--link); padding: 0; }
  .comments:hover { text-decoration: underline; }
  .reactions { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 2px; }
  .reactions button { padding: 0 6px; border-radius: 10px; font-size: 0.9em; }
  .reactions button.mine { border-color: var(--accent); background: var(--select); }
  .hoverbar { position: absolute; right: 8px; top: -14px; display: flex; gap: 1px; background: var(--panel); border: 1px solid var(--sep); border-radius: 6px; padding: 1px; box-shadow: 0 2px 6px rgba(0, 0, 0, 0.15); z-index: 5; }
  .hoverbar button { border: 0; background: none; padding: 1px 6px; }
  .hoverbar button:hover { background: var(--select) !important; }
  .newline { display: flex; align-items: center; color: var(--activity); font-size: 11px; margin: 4px 0; }
  .newline::before, .newline::after { content: ""; flex: 1; border-top: 1px solid var(--activity); }
  .newline span { padding: 0 8px; }
  .typing, .note { padding: 4px 166px; font-style: italic; }
</style>
