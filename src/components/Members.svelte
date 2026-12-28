<script lang="ts">
  // The member list of a group, beside the conversation: role (owner, admin, bot) and
  // online status. Double-click opens a private chat; right-click for more.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { menu } from "../lib/contextmenu.svelte";
  import { isTg, netOfKey, type Member } from "../lib/api";

  /** panel: over the conversation instead of beside it (no room there) */
  let { chat, panel = false }: { chat: string; panel?: boolean } = $props();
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

  // adding someone: on the networks that can (Telegram, IRC channels)
  const net = $derived(netOfKey(base));
  const canAdd = $derived(isTg(net) || (net === "irc" && /:[#&!+]/.test(base)) || Boolean(store.facts[base]?.can_add));
  let adding = $state(false);
  let names = $state("");
  async function add() {
    let list = names.split(",").map((s) => s.trim()).filter(Boolean);
    // who is in the list already needn't be added (Telegram would refuse the whole request)
    const known = (store.members[base] ?? []);
    const inGroup = (n: string) => {
      const x = n.replace(/^@/, "").toLowerCase();
      return known.some((m) => m.name.replace(/^[~&@%+]+/, "").toLowerCase() === x || m.username?.toLowerCase() === x);
    };
    const already = list.filter(inGroup);
    list = list.filter((n) => !inGroup(n));
    if (already.length) store.flash(t("Already in the group: {list}", { list: already.join(", ") }));
    if (!list.length) { names = ""; return; }
    if (await store.done("invite", base, { names: list })) {
      store.flash(net === "irc" ? t("Invited: {list}", { list: list.join(", ") }) : t("Added: {list}", { list: list.join(", ") }));
      names = "";
      adding = false;
      store.loadMembers(base);
    }
  }

  async function dm(m: Member) {
    const key = await store.run<string>("open_user", base, { user: m.user });
    if (key && panel) store.panel = null;
    await store.openKey(key);
  }

  function context(e: MouseEvent, m: Member) {
    const items: { text: string; run: () => unknown }[] = [
      { text: t("Private chat"), run: () => dm(m) },
      { text: t("Who is {name}?", { name: m.name }), run: async () => {
        const r = await store.run<Record<string, unknown>>("whois", base, { user: m.user });
        if (r) { store.whois = r; store.panel = "whois"; }
      } },
      { text: t("Block…"), run: () => store.confirm(t("Block {name}? They can no longer send you messages.", { name: m.name }), t("Block"), async () => {
        if (await store.done("block", base, { user: m.user, on: true })) store.flash(t("{name} is blocked.", { name: m.name }));
      }, true) },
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

<aside class="members" class:panel>
  <div class="top">
    {#if !panel}<b>{t("Members")}</b>{/if} <span class="muted">({store.members[base]?.length ?? "…"})</span>
    <span class="grow"></span>
    {#if canAdd}<button class="add" class:on={adding} onclick={() => (adding = !adding)} title={t("Add someone")} aria-label={t("Add someone")}>+</button>{/if}
    {#if !panel}<button class="close" onclick={() => (store.showMembers = false)}>✕</button>{/if}
  </div>
  {#if adding}
    <!-- svelte-ignore a11y_autofocus -->
    <form class="adding" onsubmit={(e) => { e.preventDefault(); add(); }}>
      <input placeholder={t("Names or @usernames, separated by commas")} bind:value={names} autofocus onkeydown={(e) => { if (e.key === "Escape") adding = false; }} />
      <button type="submit" disabled={!names.trim()}>{t("Add")}</button>
    </form>
  {/if}
  <input placeholder={t("Filter")} bind:value={q} />
  <div class="list">
    {#each list as m (m.user)}
      <!-- a finger can't double-click or right-click: a tap opens the menu -->
      <button class="m" onclick={(e) => { if (store.mobile) context(e, m); }} ondblclick={() => { if (!store.mobile) dm(m); }} oncontextmenu={(e) => context(e, m)} title={m.username ? `@${m.username}` : m.name}>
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
  .top button { border: 0; background: none; padding: 0 4px; }
  .grow { flex: 1; }
  .top .add { font-size: 1.15em; font-weight: 600; line-height: 1; }
  .top .add.on { color: var(--accent); }
  .adding { display: flex; gap: 4px; margin: 0 6px 6px; }
  .adding input { margin: 0; flex: 1; min-width: 0; }
  input { margin: 0 6px 4px; }
  .list { overflow-y: auto; flex: 1; }
  .m { display: flex; gap: 6px; align-items: center; width: 100%; text-align: left; border: 0; border-radius: 0; background: none; padding: 2px 8px; }
  .m:hover { background: var(--strip); }
  .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .role { font-size: 0.85rem; color: var(--list-off); }
  .members.panel { border: 0; background: none; overflow: hidden !important; }
  .panel .list { min-height: 0; }
  :global(.mobile) .m { min-height: 46px; padding: 6px 12px; gap: 10px; }
  :global(.mobile) .top button { min-width: 44px; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--list-off); flex: none; }
  .dot.on { background: #2ea043; }
</style>
