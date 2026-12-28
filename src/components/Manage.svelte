<script lang="ts">
  // Managing a group or channel: name, description, photo (plugin.json "can": "group_photo"),
  // invite link, adding people, and the members (make admin, remove, ban).
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { isTg } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  const chat = store.managing!;
  const c = store.chats[chat];
  let title = $state(c?.title ?? "");
  let description = $state(store.facts[chat]?.description ?? "");
  let link = $state(store.facts[chat]?.link ?? "");
  let invite = $state("");
  let q = $state("");
  if (!store.members[chat]) store.loadMembers(chat);
  const members = $derived((store.members[chat] ?? []).filter((m) => !q || m.name.toLowerCase().includes(q.toLowerCase())));

  async function saveTitle() {
    if (await store.done("title", chat, { text: title })) store.flash(t("New name: {name}", { name: title }));
  }
  async function saveDesc() {
    if (await store.done("topic", chat, { text: description })) { store.flash(t("The description is changed.")); store.loadInfo(chat); }
  }
  async function photo() {
    const picked = await openDialog({ filters: [{ name: t("Pictures"), extensions: ["jpg", "jpeg", "png", "webp", "gif", "bmp"] }] });
    if (picked && (await store.done("set_photo", chat, { path: String(picked) }))) store.flash(t("The group photo is changed."));
  }
  async function newLink() {
    const l = await store.run<string>("invite_link", chat);
    if (l) link = l;
  }
  async function add() {
    const names = invite.split(",").map((s) => s.trim()).filter(Boolean);
    if (names.length && (await store.done("invite", chat, { names }))) {
      invite = "";
      store.loadMembers(chat);
    }
  }
  function act(op: string, user: string, name: string, label: string) {
    store.confirm(t("{action}: {name}?", { action: label, name }), t("Yes"), async () => {
      if (await store.done(op, chat, { user })) store.loadMembers(chat);
    }, op === "kick" || op === "ban");
  }
</script>

<div class="manage">
  <label>{t("Name")} <span class="row"><input bind:value={title} /><button onclick={saveTitle}>{t("Save")}</button></span></label>
  <label>{t("Description")} <span class="row"><textarea rows="2" bind:value={description}></textarea><button onclick={saveDesc}>{t("Save")}</button></span></label>
  {#if c && store.pluginCan(c.net, "group_photo")}<label>{t("Group photo")} <span class="row"><button onclick={photo}>{t("Choose a picture…")}</button></span></label>{/if}
  <label>{t("Invite link")} <span class="row"><input readonly value={link} /><button onclick={() => navigator.clipboard.writeText(link)} disabled={!link}>{t("Copy")}</button><button onclick={newLink}>{t("New link")}</button></span></label>
  <label>{t("Add people (names or @usernames, separated by commas)")} <span class="row"><input bind:value={invite} /><button onclick={add}>{t("Add")}</button></span></label>
  <h3>{t("Members")} <input placeholder={t("Filter")} bind:value={q} /></h3>
  <div class="list">
    {#each members as m (m.user)}
      <div class="m">
        <span class="name">{m.name} <span class="muted">{m.role !== "member" ? m.role : ""}</span></span>
        {#if m.role !== "owner"}
          {#if isTg(c?.net)}{#if m.role === "admin"}<button onclick={() => act("deop", m.user, m.name, t("Remove as admin"))}>{t("No admin")}</button>{:else}<button onclick={() => act("op", m.user, m.name, t("Make admin"))}>{t("Admin")}</button>{/if}{/if}
          <button onclick={() => act("kick", m.user, m.name, t("Remove from group"))}>{t("Remove")}</button>
          <button onclick={() => act("ban", m.user, m.name, t("Ban"))}>{t("Ban")}</button>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .manage { width: 600px; max-width: 92vw; max-height: 80vh; overflow-y: auto; padding: 10px 14px; display: flex; flex-direction: column; gap: 8px; }
  label { display: flex; flex-direction: column; gap: 3px; }
  .row { display: flex; gap: 4px; }
  .row input, .row textarea { flex: 1; }
  h3 { display: flex; justify-content: space-between; align-items: center; margin: 8px 0 0; font-size: 1rem; }
  .list { max-height: 34vh; overflow-y: auto; }
  .m { display: flex; gap: 4px; align-items: center; padding: 2px 0; border-bottom: 1px solid var(--sep); }
  .m .name { flex: 1; }
  /* Android: the buttons under the name, they don't fit beside it */
  :global(.mobile) .m { flex-wrap: wrap; padding: 6px 0; }
  :global(.mobile) .m .name { flex-basis: 100%; }
  :global(.mobile) .m button { padding: 0 14px; }
  .m button { padding: 0 8px; font-size: 0.92rem; }
</style>
