<script lang="ts">
  import { netName } from "../lib/api";
  // The status bar: the connections (messages for you are above the input line).
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import type { NetId } from "../lib/api";

  const nets = $derived(([...store.tgNets(), ...store.dcNets(), "irc", ...store.extraPlugins.filter((p) => p.enabled).map((p) => p.id)] as NetId[]).filter((n) => store.networks.includes(n) || store.netState[n]?.text));
</script>

<footer class="status">
  {#each nets as n}
    {@const hang = store.netState[n].text === "not responding"}
    <button class="net" class:hang onclick={() => store.openPrefs(store.extraPlugins.some((p) => p.id === n) ? `plugin:${n}` : n)}
      title={hang ? t("{name} does not answer. Click to stop or restart it.", { name: netName[n] }) : `${netName[n]}: ${t(store.netState[n].text || "not connected", store.netState[n].vars)}`}>
      {#if hang}⚠{:else}<span class="dot" class:on={store.netState[n].connected}></span>{/if}
      {netName[n]}<span class="state">: {t(store.netState[n].text || "not connected", store.netState[n].vars)}</span>
    </button>
  {/each}
</footer>

<style>
  .status { display: flex; gap: 14px; align-items: center; padding: 2px 8px; background: var(--panel); border-top: 1px solid var(--sep); font-size: 0.92rem; min-height: 22px; }
  .net { border: 0; background: none; padding: 0; display: flex; gap: 5px; align-items: center; white-space: nowrap; }
  /* a phone: a dot and the name on one line; the state is in the title (and the dot) */
  @media (max-width: 700px) {
    .status { gap: 10px; overflow-x: auto; }
    .state { display: none; }
  }
  :global(.mobile) .status { padding: 0 14px; gap: 18px; scrollbar-width: none; }
  :global(.mobile) .state { display: none; }
  :global(.mobile) .net { min-height: 38px; flex: none; }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--list-off); }
  .dot.on { background: #2ea043; }
  /* a network or plugin that hangs: impossible to miss */
  .net.hang { color: #fff; background: #c62828; border-radius: 3px; padding: 0 6px; font-weight: 600; }
</style>
