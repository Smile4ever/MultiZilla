<script lang="ts">
  // On the account pages of Preferences: your profile (name, username, bio, photo), who
  // may see what (Telegram privacy), active sessions and blocked people. Loaded when shown.
  // A plugin's page has it when its plugin.json says "can": "profile" (me_full, set_name,
  // set_bio), "sessions" (sessions, terminate), "privacy" (privacy: a list of settings with
  // their options, privacy_set with args.setting and args.level) or "blocked" (blocked, block with args.on);
  // blocked people only where there is such a list (Telegram, Discord, those plugins).
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { stamp } from "../lib/time";
  import { isDc, isTg, type NetId } from "../lib/api";

  let { net }: { net: NetId } = $props();
  type Me = { first?: string; last?: string; name?: string; username?: string; bio?: string; photo?: string | null };
  // can_end: false: listed only (Signal: only the phone unlinks another device)
  type Session = { id: string; current: boolean; app: string; device: string; location: string; ip: string; active: number; can_end?: boolean };
  let me = $state<Me | null>(null);
  let privacy = $state<Record<string, { level: string; exceptions: number }> | null>(null);
  type Setting = { key: string; label: string; value: string; options: { value: string; label: string }[] };
  let settings = $state<Setting[] | null>(null);
  let sessions = $state<Session[] | null>(null);
  let blocked = $state<{ user: string; name: string }[] | null>(null);
  let saved = $state("");
  const hasBlocked = $derived(isTg(net) || isDc(net) || store.pluginCan(net, "blocked"));

  const PRIVACY: [string, string][] = [
    ["status", /* i18n */ "Last seen and online"], ["photo", /* i18n */ "Profile photo"], ["phone", /* i18n */ "Phone number"],
    ["forwards", /* i18n */ "Link in forwarded messages"], ["bio", /* i18n */ "Bio"], ["birthdate", /* i18n */ "Birthday"],
    ["invites", /* i18n */ "Who may add you to groups"], ["calls", /* i18n */ "Calls"], ["voice", /* i18n */ "Voice and video messages"],
    ["find_by_phone", /* i18n */ "Find me by my number"],
  ];

  async function load() {
    me = isTg(net) || isDc(net) || store.pluginCan(net, "profile") ? await store.run<Me>("me_full", null, {}, net) : null;
    blocked = hasBlocked ? await store.run("blocked", null, {}, net) : null;
    if (isTg(net)) privacy = await store.run("privacy", null, {}, net);
    else if (store.pluginCan(net, "privacy")) settings = await store.run("privacy", null, {}, net);
    // your sessions: Telegram's, and a plugin's with "sessions" in plugin.json's "can" (Discord)
    if (isTg(net) || store.pluginCan(net, "sessions")) sessions = await store.run("sessions", null, {}, net);
  }
  $effect(() => { if (store.netState[net]?.connected) load(); });

  async function save(op: string, args: Record<string, unknown>) {
    if (await store.done(op, null, args, net)) {
      saved = op;
      setTimeout(() => (saved = ""), 2500);
    }
  }
  async function photo() {
    const p = await openDialog({ filters: [{ name: t("Pictures"), extensions: ["jpg", "jpeg", "png", "webp"] }] });
    if (p && (await store.done("set_photo", null, { path: String(p) }, net))) load();
  }
  async function setPrivacy(setting: string, level: string) {
    if ((await store.done("privacy_set", null, { setting, level }, net)) && privacy) privacy[setting] = { ...privacy[setting], level };
  }
  async function setSetting(s: Setting, value: string) {
    if (await store.done("privacy_set", null, { setting: s.key, level: value }, net)) settings = await store.run("privacy", null, {}, net);
    else settings = settings ? [...settings] : null;
  }
  function end(s: Session) {
    store.confirm(t("End the session on {device}? That device is logged out.", { device: s.device }), t("End session"), async () => {
      if (await store.done("terminate", null, { id: s.id }, net)) sessions = (sessions ?? []).filter((x) => x.id !== s.id);
    }, true);
  }
  async function unblock(b: { user: string; name: string }) {
    if (await store.done("block", null, { user: b.user, on: false }, net)) {
      blocked = (blocked ?? []).filter((x) => x.user !== b.user);
      store.flash(t("{name} is unblocked.", { name: b.name }));
    }
  }
</script>

{#if store.netState[net]?.connected}
  {#if me}
  <h3>{t("Profile")}</h3>
  {#if isTg(net)}
    <div class="profile">
      {#if me.photo}<img src={convertFileSrc(me.photo)} alt="" />{/if}
      <button onclick={photo}>{t("Change photo…")}</button>
    </div>
    <label class="row">{t("First name")}<input bind:value={me.first} /></label>
    <label class="row">{t("Last name")}<input bind:value={me.last} /></label>
    <div class="save"><button onclick={() => save("set_name", { first: me!.first, last: me!.last })}>{saved === "set_name" ? "✓" : t("Save name")}</button></div>
    <label class="row">{t("Username")}<input bind:value={me.username} placeholder="@" /></label>
    <div class="save"><button onclick={() => save("set_username", { username: me!.username })}>{saved === "set_username" ? "✓" : t("Save username")}</button></div>
  {:else}
    {#if store.pluginCan(net, "photo")}<div class="profile"><button onclick={photo}>{t("Change photo…")}</button></div>{/if}
    <label class="row">{t("Display name")}<input bind:value={me.name} /></label>
    <div class="save"><button onclick={() => save("set_name", { name: me!.name })}>{saved === "set_name" ? "✓" : t("Save name")}</button></div>
  {/if}
  <label class="row">{t("Bio")}<textarea rows="2" bind:value={me.bio}></textarea></label>
  <div class="save"><button onclick={() => save("set_bio", { bio: me!.bio })}>{saved === "set_bio" ? "✓" : t("Save bio")}</button></div>
  {/if}

  {#if isTg(net) && privacy}
    <h3 id="privacy">{t("Privacy")}</h3>
    {#each PRIVACY as [k, name]}
      {#if privacy[k]}
        <label class="row">{t(name)}
          <select value={privacy[k].level} onchange={(e) => setPrivacy(k, e.currentTarget.value)}>
            <option value="everybody">{t("Everybody")}</option><option value="contacts">{t("My contacts")}</option><option value="nobody">{t("Nobody")}</option>
          </select>
        </label>
      {/if}
    {/each}
    <p class="muted">{t("Exceptions you set in the Telegram app stay as they are.")}</p>
  {:else if settings}
    <h3 id="privacy">{t("Privacy")}</h3>
    {#each settings as s (s.key)}
      <label class="row">{t(s.label)}
        <select value={s.value} onchange={(e) => setSetting(s, e.currentTarget.value)}>
          {#each s.options as o (o.value)}<option value={o.value}>{t(o.label)}</option>{/each}
        </select>
      </label>
    {/each}
  {/if}

  {#if sessions}
    <h3 id="sessions">{t("Active sessions")}</h3>
    {#each sessions as s (s.id)}
      <div class="session">
        <div><b>{s.app}</b>{s.current ? ` · ${t("this device")}` : ""}<br /><span class="muted">{[s.device, s.location, s.ip, s.active ? stamp(s.active, "datum") : ""].filter(Boolean).join(" · ")}</span></div>
        {#if !s.current && s.can_end !== false}<button onclick={() => end(s)}>{t("End")}</button>{/if}
      </div>
    {/each}
  {/if}

  {#if hasBlocked}
    <h3>{t("Blocked people")}</h3>
    {#each blocked ?? [] as b (b.user)}
      <div class="session"><span>{b.name}</span><button onclick={() => unblock(b)}>{t("Unblock")}</button></div>
    {:else}
      <p class="muted">{t("Nobody is blocked.")}</p>
    {/each}
  {/if}
{/if}

<style>
  h3 { margin: 16px 0 6px; font-size: 1rem; border-bottom: 1px solid var(--sep); padding-bottom: 3px; }
  .row { display: grid; grid-template-columns: 1fr 260px; align-items: center; gap: 10px; margin: 5px 0; }
  .save { display: flex; justify-content: flex-end; }
  .profile { display: flex; gap: 10px; align-items: center; }
  .profile img { width: 56px; height: 56px; border-radius: 50%; object-fit: cover; }
  .session { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 4px 0; border-bottom: 1px solid var(--sep); }
</style>
