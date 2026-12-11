<script lang="ts">
  // A question with several answers ("which room do you mean?"): click one, or ↑/↓ and
  // Enter. Esc or the close button: none of them.
  import { store } from "../lib/store.svelte";

  const c = $derived(store.choice);
  let sel = $state(0);
  let box: HTMLDivElement | undefined = $state();
  $effect(() => { void c; sel = 0; queueMicrotask(() => box?.querySelector<HTMLButtonElement>("button")?.focus()); });

  function pick(i: number) {
    const o = c?.options[i];
    store.panel = null;
    store.choice = null;
    o?.run();
  }

  function key(e: KeyboardEvent) {
    const n = c?.options.length ?? 0;
    if (!n) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      sel = (sel + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
      box?.querySelectorAll<HTMLButtonElement>("button")[sel]?.focus();
    }
  }
</script>

{#if c}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="choose" bind:this={box} onkeydown={key}>
    <p>{c.text}</p>
    {#each c.options as o, i (i)}
      <button class="item" class:sel={i === sel} onfocus={() => (sel = i)} onclick={() => pick(i)}>
        <b>{o.text}</b>{#if o.sub}<span class="muted">{o.sub}</span>{/if}
      </button>
    {/each}
  </div>
{/if}

<style>
  /* a text of several paragraphs comes with blank lines between them */
  .choose > p { white-space: pre-line; }
  .choose { width: 460px; padding: 6px 16px 14px; display: flex; flex-direction: column; gap: 2px; }
  .item { display: flex; gap: 10px; align-items: baseline; width: 100%; text-align: left; border: 1px solid transparent; border-radius: 4px; background: none; padding: 6px 10px; }
  .item:hover, .item.sel { background: var(--select); }
  .muted { font-size: 0.92rem; }
</style>
