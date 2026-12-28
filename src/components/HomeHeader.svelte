<script lang="ts">
  // The header of MultiZilla's own tab: MultiZilla's version, then every plugin in use with
  // its version, whether it is connected and as whom. A click opens its Preferences page.
  import { isDc, isTg, netName, type NetId, type PluginInfo } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";

  type Chip = { net: NetId; name: string; version: string; who: string; page: string; state: "on" | "wait" | "off" | "feature"; tip: string };

  function chip(net: NetId, p: PluginInfo, page: string): Chip {
    const s = store.netState[net];
    const state = s?.connected ? "on" : p.running ? "wait" : "off";
    const status = s?.text ? t(s.text, s.vars) : p.running ? t("starting…") : t("not connected");
    const name = netName[net] ?? p.name;
    return { net, name, version: p.version, who: store.identity[net]?.name ?? "", page, state, tip: `${name} ${p.version} — ${status}` };
  }

  const chips = $derived.by(() => {
    const out: Chip[] = [];
    const on = store.plugins.filter((p) => p.enabled);
    const tg = on.find((p) => p.id === "tg");
    // a chip per Telegram account (one program serves them all)
    if (tg) for (const n of store.tgNets().length ? store.tgNets() : ["tg" as NetId]) out.push(chip(n, tg, n));
    for (const p of on.filter((x) => x.type !== "feature" && !isTg(x.id))) {
      out.push(chip(p.id, p, isDc(p.id) || p.id === "irc" ? p.id : `plugin:${p.id}`));
    }
    for (const p of on.filter((x) => x.type === "feature")) {
      out.push({ net: p.id, name: p.name, version: p.version, who: "", page: `plugin:${p.id}`, state: "feature", tip: `${p.name} ${p.version} — ${t("extra functionality")}` });
    }
    return out;
  });
</script>

<header class="home">
  <b>MultiZilla</b><span class="ver">{store.version}</span>
  {#if store.demo}<span class="demo">{t("demo mode: made-up chats")}</span>{/if}
  <div class="chips">
    {#each chips as c (c.net)}
      <button class="chip" title={c.tip} onclick={() => store.openPrefs(c.page)}>
        {#if c.state === "feature"}<span class="puzzle" aria-hidden="true">⚙</span>{:else}<span class="dot {c.state}"></span>{/if}
        <span class="name">{c.name}</span>{#if c.version}<span class="ver">{c.version}</span>{/if}
        {#if c.who}<span class="who">{c.who}</span>{/if}
      </button>
    {/each}
  </div>
</header>

<style>
  .home { padding: 6px 12px; background: var(--header-bg); border-bottom: 1px solid var(--sep); display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .ver { color: var(--list-off); font-size: 0.85em; margin-left: 4px; }
  .demo { background: var(--attention); padding: 0 6px; border-radius: 3px; }
  .chips { display: flex; gap: 6px; flex-wrap: wrap; margin-left: 6px; }
  .chip {
    display: inline-flex; align-items: center; gap: 4px; padding: 1px 8px; border: 1px solid var(--sep); border-radius: 10px;
    background: var(--list-bg); color: var(--list-fg); font-size: 0.9em;
  }
  :global(.mobile) .home > b, :global(.mobile) .home > .ver { display: none; }
  :global(.mobile) .chips { margin-left: 0; }
  :global(.mobile) .chip { min-height: 36px; border-radius: 18px; padding: 1px 12px; }
  .chip:hover { background: var(--strip); }
  .chip .ver { margin-left: 0; }
  .who { color: var(--list-off); }
  .who::before { content: "· "; }
  .dot { display: inline-block; width: 8px; height: 8px; border-radius: 50%; background: var(--list-off); }
  .dot.on { background: #2ea043; }
  .dot.wait { background: #d29922; }
  .puzzle { font-size: 0.9em; color: var(--list-off); }
</style>
