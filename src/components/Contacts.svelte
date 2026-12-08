<script lang="ts">
  // Google Contacts: import an export (contacts.google.com › Export › Google CSV or vCard).
  // Contacts are linked to your Telegram friends: the header then shows the address,
  // birthday, work and e-mail address.
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { store, MAP } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { api } from "../lib/api";
  import { parseContacts } from "../lib/contacts";

  const linked = $derived(Object.keys(store.links).length);
  const withAddress = $derived(store.contacts.filter((c) => c.addresses.length).length);

  async function importFile() {
    const path = await openDialog({ filters: [{ name: t("Google Contacts export"), extensions: ["csv", "vcf"] }] });
    if (!path) return;
    try {
      const list = parseContacts(await api.readText(String(path)));
      if (!list.length) throw new Error(t("No contacts in this file."));
      await api.storeSet("contacts", list);
      store.contacts = list;
      await store.linkContacts();
      store.info(t("{n} contacts imported, {m} linked to a Telegram friend.", { n: list.length, m: Object.keys(store.links).length }));
    } catch (e) {
      store.error(String((e as Error).message ?? e));
    }
  }

  function remove() {
    store.confirm(t("Remove the imported contacts from MultiZilla? Your Google account doesn't change."), t("Remove"), async () => {
      await api.storeSet("contacts", null);
      await api.storeSet("geocache", null);
      store.contacts = [];
      store.links = {};
    }, true);
  }
</script>

<div class="contacts">
  <ol>
    <li>{t("Go to contacts.google.com, choose Export and then Google CSV or vCard.")}</li>
    <li>{t("Import that file here.")}</li>
  </ol>
  <p>{t("{n} contacts, {m} linked to a Telegram friend, {a} with an address.", { n: store.contacts.length, m: linked, a: withAddress })}</p>
  <div class="buttons">
    <button class="primary" onclick={importFile}>{t("Import Google Contacts…")}</button>
    <button onclick={() => { store.panel = null; store.addTab(MAP); }} disabled={!withAddress}>{t("Friends map")}</button>
    <button onclick={remove} disabled={!store.contacts.length}>{t("Remove imported contacts…")}</button>
  </div>
  <p class="muted">{t("Contacts are linked by phone number, or otherwise by name if that name occurs only once. They are kept in contacts.json in the settings folder.")}</p>
</div>

<style>
  .contacts { width: 520px; max-width: 90vw; padding: 10px 16px 14px; }
  .buttons { display: flex; gap: 6px; flex-wrap: wrap; }
</style>
