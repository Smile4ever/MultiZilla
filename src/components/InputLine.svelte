<script lang="ts">
  import { onDestroy } from "svelte";
  // The input line: Enter sends, Shift+Enter starts a new line, ↑ edits your last message,
  // Esc cancels a reply, an edit or a recording, or else empties the line; Tab completes names. Half-typed messages
  // are kept per tab. Buttons: attach files, emoji/stickers/GIFs, record a voice message.
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { store, HOME } from "../lib/store.svelte";
  import { api, type SpellError } from "../lib/api";
  import { t } from "../lib/i18n.svelte";
  import { command } from "../lib/commands";
  import { editItems, menu, type MenuItem } from "../lib/contextmenu.svelte";

  let { chat }: { chat: string } = $props();
  let text = $state("");
  let field = $state<HTMLTextAreaElement>();
  let lastTyping = 0;
  let shownFor = "";

  const c = $derived(store.chats[chat.split("~")[0]]);
  const disabled = $derived(chat === HOME ? false : c ? !c.can_send : false);
  const inChat = $derived(chat !== HOME);

  // ---- spelling with Windows' own spell checker, as in the Python version: red wavy lines
  // drawn by a copy of the text behind the (transparent) field, suggestions in the
  // right-click menu. Without it (other systems) the WebView checks spelling itself.
  const ownSpell = $derived(store.config.spell_check !== false && store.spellAvailable.length > 0);
  let errors = $state<SpellError[]>([]);
  let spellLang = "";
  let mirror = $state<HTMLDivElement>();
  let checkTimer: ReturnType<typeof setTimeout> | undefined;
  const SKIP = /(?:https?:\/\/|www\.)\S+|[@#/][\w.-]+|\S+@\S+\.\S+/g;

  async function check(value: string) {
    if (!ownSpell || !value.trim()) {
      errors = [];
      return;
    }
    try {
      const r = await api.spellCheck(value, store.spellLangs());
      if (text !== value) return;
      // links, @names, #tags, /commands and e-mail addresses are not words
      const skip = [...value.matchAll(SKIP)].map((m) => [m.index ?? 0, (m.index ?? 0) + m[0].length]);
      errors = r.errors.filter((e) => !skip.some(([a, b]) => e.start >= a && e.start < b));
      spellLang = r.lang;
    } catch {
      errors = [];
    }
  }
  $effect(() => {
    const value = text;
    void ownSpell;
    clearTimeout(checkTimer);
    checkTimer = setTimeout(() => check(value), 250);
  });
  // an error is only drawn while the word is still where it was
  const pieces = $derived.by(() => {
    const out: { text: string; err: boolean }[] = [];
    let at = 0;
    for (const e of errors) {
      if (e.start < at || text.slice(e.start, e.start + e.len) !== e.word) continue;
      out.push({ text: text.slice(at, e.start), err: false }, { text: e.word, err: true });
      at = e.start + e.len;
    }
    out.push({ text: text.slice(at) + "\n", err: false });
    return out;
  });
  // the copy behind the field: same font, padding and line breaks
  $effect(() => {
    if (!ownSpell || !field || !mirror) return;
    const cs = getComputedStyle(field);
    for (const p of ["font", "lineHeight", "letterSpacing", "wordSpacing", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
      "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth", "textIndent", "tabSize"] as const)
      mirror.style[p] = cs[p];
  });

  async function context(e: MouseEvent) {
    // Android's own menu for text: paste, its handles, the keyboard's suggestions
    if (!field || store.mobile) return;
    e.preventDefault();
    e.stopPropagation();
    const at = field.selectionStart ?? 0;
    const err = ownSpell ? errors.find((x) => at >= x.start && at <= x.start + x.len && text.slice(x.start, x.start + x.len) === x.word) : undefined;
    const spelling: MenuItem[] = [];
    if (err) {
      const lang = spellLang;
      const sugg = await api.spellSuggest(err.word, lang).catch(() => [] as string[]);
      for (const w of sugg) spelling.push({ text: w, bold: true, run: () => fix(err, w) });
      if (!sugg.length) spelling.push({ text: t("(no suggestions)"), run: () => {}, disabled: true });
      spelling.push(
        "-",
        { text: t("Add “{word}” to dictionary", { word: err.word }), run: () => learn(err.word, lang, false) },
        { text: t("Ignore"), run: () => learn(err.word, lang, true) },
        "-",
      );
    }
    menu(e, [...spelling, ...editItems(field)]);
  }

  function fix(err: SpellError, word: string) {
    if (!field) return;
    field.focus();
    field.setSelectionRange(err.start, err.start + err.len);
    // as typing: Ctrl+Z still works
    if (!document.execCommand("insertText", false, word)) text = text.slice(0, err.start) + word + text.slice(err.start + err.len);
  }

  async function learn(word: string, lang: string, ignore: boolean) {
    try {
      await api.spellLearn(word, lang, ignore);
      errors = errors.filter((e) => e.word !== word);
    } catch (e) {
      store.error(String(e));
    }
  }

  // a tab keeps its half-typed message
  $effect(() => {
    if (shownFor && shownFor !== chat) store.drafts[shownFor] = text;
    if (shownFor !== chat) {
      shownFor = chat;
      text = store.drafts[chat] ?? "";
      // Android: no keyboard over half the conversation just for opening a chat (a tap on
      // the field brings it)
      if (!store.mobile) queueMicrotask(() => field?.focus());
    }
  });
  // a narrow screen shows the chat list instead of the conversation, so this line goes: what you
  // typed waits for you, and a recording stops (nobody sees any more that the microphone is on)
  onDestroy(() => {
    if (shownFor && !store.editing) store.drafts[shownFor] = text;
    if (recorder) cancelRecord();
  });
  // editing: the text of the message in the field
  $effect(() => {
    if (store.editing) {
      text = store.editing.text;
      field?.focus();
    }
  });
  // an emoji from the picker goes into the field; /record and Ctrl+R start recording
  $effect(() => {
    const insert = (e: Event) => {
      const em = (e as CustomEvent<string>).detail;
      const at = field?.selectionStart ?? text.length;
      text = text.slice(0, at) + em + text.slice(at);
      queueMicrotask(() => { field?.focus(); field?.setSelectionRange(at + em.length, at + em.length); });
    };
    const rec = () => toggleRecord();
    window.addEventListener("mz-emoji", insert);
    window.addEventListener("mz-record", rec);
    return () => { window.removeEventListener("mz-emoji", insert); window.removeEventListener("mz-record", rec); };
  });

  async function submit() {
    const value = text.trim();
    if (!value) return;
    if (value.startsWith("/") && !value.startsWith("//") && !value.startsWith("/silent ")) {
      text = "";
      store.drafts[chat] = "";
      const handled = await command(chat, value);
      if (handled) return;
    }
    if (!inChat || disabled) return;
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

  // ------------------------------------------------ schedule: the text goes out later (Telegram)
  let scheduling = $state(false);
  let when = $state("");
  const canSchedule = $derived(inChat && chat.startsWith("tg:") && !disabled);
  function localInput(d: Date): string {
    const p = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
  }
  function startSchedule() {
    if (!canSchedule) return;
    // an hour from now, on the full quarter
    const d = new Date(Date.now() + 3600_000);
    d.setMinutes(Math.ceil(d.getMinutes() / 15) * 15, 0, 0);
    when = localInput(d);
    scheduling = true;
  }
  async function schedule() {
    const value = text.trim();
    const at = new Date(when);
    if (!value) { store.flash(t("Type the message first.")); field?.focus(); return; }
    if (isNaN(at.getTime()) || at.getTime() < Date.now() + 30_000) { store.flash(t("Pick a time in the future."), "error"); return; }
    const r = await store.run("schedule", chat, { text: value, date: Math.floor(at.getTime() / 1000) });
    if (r === null) return;
    store.flash(t("Scheduled for {when}: {text}", { when: at.toLocaleString(), text: value }));
    text = "";
    store.drafts[chat] = "";
    scheduling = false;
    field?.focus();
  }
  $effect(() => {
    const go = () => startSchedule();
    window.addEventListener("mz-schedule", go);
    return () => window.removeEventListener("mz-schedule", go);
  });
  $effect(() => {
    void chat;
    scheduling = false;
  });

  // ------------------------------------------------ Tab: complete a name
  let completing: { start: number; options: string[]; i: number } | null = null;
  function names(): string[] {
    const seen = new Set<string>();
    for (const m of [...(store.messages[chat] ?? [])].reverse()) if (m.kind === "msg" && !m.out && m.sender) seen.add(m.sender);
    for (const m of store.members[chat] ?? []) seen.add(m.name);
    return [...seen];
  }
  function complete() {
    const at = field?.selectionStart ?? text.length;
    if (!completing) {
      const start = text.slice(0, at).search(/\S+$/);
      if (start < 0) return;
      const word = text.slice(start, at).replace(/^@/, "").toLowerCase();
      const options = names().filter((n) => n.toLowerCase().startsWith(word));
      if (!options.length) return;
      completing = { start, options, i: 0 };
    } else {
      completing.i = (completing.i + 1) % completing.options.length;
    }
    const name = completing.options[completing.i];
    const suffix = completing.start === 0 ? ": " : " ";
    const end = text.slice(completing.start).search(/\s|$/) + completing.start;
    const rest = text.slice(end).replace(/^:?\s?/, "");
    text = text.slice(0, completing.start) + name + suffix + rest;
    const pos = completing.start + name.length + suffix.length;
    queueMicrotask(() => field?.setSelectionRange(pos, pos));
  }

  function key(e: KeyboardEvent) {
    if (e.key !== "Tab") completing = null;
    // Android, as its chat apps: Enter is a new line, the ➤ button sends
    if (e.key === "Enter" && !e.shiftKey && !store.mobile) {
      e.preventDefault();
      submit();
    } else if (e.key === "Tab" && inChat) {
      e.preventDefault();
      complete();
    } else if (e.key === "Escape") {
      // first what is going on (recording, editing, a reply, scheduling), then the text itself
      if (recorder) cancelRecord();
      else if (store.editing) { text = ""; store.editing = null; }
      else if (store.replyTo) store.replyTo = null;
      else if (scheduling) scheduling = false;
      else text = "";
    } else if ((e.key === "PageUp" || e.key === "PageDown") && !e.ctrlKey) {
      // the conversation scrolls while you stay in the input line, as in ChatZilla
      e.preventDefault();
      const box = document.querySelector<HTMLElement>(".messages");
      box?.dispatchEvent(new WheelEvent("wheel", { bubbles: true })); // counts as you scrolling
      box?.scrollBy({ top: (e.key === "PageUp" ? -1 : 1) * box.clientHeight * 0.9 });
    } else if (e.key === "ArrowUp" && !text) {
      const mine = [...(store.messages[chat] ?? [])].reverse().find((m) => m.out && m.kind === "msg");
      if (mine) {
        e.preventDefault();
        store.editing = mine;
      }
    } else if (inChat && Date.now() - lastTyping > 5000) {
      store.touchTab(chat);
      lastTyping = Date.now();
      api.typing(chat).catch(() => {});
    }
  }

  // ------------------------------------------------ files
  async function attach() {
    const picked = await openDialog({ multiple: true });
    const paths = (Array.isArray(picked) ? picked : picked ? [picked] : []).map(String);
    if (!paths.length) return;
    await store.sendFiles(chat, paths, text.trim());
    text = "";
  }

  // Ctrl+V with an image or files: send them
  async function paste(e: ClipboardEvent) {
    const files = Array.from(e.clipboardData?.files ?? []);
    if (!files.length || !inChat) return;
    e.preventDefault();
    const paths: string[] = [];
    for (const f of files) paths.push(await api.saveTemp(await toBase64(f), f.name || `pasted-${Date.now()}.png`));
    await store.sendFiles(chat, paths, text.trim());
    text = "";
  }

  function toBase64(blob: Blob): Promise<string> {
    return new Promise((ok, fail) => {
      const r = new FileReader();
      r.onload = () => ok(String(r.result).split(",")[1] ?? "");
      r.onerror = () => fail(r.error);
      r.readAsDataURL(blob);
    });
  }

  // ------------------------------------------------ voice messages
  let recorder: MediaRecorder | null = null;
  let chunks: Blob[] = [];
  let wave: number[] = [];
  let started = 0;
  let seconds = $state(0);
  let timer: ReturnType<typeof setInterval> | null = null;
  let stopAudio: (() => void) | null = null;
  let cancelled = false;

  async function toggleRecord() {
    if (!inChat) return;
    if (recorder) {
      recorder.stop();
      return;
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      const ctx = new AudioContext();
      const an = ctx.createAnalyser();
      an.fftSize = 512;
      ctx.createMediaStreamSource(stream).connect(an);
      const buf = new Uint8Array(an.fftSize);
      wave = [];
      const sample = setInterval(() => {
        an.getByteTimeDomainData(buf);
        let peak = 0;
        for (const v of buf) peak = Math.max(peak, Math.abs(v - 128));
        wave.push(Math.min(31, Math.round((peak / 128) * 31 * 1.6)));
      }, 100);
      stopAudio = () => { clearInterval(sample); stream.getTracks().forEach((tr) => tr.stop()); ctx.close(); };
      const type = MediaRecorder.isTypeSupported("audio/webm;codecs=opus") ? "audio/webm;codecs=opus" : "";
      recorder = new MediaRecorder(stream, type ? { mimeType: type } : undefined);
      chunks = [];
      cancelled = false;
      recorder.ondataavailable = (e) => chunks.push(e.data);
      recorder.onstop = finish;
      recorder.start(250);
      started = Date.now();
      seconds = 0;
      timer = setInterval(() => (seconds = Math.floor((Date.now() - started) / 1000)), 250);
      store.recording = true;
    } catch (e) {
      store.error(t("No microphone: {error}", { error: String(e) }));
    }
  }

  function cancelRecord() {
    cancelled = true;
    recorder?.stop();
  }

  async function finish() {
    stopAudio?.();
    if (timer) clearInterval(timer);
    recorder = null;
    store.recording = false;
    const duration = Math.max(1, Math.round((Date.now() - started) / 1000));
    if (cancelled) return;
    const blob = new Blob(chunks, { type: chunks[0]?.type || "audio/webm" });
    const ext = blob.type.includes("webm") ? "webm" : blob.type.includes("ogg") ? "ogg" : "m4a";
    const path = await api.saveTemp(await toBase64(blob), `voice.${ext}`);
    // 100 bars at most, as Telegram shows them
    const n = Math.min(100, wave.length);
    const bars = Array.from({ length: n }, (_, i) => wave[Math.floor((i * wave.length) / n)]);
    if (ext === "m4a") await store.sendFiles(chat, [path]);
    else await store.sendVoice(chat, path, bars, duration);
  }
</script>

<div class="input">
  {#if scheduling}
    <div class="context sched">
      ⏰ {t("Send at")}
      <input type="datetime-local" bind:value={when} min={localInput(new Date())} onkeydown={(e) => { if (e.key === "Enter") schedule(); if (e.key === "Escape") scheduling = false; }} />
      <button class="go" onclick={schedule}>{t("Schedule")}</button>
      <span class="muted">{t("The text in the input line goes out then.")}</span>
      <button onclick={() => { scheduling = false; field?.focus(); }}>✕</button>
    </div>
  {/if}
  {#if store.replyTo || store.editing}
    <div class="context">
      {#if store.editing}✎ {t("Editing")}{:else}↳ {t("Reply to {name}", { name: store.replyTo?.sender ?? "" })}: {store.replyTo?.text.slice(0, 80)}{/if}
      <button onclick={() => { store.replyTo = null; if (store.editing) text = ""; store.editing = null; }}>✕</button>
    </div>
  {/if}
  <div class="line">
    {#if inChat && !(store.mobile && store.recording)}
      <button class="tool" title={t("Attach files… (or drag them in, or paste with Ctrl+V)")} onclick={attach} {disabled}>📎</button>
    {/if}
    {#if store.recording}
      <div class="rec">● {t("Recording…")} {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, "0")}
        {#if store.mobile}
          <button class="cancel" title={t("Cancel")} onclick={cancelRecord}>✕</button>
        {:else}
          <span class="muted">{t("Click ● again to send, Esc cancels")}</span>
        {/if}</div>
    {:else}
      <div class="field" class:own={ownSpell}>
        {#if ownSpell}
          <div class="mirror" bind:this={mirror} aria-hidden="true">{#each pieces as p}{#if p.err}<span class="err">{p.text}</span>{:else}{p.text}{/if}{/each}</div>
        {/if}
        <textarea
          bind:this={field}
          bind:value={text}
          onkeydown={key}
          onpaste={paste}
          oncontextmenu={context}
          onscroll={() => { if (mirror && field) mirror.scrollTop = field.scrollTop; }}
          rows="1"
          {disabled}
          spellcheck={!ownSpell && store.config.spell_check !== false}
          placeholder={disabled ? "" : inChat ? t("Type a message") : t("Type a /command, e.g. /help")}
        ></textarea>
      </div>
    {/if}
    <!-- Android: while recording only ✕ (cancel) and ➤ (send) -->
    {#if inChat && !(store.mobile && store.recording)}
      <!-- Android: only with something to send later -->
      {#if canSchedule && (!store.mobile || scheduling || (text.trim() && !store.editing))}
        <button class="tool" class:sched-on={scheduling} title={t("Send later…")} onclick={() => (scheduling ? (scheduling = false) : startSchedule())}>⏰</button>
      {/if}
      <button class="tool" title={t("Emoji, stickers and GIFs (Ctrl+E)")} onclick={() => (store.panel = "picker")} {disabled}>☺</button>
      <!-- Android: no room for recording beside what you typed -->
      {#if !store.mobile || !text.trim()}
        <button class="tool" class:rec-on={store.recording} title={t("Voice message (Ctrl+R)")} onclick={toggleRecord} {disabled}>{store.mobile ? "🎤" : "●"}</button>
      {/if}
    {/if}
    <!-- always there, dimmed with nothing to send; it sends a recording too. Pressing it leaves
         the focus (and Android's keyboard) in the field -->
    <button class="tool send" title={t("Send")} aria-label={t("Send")} onmousedown={(e) => e.preventDefault()} onclick={() => (store.recording ? toggleRecord() : submit())} disabled={disabled || (!store.recording && !text.trim())}>➤</button>
  </div>
</div>

<style>
  .input { border-top: 1px solid var(--sep); background: var(--panel); padding: 4px 6px; }
  .context { display: flex; justify-content: space-between; align-items: center; font-size: 0.92rem; color: var(--info); padding: 0 2px 3px; }
  .context button { padding: 0 6px; }
  .sched { justify-content: flex-start; gap: 8px; }
  .sched .muted { flex: 1; }
  .sched input { font-size: 0.92rem; padding: 1px 4px; }
  .sched-on { background: var(--select) !important; }
  .line { display: flex; gap: 4px; align-items: flex-end; }
  .field { flex: 1; position: relative; display: flex; min-width: 0; }
  textarea { flex: 1; resize: none; min-height: 30px; max-height: 140px; font: var(--font-size) var(--chat-font); field-sizing: content; }
  .own { background: var(--input-bg); border-radius: 3px; }
  .own textarea { background: transparent; position: relative; }
  .mirror {
    position: absolute; inset: 0; overflow: hidden; pointer-events: none; color: transparent; box-sizing: border-box;
    white-space: pre-wrap; overflow-wrap: break-word; word-break: normal; border-style: solid; border-color: transparent;
  }
  .err { text-decoration: underline wavy #e02020; text-decoration-skip-ink: none; text-underline-offset: 2px; }
  .tool { padding: 3px 8px; min-height: 30px; }
  .rec-on { color: #fff; background: #d02020 !important; border-color: #d02020; }
  .send { color: #fff; background: var(--accent) !important; border-color: transparent; }
  /* Android: a round field and plain icons a finger can hit, as its other chat apps have */
  :global(.mobile) .input { padding: 6px 4px; }
  :global(.mobile) .line { gap: 0; }
  :global(.mobile) .tool { flex: none; min-width: 42px; min-height: 44px; padding: 0; border: 0; border-radius: 22px; background: none; font-size: 1.2em; }
  :global(.mobile) .tool.send { min-width: 44px; margin-left: 4px; }
  :global(.mobile) textarea { min-height: 44px; padding: 10px 14px; border-radius: 22px; }
  :global(.mobile) .field.own { border-radius: 22px; }
  :global(.mobile) .context { padding: 0 6px 6px; gap: 8px; min-width: 0; overflow-wrap: anywhere; }
  :global(.mobile) .context button { flex: none; min-width: 44px; }
  :global(.mobile) .context button:not(.go) { border: 0; background: none; }
  :global(.mobile) .sched { flex-wrap: wrap; }
  :global(.mobile) .sched .muted { display: none; }
  :global(.mobile) .rec { min-height: 44px; border-radius: 22px; padding: 0 4px 0 14px; }
  :global(.mobile) .rec .cancel { min-width: 44px; min-height: 40px; border: 0; background: none; }
  .rec .cancel { margin-left: auto; padding: 0 10px; }
  .rec { flex: 1; min-height: 30px; display: flex; gap: 10px; align-items: center; color: #d02020; padding: 0 8px; background: var(--input-bg); border: 1px solid var(--sep); border-radius: 3px; }
</style>
