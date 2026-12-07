<script lang="ts">
  // The input line: Enter sends, Shift+Enter starts a new line, ↑ edits your last message,
  // Esc cancels a reply, an edit or a recording, Tab completes names. Half-typed messages
  // are kept per tab. Buttons: attach files, emoji/stickers/GIFs, record a voice message.
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { store, HOME } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import { t } from "../lib/i18n.svelte";
  import { command } from "../lib/commands";

  let { chat }: { chat: string } = $props();
  let text = $state("");
  let field = $state<HTMLTextAreaElement>();
  let lastTyping = 0;
  let shownFor = "";

  const c = $derived(store.chats[chat.split("~")[0]]);
  const disabled = $derived(chat === HOME ? false : c ? !c.can_send : false);
  const inChat = $derived(chat !== HOME);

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
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submit();
    } else if (e.key === "Tab" && inChat) {
      e.preventDefault();
      complete();
    } else if (e.key === "Escape") {
      if (recorder) cancelRecord();
      if (store.editing) text = "";
      store.editing = null;
      store.replyTo = null;
    } else if (e.key === "ArrowUp" && !text) {
      const mine = [...(store.messages[chat] ?? [])].reverse().find((m) => m.out && m.kind === "msg");
      if (mine) {
        e.preventDefault();
        store.editing = mine;
      }
    } else if (inChat && Date.now() - lastTyping > 5000) {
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
  {#if store.replyTo || store.editing}
    <div class="context">
      {#if store.editing}✎ {t("Editing")}{:else}↳ {t("Reply to {name}", { name: store.replyTo?.sender ?? "" })}: {store.replyTo?.text.slice(0, 80)}{/if}
      <button onclick={() => { store.replyTo = null; if (store.editing) text = ""; store.editing = null; }}>✕</button>
    </div>
  {/if}
  <div class="line">
    {#if inChat}
      <button class="tool" title={t("Attach files… (or drag them in, or paste with Ctrl+V)")} onclick={attach} {disabled}>📎</button>
    {/if}
    {#if store.recording}
      <div class="rec">● {t("Recording…")} {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, "0")}
        <span class="muted">{t("Click ● again to send, Esc cancels")}</span></div>
    {:else}
      <textarea
        bind:this={field}
        bind:value={text}
        onkeydown={key}
        onpaste={paste}
        rows="1"
        {disabled}
        spellcheck={store.config.spell_check !== false}
        placeholder={disabled ? "" : inChat ? t("Type a message") : t("Type a /command, e.g. /help")}
      ></textarea>
    {/if}
    {#if inChat}
      <button class="tool" title={t("Emoji, stickers and GIFs (Ctrl+E)")} onclick={() => (store.panel = "picker")} {disabled}>☺</button>
      <button class="tool" class:rec-on={store.recording} title={t("Voice message (Ctrl+R)")} onclick={toggleRecord} {disabled}>●</button>
    {/if}
  </div>
</div>

<style>
  .input { border-top: 1px solid var(--sep); background: var(--panel); padding: 4px 6px; }
  .context { display: flex; justify-content: space-between; align-items: center; font-size: 12px; color: var(--info); padding: 0 2px 3px; }
  .context button { padding: 0 6px; }
  .line { display: flex; gap: 4px; align-items: flex-end; }
  textarea { flex: 1; resize: none; min-height: 30px; max-height: 140px; font: var(--font-size) var(--chat-font); field-sizing: content; }
  .tool { padding: 3px 8px; min-height: 30px; }
  .rec-on { color: #fff; background: #d02020 !important; border-color: #d02020; }
  .rec { flex: 1; min-height: 30px; display: flex; gap: 10px; align-items: center; color: #d02020; padding: 0 8px; background: var(--input-bg); border: 1px solid var(--sep); border-radius: 3px; }
</style>
