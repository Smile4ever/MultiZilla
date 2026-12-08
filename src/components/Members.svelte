<script lang="ts">
  // The member list of a group, beside the conversation: role (owner, admin, bot) and
  // online status. Double-click opens a private chat; right-click for more.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { menu } from "../lib/contextmenu.svelte";
  import type { Member } from "../lib/api";

  let { chat }: { chat: string } = $props();
  let q = $state("");
  const base = $derived(chat.split("~")[0]);
  const list = $derived(
    (store.members[base] ?? [])
      .filter((m) => !q || m.name.toLowerCase().includes(q.toLowerCase()))
      .sort((a, b) => rank(a) - rank(b) || Number(b.online) - Number(a.online) || a.name.localeCompare(b.name)),
  );
  const roles: Record<string, string> = { owner: /* i18n */ "owner", admin: /* i18n */ "admin", restricted: /* i18n */ "restricted", banned: /* i18n */ "banned" };
  const admin = $derived(["owner", "admin"].includes(store.facts[base]?.role ?? ""));

  // shown by itself when you open a group: load the list once, without an error if it can't
  $effect(() => {
    if (!store.members[base]) store.loadMembers(base, "", true);
  });

  function rank(m: Member) {
    return m.role === "owner" ? 0 : m.role === "admin" ? 1 : m.bot ? 3 : 2;
  }

  async function dm(m: Member) {
    await store.openKey(await store.run<string>("open_user", base, { user: m.user }));
  }

  function context(e: MouseEvent, m: Member) {
    const items: { text: string; run: () => unknown }[] = [
      { text: t("Private chat"), run: () => dm(m) },
      { text: t("Who is {name}?", { name: m.name }), run: async () => {
        const r = await store.run<Record<string, unknown>>("whois", base, { user: m.user });
        if (r) { store.whois = r; store.panel = "whois"; }
      } },
    ];
    if (admin) {
      for (const [op, label] of [["op", t("Make admin")], ["deop", t("Remove as admin")], ["kick", t("Remove from group")], ["ban", t("Ban")]] as const)
        items.push({ text: label, run: () => store.confirm(t("{action}: {name}?", { action: label, name: m.name }), t("Yes"), async () => {
          if (await store.done(op, base, { user: m.user })) store.loadMembers(base);
        }, op === "kick" || op === "ban") });
    }
    menu(e, items);
  }
</script>

<aside class="members">
  <div class="top">
    <b>{t("Members")}</b> <span class="muted">({store.members[base]?.length ?? "…"})</span>
    <button onclick={() => (store.showMembers = false)}>✕</button>
  </div>
  <input placeholder={t("Filter")} bind:value={q} />
  <div class="list">
    {#each list as m (m.user)}
      <button class="m" ondblclick={() => dm(m)} oncontextmenu={(e) => context(e, m)} title={m.username ? `@${m.username}` : m.name}>
        <span class="dot" class:on={m.online}></span>
        <span class="name">{m.role === "owner" || m.role === "admin" ? "@" : ""}{m.name}</span>
        {#if roles[m.role]}<span class="role">{t(roles[m.role])}</span>{:else if m.bot}<span class="role">bot</span>{/if}
      </button>
    {/each}
  </div>
</aside>

<style>
  .members { width: 200px; border-left: 1px solid var(--sep); background: var(--list-bg); display: flex; flex-direction: column; min-height: 0; }
  .top { display: flex; align-items: center; gap: 4px; padding: 6px 8px; }
  .top button { margin-left: auto; border: 0; background: none; padding: 0 4px; }
  input { margin: 0 6px 4px; }
  .list { overflow-y: auto; flex: 1; }
  .m { display: flex; gap: 6px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 2px 8px; }
  .m:hover { background: var(--strip); }
  .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .role { font-size: 11px; color: var(--list-off); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--list-off); flex: none; }
  .dot.on { background: #2ea043; }
</style>
