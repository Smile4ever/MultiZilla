<script lang="ts">
  import { netName } from "../lib/api";
  // The status bar: both connections, and short messages.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import type { NetId } from "../lib/api";

  const nets = $derived(([...store.tgNets(), "dc", "irc", ...store.extraPlugins.filter((p) => p.enabled).map((p) => p.id)] as NetId[]).filter((n) => store.networks.includes(n) || store.netState[n]?.text));
</script>

<footer class="status">
  {#each nets as n}
    {@const hang = store.netState[n].text === "not responding"}
    <button class="net" class:hang onclick={() => store.openPrefs(store.extraPlugins.some((p) => p.id === n) ? `plugin:${n}` : n)}
      title={hang ? t("{name} does not answer. Click to stop or restart it.", { name: netName[n] }) : t("Accounts")}>
      {#if hang}⚠{:else}<span class="dot" class:on={store.netState[n].connected}></span>{/if}
      {netName[n]}: {t(store.netState[n].text || "not connected", store.netState[n].vars)}
    </button>
  {/each}
  {#if store.toast}
    <span class="toast" class:error-text={store.toast.kind === "error"}>{store.toast.text}</span>
  {/if}
</footer>

<style>
  .status { display: flex; gap: 14px; align-items: center; padding: 2px 8px; background: var(--panel); border-top: 1px solid var(--sep); font-size: 0.92rem; min-height: 22px; }
  .net { border: 0; background: none; padding: 0; display: flex; gap: 5px; align-items: center; }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--list-off); }
  .dot.on { background: #2ea043; }
  /* a network or plugin that hangs: impossible to miss */
  .net.hang { color: #fff; background: #c62828; border-radius: 3px; padding: 0 6px; font-weight: 600; }
  .toast { margin-left: auto; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
