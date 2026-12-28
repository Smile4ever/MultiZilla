<script lang="ts">
  // A number field with its own up/down buttons and arrow keys: Servo draws
  // <input type="number"> as a plain text box (no spinner), and this way the field looks
  // and works the same in WebView2 and Servo.
  import type { HTMLInputAttributes } from "svelte/elements";

  let { value = $bindable(), ...rest }: HTMLInputAttributes = $props();
  let input: HTMLInputElement;

  function step(up: boolean) {
    // stepUp/stepDown keep to min, max and step; an empty field starts at min
    if (input.value === "" && input.min !== "") input.value = input.min;
    else if (up) input.stepUp();
    else input.stepDown();
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function keydown(e: KeyboardEvent) {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    step(e.key === "ArrowUp");
  }
</script>

<span class="number">
  <input type="number" bind:this={input} bind:value onkeydown={keydown} {...rest} />
  <span class="steps" aria-hidden="true">
    <button type="button" tabindex="-1" onclick={() => step(true)}>▲</button>
    <button type="button" tabindex="-1" onclick={() => step(false)}>▼</button>
  </span>
</span>

<style>
  .number { display: inline-flex; align-items: stretch; }
  .number input { flex: 1; min-width: 0; width: 5em; border-top-right-radius: 0; border-bottom-right-radius: 0; -moz-appearance: textfield; appearance: textfield; }
  .number input::-webkit-inner-spin-button, .number input::-webkit-outer-spin-button { -webkit-appearance: none; margin: 0; }
  .steps { display: flex; flex-direction: column; }
  .steps button { flex: 1; padding: 0 5px; font-size: 0.6em; line-height: 1; border-left: none; border-radius: 0; }
  .steps button:first-child { border-top-right-radius: 3px; border-bottom: none; }
  /* Android: two buttons beside each other that a finger can hit */
  :global(.mobile) .steps { flex-direction: row-reverse; }
  :global(.mobile) .steps button { min-width: 46px; font-size: 0.8em; border: 1px solid var(--sep); border-left: 0; border-radius: 0; }
  .steps button:last-child { border-bottom-right-radius: 3px; }
</style>
