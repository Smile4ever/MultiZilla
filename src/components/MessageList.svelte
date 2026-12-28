<script lang="ts">
  // The messages of one tab, as in ChatZilla: a column for the time, one for the name,
  // and the markers === (info), -->| (joined) and |<-- (left). Pointing at a message shows
  // a bar with quick reactions, Reply and a menu with everything else.
  import { tick } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { save } from "@tauri-apps/plugin-dialog";
  import type { Media, Message, Reaction } from "../lib/api";
  import { api, netName, openPath } from "../lib/api";
  import { enginePlaysMedia, picture, saveOptions } from "../lib/media";
  import { HOME, store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { nickColour, size, stamp } from "../lib/time";
  import { copySelection, ctx, menu, type MenuItem } from "../lib/contextmenu.svelte";
  import { emesene, onlyEmoji } from "../lib/emoticons";
  import { infoLine } from "../lib/infolinks";
  import { errText } from "../lib/actions";
  import { hasMessageLink, linkToCopy } from "../lib/links";
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";
  const mediaKinds: Record<string, string> = {
    photo: /* i18n */ "photo", video: /* i18n */ "video", gif: /* i18n */ "gif", sticker: /* i18n */ "sticker",
    voice: /* i18n */ "voice message", audio: /* i18n */ "audio", file: /* i18n */ "file", location: /* i18n */ "location",
  };

  let { chat }: { chat: string } = $props();
  let box: HTMLDivElement;
  let inner: HTMLDivElement;
  let atBottom = true;
  let hover = $state<string | null>(null);
  let pollPick = $state<Record<string, string[]>>({});

  const list = $derived(store.messages[chat] ?? []);
  const showTime = $derived(store.config.show_time !== false);
  const format = $derived(String(store.config.time_format ?? "datum"));
  const collapse = $derived(store.config.collapse_msgs !== false);
  const emo = $derived((store.config.emoticons ?? "emesene") === "emesene");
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

  // Stay at the bottom if you were there: also when something makes the list taller
  // (photos and avatars that load after opening a tab, a reaction) or the box smaller
  // (the reply bar above the input line).
  const jumping = () => !!store.highlight && list.some((m) => m.id === store.highlight);
  function toBottom() {
    if (box && atBottom && !jumping()) box.scrollTop = box.scrollHeight;
  }
  // The hover bar belongs to the message under the pointer. When a reaction comes or goes the
  // messages shift while the pointer stands still, so no mouseenter/mouseleave follows: look
  // again at what is under the pointer after every change of height and every scroll.
  let pointer: { x: number; y: number } | null = null;
  function rehover() {
    // Android has no pointer that hovers: the quick reactions are in the long-press menu (context)
    if (store.mobile) return;
    if (!pointer || !box) return;
    const row = document.elementFromPoint(pointer.x, pointer.y)?.closest<HTMLElement>(".row[data-id]");
    const id = row && box.contains(row) ? (row.dataset.id ?? null) : null;
    if (id !== hover) hover = id;
  }
  $effect(() => {
    if (!box || !inner) return;
    const ro = new ResizeObserver(() => { toBottom(); rehover(); });
    ro.observe(box);
    ro.observe(inner);
    return () => ro.disconnect();
  });
  // new messages; one you sent yourself always brings you to the bottom
  let lastId = "";
  $effect(() => {
    void chat;
    const last = list[list.length - 1];
    if (last && last.id !== lastId) {
      if (lastId && last.out) atBottom = true;
      lastId = last.id;
    }
    tick().then(toBottom);
  });
  // replying to or reacting on the last message: keep it in view
  function stickIfLast(m: Message) {
    if (list[list.length - 1]?.id === m.id) atBottom = true;
  }
  $effect(() => {
    const r = store.replyTo;
    if (r) stickIfLast(r);
  });
  // pointing at a reaction says who gave it: what the message knows at once, the full list
  // asked once per message and emoji
  let reactedBy = $state<Record<string, string[]>>({});
  const asked = new Set<string>();
  async function reactors(m: Message, r: Reaction) {
    const k = `${m.id}|${r.emoji}|${r.count}`;
    if (asked.has(k) || store.demo || (r.who && r.who.length >= r.count)) return;
    asked.add(k);
    try {
      const res = await api.act<{ names: string[] }>("reactors", chat, { id: m.id, emoji: r.emoji });
      if (res?.names?.length) reactedBy[k] = res.names;
    } catch {
      /* not available here (channels): the tooltip keeps what is known */
    }
  }
  function reactionTip(m: Message, r: Reaction): string {
    let names = reactedBy[`${m.id}|${r.emoji}|${r.count}`] ?? r.who ?? [];
    if (!names.length && r.mine && r.count === 1) names = [t("you")];
    if (!names.length) return t("{n} reactions", { n: r.count });
    const rest = r.count - names.length;
    return rest > 0 ? t("{names} and {n} more", { names: names.join(", "), n: rest }) : names.join(", ");
  }

  function react(m: Message, emoji: string) {
    stickIfLast(m);
    store.react(m, emoji);
  }
  $effect(() => {
    void chat;
    atBottom = true;
  });
  // A tab that just opened (from the list, the friends map, a notification) settles at the
  // bottom: for a moment, every frame, while photos, avatars and fonts still make it taller.
  let settled = false;
  $effect(() => {
    if (settled || !list.length || !box) return;
    settled = true;
    const until = Date.now() + 2000;
    const frame = () => {
      if (!box || !atBottom || Date.now() > until) return;
      toBottom();
      requestAnimationFrame(frame);
    };
    tick().then(() => requestAnimationFrame(frame));
  });
  // jumped to a message: scroll it into view
  $effect(() => {
    const id = store.highlight;
    // only a message of this conversation (a jump elsewhere must not keep this one from the bottom)
    if (!id || !list.some((m) => m.id === id)) return;
    atBottom = false; // stay at the message you jumped to
    tick().then(() => box?.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "center" }));
  });

  // Only you leave the bottom (wheel, scrollbar, keys): a scroll that comes from the list
  // being built (a tab opened from the friends map, photos loading) never does.
  let userScroll = 0;
  let dragging = false; // the scrollbar, held
  const byUser = () => (userScroll = Date.now());
  $effect(() => {
    const up = () => (dragging = false);
    window.addEventListener("pointerup", up);
    return () => window.removeEventListener("pointerup", up);
  });

  async function scrolled() {
    if (!box) return; // a last scroll event of a conversation that just closed
    rehover();
    const bottom = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
    if (bottom) atBottom = true;
    else if (dragging || Date.now() - userScroll < 800) atBottom = false;
    else toBottom();
    // scrolled down to the newest message: the chat is read
    store.setAtBottom(chat, atBottom);
    if (box.scrollTop < 60 && store.more[chat] && !store.loading[chat]) {
      const before = box.scrollHeight;
      await store.loadOlder(chat);
      await tick();
      if (!box) return;
      box.scrollTop = box.scrollHeight - before + box.scrollTop;
    }
  }

  function sameSender(a: Message | undefined, b: Message): boolean {
    return !!a && collapse && a.kind === "msg" && b.kind === "msg" && a.sender_id === b.sender_id &&
      a.sender === b.sender && b.date - a.date < 300;
  }

  /** Who said a line in MultiZilla's tab: the plugin it came from, or MultiZilla itself. */
  function sourceOf(m: Message): { name: string; version: string; title: string; prefix: string } {
    const p = m.source ? store.plugins.find((x) => x.id === m.source) : undefined;
    if (m.source) {
      const name = p?.name ?? netName[m.source] ?? m.source;
      return { name, version: p?.version ?? "", title: t("From the plugin {name}", { name }), prefix: `${name}: ` };
    }
    return { name: "MultiZilla", version: store.version, title: "MultiZilla", prefix: "" };
  }

  /** The line without "IRC: " in front when its label already says so. */
  function withoutPrefix<P extends { text: string }>(parts: P[], prefix: string): P[] {
    if (!prefix || !parts[0]?.text.startsWith(prefix)) return parts;
    return [{ ...parts[0], text: parts[0].text.slice(prefix.length) }, ...parts.slice(1)];
  }

  function marker(m: Message): string {
    return m.kind === "join" ? "-->|" : m.kind === "part" ? "|<--" : m.kind === "msg" ? m.sender : "===";
  }

  // links open in your browser, never inside MultiZilla
  function click(e: MouseEvent) {
    const a = (e.target as Element).closest("a");
    if (a?.href) {
      e.preventDefault();
      openUrl(a.href).catch((e) => store.error(String(e)));
      return;
    }
    const sp = (e.target as Element).closest(".spoiler");
    if (sp) sp.classList.toggle("open");
  }

  const src = picture;
  /** The size a picture takes before it is sharp: from its known width and height, so the
   *  blurry preview (a few dozen pixels) already fills the right box. */
  function boxWidth(md: Media, album: boolean): string | undefined {
    if (!md.width || !md.height || md.kind === "sticker") return undefined;
    const [maxW, maxH] = album ? [260, 200] : [420, 320];
    return `${Math.round(Math.min(md.width, maxW, (maxH * md.width) / md.height))}px`;
  }
  const gifAuto = $derived(store.config.gif_autoplay !== false);
  const wrap = $derived(Number(store.config.wrap_chars ?? 80));
  /** A GIF that is really a video (Telegram's mp4 "animations", Discord's gifv): where it plays from. */
  function gifSrc(md: Media): string | null {
    if (!gifAuto || !md.mime?.startsWith("video/")) return null;
    if (md.path) return /^https?:/.test(md.path) ? md.path : convertFileSrc(md.path);
    return store.streamUrl(md);
  }

  // a video plays in the chat itself after a click (one at a time); ⤢ opens the viewer
  let inline = $state<{ key: string; src: string } | null>(null);
  const mediaKey = (md: Media) => md.file ?? md.path ?? "";
  function playInline(md: Media) {
    if (!enginePlaysMedia) return inPlayer(md);
    const src = md.path && !/^https?:/.test(md.path) ? convertFileSrc(md.path) : store.streamUrl(md);
    if (!src) return openMedia(md);
    inline = { key: mediaKey(md), src };
  }

  async function localPath(md: Media): Promise<string | null> {
    if (md.path) return md.path;
    if (!md.file || /^https?:/.test(md.file)) return md.file;
    store.flash(t("Downloading {name}…", { name: md.name || md.kind }));
    const path = await api.download(md.file, true).catch((e) => { store.error(String(e)); return null; });
    if (path) md.path = path;
    return path;
  }

  /** Video and sound in the system's player, for a web engine that can't play them. */
  async function inPlayer(md: Media) {
    const path = await localPath(md);
    if (!path) return;
    if (/^https?:/.test(path)) return openUrl(path);
    await openPath(path).catch((e) => store.error(t("Couldn't open {name}: {error}", { name: md.name || md.kind, error: String(e) })));
  }

  async function openMedia(md: Media) {
    const media = ["video", "gif", "voice", "audio"].includes(md.kind);
    if (media && !enginePlaysMedia) return inPlayer(md);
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
    const dst = await save(saveOptions(md, path, t(mediaKinds[md.kind] ?? md.kind)));
    if (!dst) return;
    try {
      const where = await api.saveFile(path, dst);
      store.flash(t("Saved: {file}", { file: where }));
    } catch (e) {
      store.error(String(e));
    }
  }

  async function play(md: Media) {
    if (!enginePlaysMedia) return inPlayer(md);
    const key = `${md.file ?? md.path}`;
    if (store.player?.key === key) {
      window.dispatchEvent(new CustomEvent("mz-play-toggle"));
      return;
    }
    const path = await localPath(md);
    if (!path) return;
    const url = /^https?:/.test(path) ? path : convertFileSrc(path);
    const msg = list.find((m) => m.media.includes(md));
    let title = md.track || md.name || t(mediaKinds[md.kind] ?? md.kind);
    let artist = md.artist ?? "";
    if (md.kind === "voice") artist = msg?.sender ?? "";
    else if (!md.track && !artist) {
      // no tags: "Artist - Title.mp3" as many files are named
      const bare = (md.name || "").replace(/\.[a-z0-9]{2,4}$/i, "");
      const parts = bare.split(/\s+[-–]\s+/);
      if (parts.length >= 2) { artist = parts[0]; title = parts.slice(1).join(" – "); }
      else if (bare) title = bare;
    }
    const art = md.preview ? (/^(data:|https?:)/.test(md.preview) ? md.preview : convertFileSrc(md.preview)) : null;
    store.player = { key, title, artist, album: store.title(chat), art, src: url, playing: true, pos: 0, dur: md.duration };
  }

  async function link(m: Message) {
    const l = await store.run<string>("link", m.chat, { id: m.id });
    if (l) await copyUrl(l);
  }

  async function copyUrl(url: string) {
    try {
      await writeText(url);
      store.flash(t("Link copied: {link}", { link: url }));
    } catch (e) {
      store.error(t("Couldn't copy the link: {error}", { error: errText(e) }));
    }
  }
  /** The link in a message that its menu can copy: see linkToCopy. */
  function urlIn(target: EventTarget | null): string | null {
    const el = target instanceof Element ? target : null;
    const href = (a: Element) => a.getAttribute("href") ?? "";
    const all = [...(el?.closest(".row")?.querySelectorAll(".body a[href]") ?? [])].map(href).filter(Boolean);
    const a = el?.closest("a[href]");
    return linkToCopy(a ? href(a) : null, all);
  }

  async function comments(m: Message) {
    const key = await store.run<string>("comments", m.chat, { id: m.id });
    if (key) store.threadTitles[key] = `${store.title(m.chat)} › ${t("comments")}`;
    await store.openKey(key);
  }

  function items(m: Message, target: EventTarget | null): MenuItem[] {
    const url = urlIn(target);
    const out: MenuItem[] = [
      // the usual three first, as in other chat apps: reply, edit (your own), forward
      { text: t("Reply"), run: () => store.replyWith(m) },
      ...(m.out ? [{ text: t("Edit"), run: () => { store.editing = m; store.replyTo = null; } }] : []),
      { text: t("Forward…"), run: () => { store.forwarding = [m]; store.panel = "forward"; } },
      "-",
      { text: t("Copy text"), run: () => navigator.clipboard.writeText(m.text) },
      ...(url ? [{ text: t("Copy link"), run: () => void copyUrl(url) }] : []),
      ...(hasMessageLink(m.chat, (n, what) => store.pluginCan(n, what)) ? [{ text: t("Copy message link"), run: () => void link(m) }] : []),
      { text: m.pinned ? t("Unpin") : t("Pin"), run: () => store.pinMessage(m, !m.pinned) },
    ];
    for (const md of m.media) if (md.kind !== "location") out.push({ text: t("Save {name} as…", { name: md.name || t(mediaKinds[md.kind] ?? md.kind) }), run: () => saveAs(md) });
    if (m.poll && m.poll.options.some((o) => o.chosen) && !m.poll.closed && !m.poll.quiz) out.push({ text: t("Retract vote"), run: () => store.vote(m, []) });
    if (m.poll && m.out && !m.poll.closed) out.push({ text: t("Stop poll"), run: () => store.run("stop_poll", m.chat, { id: m.id }) });
    if (m.sender_id && !m.out) out.push({ text: t("Who is {name}?", { name: m.sender }), run: async () => {
      const r = await store.run<Record<string, unknown>>("whois", m.chat, { user: m.sender_id });
      if (r) { store.whois = r; store.panel = "whois"; }
    } }, { text: t("Block {name}…", { name: m.sender }), run: () => store.confirm(t("Block {name}? They can no longer send you messages.", { name: m.sender }), t("Block"), async () => {
      if (await store.done("block", m.chat, { user: m.sender_id, on: true })) store.flash(t("{name} is blocked.", { name: m.sender }));
    }, true) });
    if (m.out || store.facts[chat]?.role === "admin" || store.facts[chat]?.role === "owner")
      out.push("-", { text: t("Delete"), run: () => store.confirm(t("Delete this message for everyone?"), t("Delete"), () => store.remove(m, true), true) });
    return out;
  }

  function context(e: MouseEvent, m: Message) {
    if (m.kind !== "msg") return;
    // selected text first: "Copy", then the message's own menu (as in the Python version)
    if (!store.mobile) return menu(e, [...copySelection(), ...items(m, e.target)]);
    // Android: the message stays marked while its menu is open
    held = m.id;
    menu(e, items(m, e.target), m.deleted ? [] : QUICK.slice(0, 6).map((em) => ({ text: em, run: () => react(m, em) })));
  }
  let held = $state<string | null>(null);
  $effect(() => { if (!ctx.open) held = null; });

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
<!-- focusable, so the keyboard can scroll it (F6 brings you here) -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="messages selectable" style:--wrap={wrap > 0 ? `${wrap}ch` : "none"} style:--time-w={format === "uur" ? "4.2em" : format === "seconden" ? "5.6em" : "7.8em"} bind:this={box} onscroll={scrolled} onmousemove={(e) => (pointer = { x: e.clientX, y: e.clientY })} onmouseleave={() => { pointer = null; hover = null; }} onwheel={byUser} onpointerdown={() => { dragging = true; byUser(); }} onkeydown={byUser} onclick={click} role="log" aria-live="polite" tabindex="0">
  <div bind:this={inner}>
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
      class:held={held === m.id}
      oncontextmenu={(e) => context(e, m)}
      onmouseenter={() => { if (!store.mobile) hover = m.id; }}
      onmouseleave={() => { if (hover === m.id && !store.mobile) hover = null; }}
      role="article"
    >
      {#if showTime}
        <button class="time" title={t("Reply")} onclick={() => { if (m.kind === "msg") store.replyWith(m); }}>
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
        {#if m.links}
          <span>{#each m.links as part}{#if part.url}<a href={part.url}>{part.text}</a>{:else if part.key}<button class="chan" title={t("Open {chat}", { chat: part.text })} onclick={() => store.addTab(part.key!)}>{part.text}</button>{:else}{part.text}{/if}{/each}</span>
        {:else if m.kind === "info" || m.kind === "error"}
          {@const line = infoLine(m.text, netName)}
          {@const src = chat === HOME ? sourceOf(m) : null}
          <!-- MultiZilla's tab: who said it, MultiZilla or a plugin, with its version -->
          {#if src}<span class="src" class:plugin={!!m.source} title={src.title}>{src.name}{#if src.version}<small>{src.version}</small>{/if}</span>{/if}
          <!-- channels in lines from IRC and Matrix: a click joins (or opens) them -->
          <span class:error-text={m.kind === "error"}>{#each withoutPrefix(line.parts, src?.prefix ?? "") as part}{#if part.channel && line.net}<button class="chan" title={t("Join {chat}", { chat: part.channel })} onclick={() => store.joinFromInfo(line.net!, line.server, part.channel!)}>{part.text}</button>{:else}{part.text}{/if}{/each}</span>
        {:else if m.kind === "join" || m.kind === "part"}
          <span>{m.text || m.sender} {m.kind === "join" ? t("joined") : t("left")}</span>
        {:else}
          {@const media = albumMedia(m)}
          {#if media.length}
          <div class="media-row" class:album={media.length > 1}>
          {#each media as md}
            {#if md.kind === "video" && inline && inline.key === mediaKey(md)}
              <div class="media playing">
                <!-- svelte-ignore a11y_media_has_caption -->
                <video
                  src={inline.src}
                  poster={src(md) ?? undefined}
                  controls
                  autoplay
                  playsinline
                  style:aspect-ratio={md.width && md.height ? `${md.width} / ${md.height}` : undefined}
                  style:width={boxWidth(md, media.length > 1)}
                ></video>
                <button class="expand" title={t("Open in the viewer")} aria-label={t("Open in the viewer")} onclick={() => { inline = null; openMedia(md); }}>⤢</button>
              </div>
            {:else if md.kind === "gif" && gifSrc(md)}
              <!-- GIFs play by themselves, silent and in a loop, as in Telegram -->
              <button class="media" onclick={() => openMedia(md)} title={md.name}>
                <video
                  src={gifSrc(md)}
                  poster={src(md) ?? undefined}
                  autoplay
                  loop
                  muted
                  playsinline
                  disablepictureinpicture
                  style:aspect-ratio={md.width && md.height ? `${md.width} / ${md.height}` : undefined}
                  style:width={boxWidth(md, media.length > 1)}
                ></video>
                <span class="dur">GIF</span>
              </button>
            {:else if (md.kind === "photo" || md.kind === "sticker" || md.kind === "gif" || md.kind === "video") && src(md)}
              <button class="media" onclick={() => (md.kind === "video" ? playInline(md) : openMedia(md))} title={md.name}>
                <img
                  src={src(md)}
                  alt={md.name}
                  class:sticker={md.kind === "sticker"}
                  style:aspect-ratio={md.width && md.height ? `${md.width} / ${md.height}` : undefined}
                  style:width={boxWidth(md, media.length > 1)}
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
              <button class="file" onclick={() => (md.kind === "video" ? playInline(md) : openMedia(md))}>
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
          <!-- markers after the text are drawn by CSS (data-mark): they show, but selecting
               and copying a message gives its text only -->
          {#if m.edited}<span class="small muted mark" data-mark={` (${t("edited")})`}></span>{/if}
          {#if m.deleted}<span class="small muted mark" data-mark={` (${t("deleted")})`}></span>{/if}
          {#if m.scheduled}<span class="small muted mark" data-mark={` ⏰ ${stamp(m.scheduled, "datum")}`}></span>{/if}
          {#if m.pinned}<span class="small mark" title={t("Pinned")} data-mark=" 📌"></span>{/if}
          {#if m.out && m.chat.startsWith("tg:")}<span class="small muted mark" data-mark={m.read ? " ✓✓" : " ✓"}></span>{/if}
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
                <button class:mine={r.mine} onclick={() => react(m, r.emoji)} onmouseenter={() => reactors(m, r)} title={reactionTip(m, r)}>{r.emoji} {r.count}</button>
              {/each}
            </div>
          {/if}
        {/if}
      </div>
      {#if hover === m.id && m.kind === "msg" && !m.deleted}
        <div class="hoverbar">
          {#each QUICK.slice(0, 4) as em}<button title={t("React")} onclick={() => react(m, em)}>{em}</button>{/each}
          <button title={t("Reply")} onclick={() => store.replyWith(m)}>↳</button>
          <button title={t("More")} onclick={(e) => menu(e, items(m, e.target))}>⋯</button>
        </div>
      {/if}
    </div>
    {/if}
  {/each}
  {#if store.typing[chat]}
    <div class="typing muted">{t("{name} is typing…", { name: store.typing[chat].name })}</div>
  {/if}
  </div>
</div>

<style>
  .chan { border: 0; background: none; padding: 0; color: var(--link, var(--accent)); text-decoration: underline; cursor: pointer; font: inherit; }
  .messages {
    flex: 1; min-height: 0; overflow-y: auto; background: var(--bg); color: var(--fg);
    font: var(--font-size) var(--chat-font); padding-bottom: 6px; padding-top: 14px;
  }
  .messages:focus { outline: none; }
  .messages:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .row { display: grid; grid-template-columns: var(--time-w) 150px 1fr; align-items: start; line-height: 1.45; position: relative; }
  .row:not(:has(.time)) { grid-template-columns: 150px 1fr; }
  /* only with a pointer that hovers: a touch screen keeps the last row you tapped "hovered" */
  @media (hover: hover) { .row:hover { background: var(--strip); } }
  .row.cont { margin-top: -1px; }
  .time { color: var(--time); padding: 1px 8px; white-space: nowrap; font-size: 0.9em; border: 0; background: none; border-radius: 0; text-align: left; font-family: inherit; overflow: hidden; }
  .time:hover { text-decoration: underline; background: none !important; }
  .nick {
    text-align: right; padding: 1px 8px; background: var(--nickcol); border-right: 1px solid var(--sep);
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; align-self: stretch; font-variant-ligatures: none;
  }
  /* lines no longer than ~80 characters (Preferences), so your eyes don't travel too far */
  .body { padding: 1px 8px; min-width: 0; overflow-wrap: anywhere; max-width: var(--wrap, none); }
  .row.info .nick, .row.service .nick { color: var(--info); }
  .row.error .nick { color: var(--error); }
  .row.join .nick, .row.join .body { color: var(--join); }
  .row.part .nick, .row.part .body { color: var(--part); }
  .row.service .body { color: var(--info); font-style: italic; }
  .row.mentioned { background: var(--hilite); }
  /* a phone: name and time on a line of their own, the message below over the whole width
     (three columns left the text a strip of a third of the screen); a tablet too, where the
     chat list stands beside it */
  @media (max-width: 700px), (max-width: 1000px) and (pointer: coarse) {
    .row, .row:not(:has(.time)) { grid-template-columns: auto minmax(0, 1fr); padding: 0 2px; }
    .row:not(:has(.time)) .nick { grid-column: 1 / -1; }
    .nick { grid-row: 1; grid-column: 1; text-align: left; background: none; border-right: 0; padding: 4px 6px 0; }
    .time { grid-row: 1; grid-column: 2; padding: 5px 0 0; font-size: 0.8em; }
    .body { grid-column: 1 / -1; padding: 0 6px 2px; }
    .row.cont .nick, .row.cont .time { display: none; }
    .media img, .media video { max-width: 100%; }
  }
  .row.held { background: var(--select); }
  .row.deleted .body { color: var(--list-off); }
  .row.flash { animation: flash 2.4s ease-out; }
  @keyframes flash { 0%, 40% { background: var(--attention); } 100% { background: transparent; } }
  .reply, .fwd { display: block; color: var(--quote); font-size: 0.92em; border: 0; border-left: 3px solid var(--sep); border-radius: 0; background: none; padding: 0 0 0 6px; margin: 1px 0; text-align: left; }
  .reply:hover { text-decoration: underline; }
  .media-row { display: flex; flex-wrap: wrap; gap: 3px; }
  .media-row.album .media img, .media-row.album .media video { max-height: 200px; max-width: 260px; }
  .media { display: block; padding: 0; border: 0; background: none; margin: 3px 0; position: relative; }
  .media img, .media video { max-width: min(420px, 100%); max-height: 320px; border-radius: 4px; display: block; background: var(--nickcol); object-fit: cover; }
  .media img.sticker { max-width: 160px; max-height: 160px; background: none; }
  .media.playing video { object-fit: contain; background: #000; }
  .expand { position: absolute; right: 4px; top: 4px; padding: 0 6px; font-size: 14px; color: #fff; background: rgba(0, 0, 0, 0.55); border: 0; border-radius: 3px; opacity: 0; }
  .media.playing:hover .expand, .expand:focus-visible { opacity: 1; }
  @media (hover: none) { .expand { opacity: 1; } }
  .play { position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%); color: #fff; font-size: 28px; text-shadow: 0 0 6px #000; }
  .dur { position: absolute; right: 4px; bottom: 4px; color: #fff; background: rgba(0, 0, 0, 0.55); font-size: 0.85rem; padding: 0 4px; border-radius: 3px; }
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
  .src {
    display: inline-block; margin-right: 6px; padding: 0 6px; border-radius: 8px; font-size: 0.82em; line-height: 1.5;
    background: var(--strip); color: var(--list-off); border: 1px solid var(--sep); vertical-align: 1px;
  }
  .src.plugin { color: var(--fg); border-color: var(--accent); }
  .src small { margin-left: 4px; font-size: 0.95em; color: var(--list-off); }
  .reactions { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 2px; }
  .reactions button { padding: 0 6px; border-radius: 10px; font-size: 0.9em; }
  .reactions button.mine { border-color: var(--accent); background: var(--select); }
  .hoverbar { position: absolute; right: 8px; top: -14px; display: flex; gap: 1px; background: var(--panel); border: 1px solid var(--sep); border-radius: 6px; padding: 1px; box-shadow: 0 2px 6px rgba(0, 0, 0, 0.15); z-index: 5; }
  .hoverbar button { border: 0; background: none; padding: 1px 6px; }
  .hoverbar button:hover { background: var(--select) !important; }
  .newline { display: flex; align-items: center; color: var(--activity); font-size: 0.85rem; margin: 4px 0; }
  .mark::before { content: attr(data-mark); white-space: pre; }
  .newline::before, .newline::after { content: ""; flex: 1; border-top: 1px solid var(--activity); }
  .newline span { padding: 0 8px; }
  .typing, .note { padding: 4px 166px; font-style: italic; }
  @media (max-width: 700px) { .typing, .note { padding: 4px 8px; } }
  /* Android: what you tap in a message has room for a finger, the lines of text stay together */
  :global(.mobile) .messages button { min-height: 0; }
  :global(.mobile) .messages .time { padding-left: 2px; justify-self: start; }
  :global(.mobile) .messages :is(.opt, .brow button, .voice, .vote) { min-height: 42px; align-items: center; }
  :global(.mobile) .messages .file { min-height: 42px; max-width: 100%; text-align: left; overflow-wrap: anywhere; }
  :global(.mobile) .messages .comments { min-height: 36px; }
  :global(.mobile) .messages .reply { padding: 4px 0 4px 8px; }
  :global(.mobile) .messages .reactions { gap: 6px; margin: 4px 0; }
  :global(.mobile) .messages .reactions button { min-height: 32px; padding: 0 10px; border-radius: 16px; }
  :global(.mobile) .messages .expand { min-width: 40px; min-height: 40px; }
</style>
