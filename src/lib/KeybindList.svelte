<script lang="ts">
  // The list of keyboard shortcuts, with a box to change each one, a way to
  // put one back, and export / import of the whole set.
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import HotkeyField from "$lib/HotkeyField.svelte";

  // Only the shortcuts that differ from the standard ones are kept here.
  // An empty text means "no key for this".
  export let keybinds: Record<string, string> = {};
  // The clicker button's key, so a clash with it can be pointed out.
  export let clickerKey = "";

  type Row = { id: string; name: string; standard: string };
  let rows: Row[] = [];
  let message = "";

  onMount(async () => {
    try {
      rows = await invoke<Row[]>("get_keybinds");
    } catch (error) {
      message = "Could not load the list of shortcuts: " + String(error);
    }
  });

  function effective(row: Row, saved: Record<string, string>): string {
    return row.id in saved ? saved[row.id] : row.standard;
  }

  function change(row: Row, key: string) {
    const next = { ...keybinds };
    if (key === row.standard) delete next[row.id];
    else next[row.id] = key;
    keybinds = next;
  }

  function putBack(row: Row) {
    const next = { ...keybinds };
    delete next[row.id];
    keybinds = next;
  }

  function putAllBack() {
    keybinds = {};
  }

  // For each key, the names of everything using it (so clashes show up).
  let users: Record<string, string[]> = {};
  $: {
    const found: Record<string, string[]> = {};
    for (const row of rows) {
      const key = effective(row, keybinds).toLowerCase();
      if (key) (found[key] ||= []).push(row.name);
    }
    if (clickerKey) (found[clickerKey.toLowerCase()] ||= []).push("Clicker button");
    users = found;
  }

  function clash(row: Row, saved: Record<string, string>, table: Record<string, string[]>): string {
    const key = effective(row, saved).toLowerCase();
    const others = (table[key] ?? []).filter((name) => name !== row.name);
    return others.length > 0 ? "Also used by: " + others.join(", ") : "";
  }

  async function transfer(command: "export_json" | "import_json") {
    message = "";
    try {
      message = await invoke<string>(command, { kind: "keybinds" });
    } catch (error) {
      message = String(error);
    }
  }
</script>

<div class="keys">
  <ul>
    {#each rows as row (row.id)}
      <li>
        <span class="name">{row.name}</span>
        <HotkeyField
          value={effective(row, keybinds)}
          on:change={(event) => change(row, event.detail)}
        />
        <button
          type="button"
          class="small"
          disabled={!(row.id in keybinds)}
          on:click={() => putBack(row)}
          title={"Standard: " + row.standard}
        >
          Standard
        </button>
        {#if clash(row, keybinds, users)}
          <span class="clash">{clash(row, keybinds, users)}</span>
        {/if}
      </li>
    {/each}
  </ul>

  <div class="buttons">
    <button type="button" on:click={putAllBack}>Put every shortcut back to standard</button>
    <button type="button" on:click={() => transfer("export_json")}>Export shortcuts...</button>
    <button type="button" on:click={() => transfer("import_json")}>Import shortcuts...</button>
  </div>
  {#if message}
    <p class="message">{message}</p>
  {/if}
</div>

<style>
  ul {
    list-style: none;
    margin: 0 0 0.8rem;
    padding: 0;
  }
  li {
    display: grid;
    grid-template-columns: 1fr auto auto;
    align-items: center;
    gap: 0.3rem 0.6rem;
    padding: 0.35rem 0;
    border-bottom: 1px solid #2c2c2e;
  }
  .clash {
    grid-column: 1 / -1;
    color: #ffb199;
    font-size: 0.85em;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }
  button {
    padding: 0.4rem 0.8rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
    cursor: pointer;
  }
  button:hover:not(:disabled) {
    background: #3a3a3c;
  }
  button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .small {
    padding: 0.25rem 0.5rem;
    font-size: 0.85em;
  }
  .message {
    margin: 0.6rem 0 0;
    color: #9ecbff;
  }
</style>
