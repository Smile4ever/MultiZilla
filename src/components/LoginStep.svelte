<script lang="ts">
  // A step of a login that a plugin leads itself ("login" events, docs/plugins/README.md):
  // its text and, when it sends one, a QR code to scan with the phone (Signal links a
  // computer that way). The QR code is drawn here; it is never opened as a link.
  import QRCode from "qrcode";
  import { t } from "../lib/i18n.svelte";
  import type { PluginLoginStep } from "../lib/api";

  let { step }: { step: PluginLoginStep } = $props();

  let svg = $state("");
  $effect(() => {
    const qr = step.qr ?? "";
    if (!qr) return void (svg = "");
    QRCode.toString(qr, { type: "svg", margin: 1, errorCorrectionLevel: "M" })
      .then((s) => (svg = s))
      .catch((e) => (svg = `<p>${String(e).replace(/[<&]/g, "")}</p>`));
  });
</script>

<div class="step">
  {#if step.text}<p class:error-text={step.error}>{t(step.text, step.vars ?? undefined)}</p>{/if}
  {#if svg}<div class="qr" role="img" aria-label={t("QR code")}>{@html svg}</div>{/if}
</div>

<style>
  .step { display: flex; flex-direction: column; align-items: center; gap: 6px; margin: 6px 0; }
  .step p { margin: 0; align-self: stretch; white-space: pre-line; }
  /* black on white, whatever the colour scheme: phones read it best that way */
  .qr { width: 220px; height: 220px; padding: 6px; background: #fff; border-radius: 4px; }
  .qr :global(svg) { width: 100%; height: 100%; }
</style>
