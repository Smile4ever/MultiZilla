<script lang="ts">
  // The call going on, above the input line: who, how long, and the buttons (answer and
  // decline while it rings in; mute and hang up after). A plugin's "call" events drive it.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  const c = $derived(store.call!);
  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  function clock(ms: number): string {
    const s = Math.max(0, Math.floor(ms / 1000));
    const mm = String(Math.floor(s / 60) % 60).padStart(2, "0");
    const ss = String(s % 60).padStart(2, "0");
    return s >= 3600 ? `${Math.floor(s / 3600)}:${mm}:${ss}` : `${mm}:${ss}`;
  }

  const who = $derived(c.name || store.title(c.chat));
  const line = $derived(
    c.state === "incoming" ? t("{name} is calling", { name: who })
    : c.state === "outgoing" || c.state === "ringing" ? t("Calling {name}…", { name: who })
    : c.state === "connecting" ? t("Connecting to {name}…", { name: who })
    : c.state === "connected" ? t("In a call with {name}", { name: who })
    : t("Call with {name}", { name: who }),
  );
</script>

<div class="callbar" class:ringing={c.state === "incoming"} class:ended={c.state === "ended"} role="status" aria-live="polite">
  <span class="ico">📞</span>
  <button class="who" onclick={() => store.addTab(c.chat)} title={t("Open the conversation")}>{line}</button>
  {#if c.state === "connected" && c.since}<span class="time">{clock(now - c.since)}</span>{/if}
  {#if c.text}<span class="note">{t(c.text, c.vars ?? undefined)}</span>{/if}
  <span class="grow"></span>
  {#if c.state === "incoming"}
    <button class="answer" onclick={() => store.callDo("call_accept")}>{t("Answer")}</button>
    <button class="hang" onclick={() => store.callDo("call_hangup")}>{t("Decline")}</button>
  {:else if c.state === "ended"}
    <button onclick={() => store.callDo("call_hangup")} title={t("Close")} aria-label={t("Close")}>✕</button>
  {:else}
    <button class:on={c.muted} onclick={() => store.callDo("call_mute")} title={c.muted ? t("Others hear you again") : t("Others don't hear you")}>{c.muted ? "🔇 " + t("Muted") : "🎙 " + t("Mute")}</button>
    <button class="hang" onclick={() => store.callDo("call_hangup")}>{t("Hang up")}</button>
  {/if}
</div>

<style>
  .callbar { display: flex; gap: 8px; align-items: center; padding: 6px 10px; background: var(--hilite); border-top: 1px solid var(--sep); flex-wrap: wrap; }
  .callbar.ringing { border-left: 4px solid #2e9d4f; }
  .callbar.ended { opacity: 0.8; }
  .who { border: 0; background: none; padding: 0; font-weight: 600; cursor: pointer; }
  .time { font-variant-numeric: tabular-nums; }
  .note { opacity: 0.8; }
  .grow { flex: 1; }
  .answer { background: #2e9d4f; color: white; border-color: #2e9d4f; }
  .hang { background: var(--error); color: white; border-color: var(--error); }
  .on { font-weight: 600; }
</style>
