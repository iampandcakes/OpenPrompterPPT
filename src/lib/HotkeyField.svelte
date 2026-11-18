<script lang="ts">
  import { createEventDispatcher, onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { acceleratorFromEvent } from "$lib/hotkeys";

  // The hotkey, for example "Ctrl+Alt+1". Use bind:value to read it.
  export let value = "";

  // Also tells the parent when the person picks or clears a key.
  const dispatch = createEventDispatcher<{ change: string }>();

  let capturing = false;
  let problem = "";

  async function start() {
    if (capturing) return;
    capturing = true;
    problem = "";
    // Switch the app's hotkeys off while you choose, so pressing a key that
    // is already in use reaches this box instead of triggering it.
    try {
      await invoke("set_hotkeys_paused", { paused: true });
    } catch (error) {
      console.warn("Could not pause hotkeys:", error);
    }
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", stop);
  }

  async function stop() {
    if (!capturing) return;
    capturing = false;
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", stop);
    try {
      await invoke("set_hotkeys_paused", { paused: false });
    } catch (error) {
      console.warn("Could not resume hotkeys:", error);
    }
  }

  function onKey(event: KeyboardEvent) {
    event.preventDefault();
    event.stopPropagation();

    if (event.key === "Escape") {
      stop();
      return;
    }
    if (event.key === "Backspace" || event.key === "Delete") {
      value = "";
      dispatch("change", value);
      stop();
      return;
    }

    const result = acceleratorFromEvent(event);
    if (result === null) return; // only a modifier so far
    if (result.problem) {
      problem = result.problem;
      return;
    }
    value = result.accelerator;
    dispatch("change", value);
    stop();
  }

  onDestroy(() => {
    stop();
  });
</script>

<span class="field">
  <button type="button" class="key" class:capturing on:click={start}>
    {#if capturing}
      Press the keys (Esc cancels, Backspace clears)
    {:else if value}
      {value}
    {:else}
      Not set. Click to choose
    {/if}
  </button>
  {#if problem}
    <span class="problem">{problem}</span>
  {/if}
</span>

<style>
  .field {
    display: inline-flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  .key {
    padding: 0.35rem 0.6rem;
    min-width: 9rem;
    text-align: left;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
    cursor: pointer;
  }
  .key.capturing {
    border-color: #9ecbff;
    color: #9ecbff;
  }
  .problem {
    color: #ff9c9c;
    font-size: 0.85em;
  }
</style>
