<script lang="ts">
  import { allGlobal, withScope } from "$lib/settings";

  // The settings this switch controls, for example ["mirrorX", "mirrorY"].
  export let keys: string[];
  // The list of settings presets leave alone. Use bind:globalKeys.
  export let globalKeys: string[];

  $: isGlobalNow = allGlobal(globalKeys, keys);

  function toggle() {
    globalKeys = withScope(globalKeys, keys, !isGlobalNow);
  }
</script>

<button
  type="button"
  class="scope"
  class:global={isGlobalNow}
  title={isGlobalNow
    ? "Loading a preset leaves this alone. Click to save it separately in each preset."
    : "Each preset remembers its own. Click to make it the same in every preset."}
  on:click={toggle}
>
  {isGlobalNow ? "Same in every preset" : "Saved per preset"}
</button>

<style>
  .scope {
    padding: 0.1rem 0.6rem;
    background: #2c2c2e;
    color: #c8c8cc;
    border: 1px solid #48484a;
    border-radius: 999px;
    font: inherit;
    font-size: 0.8em;
    cursor: pointer;
  }
  .scope.global {
    color: #9ecbff;
    border-color: #4a6f96;
  }
  .scope:hover {
    background: #3a3a3c;
  }
</style>
