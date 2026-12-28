<script lang="ts">
  // /whois: who someone is — photo, name, username, phone, bio, last seen, shared groups.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { store } from "../lib/store.svelte";
  import { isDc, netOfKey } from "../lib/api";
  import { t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";

  const w = store.whois as Record<string, any>;
  const net = isDc(netOfKey(store.active)) ? netOfKey(store.active) : store.tgNet();
  const photo = w.photo ? (/^https?:/.test(w.photo) ? w.photo : convertFileSrc(w.photo)) : null;

  async function openGroup(key: string) {
    store.panel = null;
    await store.addTab(key);
  }
  /** Discord: a server in common shows in the list (its folder). */
  function server(name: string) {
    const c = Object.values(store.chats).find((x) => x.server === name && x.guild);
    if (!c) return;
    store.folder = `${c.net}:g:${c.guild}`;
    store.panel = null;
  }

  async function chat() {
    store.panel = null;
    await store.openKey(await store.run<string>("open_user", null, { user: w.user }, net));
  }
</script>

<div class="whois selectable">
  <Avatar name={w.name ?? "?"} {photo} size={96} online={w.online} />
  <div class="facts">
    <h2>{w.name}{w.bot ? " (bot)" : ""}</h2>
    <dl>
      {#if w.username}<dt>{t("Username")}</dt><dd>@{w.username}</dd>{/if}
      {#if w.phone}<dt>{t("Phone number")}</dt><dd>{w.phone}</dd>{/if}
      {#if w.bio}<dt>{t("Bio")}</dt><dd class="bio">{w.bio}</dd>{/if}
      {#if w.online || w.seen}<dt>{t("Status")}</dt><dd>{w.online ? t("online") : w.seen}</dd>{/if}
      {#if w.birthdate}<dt>{t("Birthday")}</dt><dd>{w.birthdate}</dd>{/if}
      {#if w.common}
        <dt>{t("In common")}</dt>
        <dd>
          {#if w.groups?.length}
            <!-- click one to open it -->
            {#each w.groups as g, i}{#if i}, {/if}<button class="link" onclick={() => openGroup(g.key)}>{g.title}</button>{/each}
          {:else if w.servers?.length}
            {#each w.servers as s, i}{#if i}, {/if}<button class="link" onclick={() => server(s)}>{s}</button>{/each}
          {:else}{t("{n} groups", { n: w.common })}{/if}
        </dd>
      {/if}
      {#if w.contact}<dt>{t("Contact")}</dt><dd>✓</dd>{/if}
      {#if w.blocked}<dt>{t("Blocked")}</dt><dd>✓</dd>{/if}
      <dt>ID</dt><dd>{w.user}</dd>
    </dl>
    <button class="primary" onclick={chat}>{t("Private chat")}</button>
  </div>
</div>

<style>
  .whois { display: flex; gap: 16px; padding: 14px 18px; width: 520px; max-width: 90vw; }
  /* a phone: the photo above the facts */
  @media (max-width: 700px) { .whois { flex-direction: column; align-items: flex-start; } }
  h2 { margin: 0 0 8px; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 3px 14px; margin: 0 0 10px; }
  dt { color: var(--list-off); }
  dd { margin: 0; }
  .bio { white-space: pre-wrap; }
  .link { min-height: 0; border: 0; background: none; padding: 0; color: var(--link); text-decoration: underline; cursor: pointer; font: inherit; }
</style>
