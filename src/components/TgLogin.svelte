<script lang="ts">
  // Logging in to Telegram, step by step in the page itself: API key (only the first
  // time), phone number, code, and with two-step verification the password. The same
  // steps serve "Add account" (adding): that runs next to the account in use.
  import QRCode from "qrcode";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api, type AuthEvent } from "../lib/api";
  import { t } from "../lib/i18n.svelte";
  import { errText } from "../lib/actions";
  import { store } from "../lib/store.svelte";

  let { auth, adding = false }: { auth: AuthEvent | null; adding?: boolean } = $props();
  let value = $state("");
  let apiId = $state("");
  let apiHash = $state("");
  let error = $state("");
  let busy = $state(false);
  let lastStep = "";
  const TG_APPS = "https://my.telegram.org/apps";

  $effect(() => {
    // a new step: empty field, no old error (except the one TDLib sends with it)
    if (auth && auth.step !== lastStep) {
      lastStep = auth.step;
      value = "";
      error = auth.error;
      busy = false;
    }
  });

  async function next() {
    if (!auth) return;
    error = "";
    busy = true;
    try {
      if (auth.step === "keys") {
        const id = Number(apiId.trim());
        if (!Number.isInteger(id) || apiHash.trim().length !== 32) throw t("api_id is a number and api_hash has 32 characters.");
        await api.tgSetKeys(id, apiHash.trim());
      } else if (auth.step === "phone") {
        const phone = value.replace(/[\s().-]/g, "");
        if (!/^\+?\d{6,15}$/.test(phone)) throw t("That doesn't look like a phone number. Start with + and the country code.");
        await api.tgPhone(phone.startsWith("+") ? phone : `+${phone}`, adding);
      } else if (auth.step === "code") {
        await api.tgCode(value.replace(/\D/g, ""), adding);
      } else if (auth.step === "password") {
        await api.tgPassword(value, adding);
      }
    } catch (e) {
      error = errText(e);
      busy = false;
    }
  }

  // The QR code (default way to log in): the link from TDLib as an SVG. A new link comes
  // every half minute or so; the picture follows.
  let qrSvg = $state("");
  $effect(() => {
    const link = auth?.step === "qr" ? auth.info : "";
    if (!link) return;
    QRCode.toString(link, { type: "svg", margin: 1, errorCorrectionLevel: "M" })
      .then((svg) => (qrSvg = svg))
      .catch((e) => (error = errText(e)));
  });

  async function loginWith(phone: boolean) {
    error = "";
    busy = true;
    try {
      await api.tgLoginWith(phone, adding);
    } catch (e) {
      error = errText(e);
    }
    busy = false;
  }

  const where = $derived(
    auth?.info === "app"
      ? t("Telegram sent a code to the Telegram app on your other devices (a message from “Telegram”), for {phone}.", { phone: auth.phone })
      : t("Telegram sent a code by text message to {phone}.", { phone: auth?.phone ?? "" }),
  );
</script>

<form class="login" onsubmit={(e) => { e.preventDefault(); next(); }}>
  {#if !auth}
    <p class="muted">{t("connecting…")}</p>
  {:else if auth.step === "keys"}
    <h3>{t("API key")}</h3>
    {@const [before, after = ""] = t("Create an app at {link} (platform: Desktop) and enter its api_id and api_hash.").split("{link}")}
    <p>{before}<a href={TG_APPS} onclick={(e) => { e.preventDefault(); openUrl(TG_APPS).catch((err) => (error = errText(err))); }}>my.telegram.org/apps</a>{after}</p>
    <p class="muted">{t("Telegram asks this of every program that logs in, and only once. After this you log in with a QR code from the Telegram app on your phone.")}</p>
    <p class="muted">{t("MultiZilla keeps the key in the environment variables {id} and {hash}, not in its settings.", { id: "MZ_TELEGRAM_API_ID", hash: "MZ_TELEGRAM_API_HASH" })}</p>
    <label>api_id <input bind:value={apiId} inputmode="numeric" /></label>
    <label>api_hash <input bind:value={apiHash} /></label>
  {:else if auth.step === "qr"}
    <h3>{t("Scan the QR code")}</h3>
    <p>{t("Open Telegram on your phone, go to Settings › Devices › Link Desktop Device and point the camera at this code.")}</p>
    <div class="qr" role="img" aria-label={t("QR code")}>{@html qrSvg}</div>
    {#if adding}<p class="muted">{t("Scan it with the phone of the account you want to add. The account you are using now stays connected while you do this.")}</p>{/if}
    <p class="muted">{t("The code changes now and then; that's normal.")}</p>
  {:else if auth.step === "phone"}
    <h3>{t("Phone number")}</h3>
    <p>{adding
      ? t("Enter the phone number of the Telegram account you want to add, in international format. Telegram then sends you a code.")
      : t("Enter your phone number in international format. Telegram then sends you a code.")}</p>
    <!-- svelte-ignore a11y_autofocus -->
    <input bind:value placeholder={t("e.g. +32 470 12 34 56")} autofocus />
    {#if adding}<p class="muted">{t("The account you are using now stays connected while you do this.")}</p>{/if}
  {:else if auth.step === "code"}
    <h3>{t("Code")}</h3>
    <p>{where}</p>
    <!-- svelte-ignore a11y_autofocus -->
    <input bind:value placeholder={t("e.g. 12345")} inputmode="numeric" autofocus />
  {:else if auth.step === "password"}
    <h3>{t("Password")}</h3>
    <p>{t("This account has two-step verification. Enter its Telegram password (not the code, and not the password of your e-mail).")}</p>
    {#if auth.info}<p class="muted">{t("Hint: {hint}", { hint: auth.info })}</p>{/if}
    <!-- svelte-ignore a11y_autofocus -->
    <input type="password" bind:value autofocus />
  {:else if auth.step === "email"}
    <p>{t("Telegram asks for an e-mail address for this account. Set it up in the Telegram app first, then try again.")}</p>
  {:else if auth.step === "ready"}
    <p>✓ {adding ? t("You are now logged in as {who}.", { who: auth.phone }) : t("connected")}</p>
  {:else if auth.step === "error"}
    <p class="error-text">{auth.error}</p>
  {/if}

  {#if error}<p class="error-text">{error}</p>{/if}

  {#if auth?.step === "qr"}
    <div class="buttons">
      <button type="button" disabled={busy} onclick={() => loginWith(true)}>{t("Log in with phone number instead")}</button>
    </div>
  {/if}
  {#if auth && ["keys", "phone", "code", "password"].includes(auth.step)}
    <div class="buttons">
      {#if auth.step === "phone"}
        <button type="button" disabled={busy} onclick={() => loginWith(false)}>{t("Log in with QR code instead")}</button>
      {/if}
      {#if auth.step === "code" || auth.step === "password"}
        <button type="button" onclick={() => api.tgRestartLogin(adding)}>{t("Use another phone number")}</button>
      {/if}
      <button class="primary" type="submit" disabled={busy}>{busy ? t("One moment…") : t("Next")}</button>
    </div>
  {/if}
</form>

<style>
  .login { display: flex; flex-direction: column; gap: 6px; max-width: 460px; }
  h3 { margin: 4px 0 0; }
  p { margin: 2px 0; }
  label { display: flex; flex-direction: column; gap: 2px; }
  .qr { align-self: center; width: 220px; height: 220px; background: #fff; padding: 6px; border-radius: 6px; }
  .qr :global(svg) { width: 100%; height: 100%; display: block; }
  .buttons { display: flex; gap: 6px; justify-content: flex-end; margin-top: 6px; }
</style>
