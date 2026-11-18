<script lang="ts">
  // A colour that can also be "not set" (an empty text), which means the
  // normal colour. Use bind:value to read it.
  export let value = "";
  // The colour to show in the box while nothing is set.
  export let fallback = "#999999";
</script>

<span class="optional-color">
  <input
    type="color"
    value={value || fallback}
    on:input={(event) => (value = event.currentTarget.value)}
  />
  <button type="button" disabled={value === ""} on:click={() => (value = "")}>
    {value === "" ? "Normal colour" : "Reset"}
  </button>
</span>

<style>
  .optional-color {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
  }
  input[type="color"] {
    width: 3rem;
    height: 2rem;
    padding: 0;
    border: 1px solid #48484a;
    background: none;
  }
  button {
    padding: 0.3rem 0.6rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
    cursor: pointer;
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
