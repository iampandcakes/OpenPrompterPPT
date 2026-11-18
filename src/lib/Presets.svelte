<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import HotkeyField from "$lib/HotkeyField.svelte";
  import { isGlobal, PRESETTABLE_KEYS, SETTING_LABELS } from "$lib/settings";
  import type { Settings } from "$lib/settings";

  // The settings as they are right now, so "Save current settings here"
  // has something to store.
  export let settings: Settings;

  type Preset = {
    id: string;
    name: string;
    hotkey: string; // for example "Ctrl+Alt+1"
    osc: string; // for example "/show/speaker-one"
    settings: Record<string, unknown>;
  };

  type PresetFile = {
    version: number;
    activeId: string; // the preset that was loaded last
    presets: Preset[];
  };

  const MAX_PRESETS = 100;

  let file: PresetFile = { version: 1, activeId: "", presets: [] };
  let loaded = false;
  let warnings: string[] = [];
  let message = "";
  let confirmDeleteId = "";
  let bulkKey = "fontSize";
  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  let confirmTimer: ReturnType<typeof setTimeout> | undefined;

  function newId(): string {
    return "p" + Date.now().toString(36) + Math.random().toString(36).slice(2, 6);
  }

  // Tidies up whatever was read from the file, so missing pieces do no harm.
  function normalise(raw: unknown): PresetFile {
    const out: PresetFile = { version: 1, activeId: "", presets: [] };
    if (!raw || typeof raw !== "object") return out;
    const data = raw as Record<string, unknown>;
    if (typeof data.activeId === "string") out.activeId = data.activeId;
    if (Array.isArray(data.presets)) {
      for (const item of data.presets as Record<string, unknown>[]) {
        if (!item || typeof item !== "object") continue;
        out.presets.push({
          id: typeof item.id === "string" && item.id ? item.id : newId(),
          name: typeof item.name === "string" ? item.name : "Preset",
          hotkey: typeof item.hotkey === "string" ? item.hotkey : "",
          osc: typeof item.osc === "string" ? item.osc : "",
          settings:
            item.settings && typeof item.settings === "object"
              ? (item.settings as Record<string, unknown>)
              : {},
        });
      }
    }
    return out;
  }

  async function saveNow() {
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = undefined;
    try {
      warnings = await invoke<string[]>("save_presets", { presets: file });
    } catch (error) {
      message = "Could not save the presets: " + String(error);
    }
  }

  // Saves shortly after the last change, so typing a name does not save
  // on every letter.
  function queueSave() {
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(saveNow, 300);
  }

  // Save whenever the list changes (once it has been loaded).
  $: if (loaded) {
    file;
    queueSave();
  }

  async function load(preset: Preset) {
    // Make sure the app has the latest list before it looks for this preset.
    await saveNow();
    try {
      await invoke("load_preset", { id: preset.id });
      message = "";
    } catch (error) {
      message = String(error);
    }
  }

  function saveHere(preset: Preset) {
    preset.settings = { ...settings };
    file = file;
    message = 'Stored the current settings in "' + preset.name + '".';
  }

  function addPreset() {
    if (file.presets.length >= MAX_PRESETS) return;
    const number = file.presets.length + 1;

    // The first ten presets get Ctrl+Alt+1 to 9, then 0, if those are free.
    let hotkey = "";
    if (number <= 10) {
      hotkey = "Ctrl+Alt+" + (number === 10 ? "0" : String(number));
      if (file.presets.some((p) => p.hotkey === hotkey)) hotkey = "";
    }

    file.presets = [
      ...file.presets,
      {
        id: newId(),
        name: "Preset " + number,
        hotkey: hotkey,
        osc: "",
        settings: { ...settings },
      },
    ];
    message = "";
  }

  // Asks to be clicked twice, so one stray click never deletes a preset.
  function remove(preset: Preset) {
    if (file.presets.length <= 1) {
      message = "There has to be at least one preset.";
      return;
    }
    if (confirmDeleteId !== preset.id) {
      confirmDeleteId = preset.id;
      if (confirmTimer) clearTimeout(confirmTimer);
      confirmTimer = setTimeout(() => {
        confirmDeleteId = "";
      }, 3000);
      return;
    }
    confirmDeleteId = "";
    file.presets = file.presets.filter((p) => p.id !== preset.id);
    message = "";
  }

  // Copies the current value of one setting into every preset.
  // Settings that belong together are copied together.
  const BULK_GROUPS: Record<string, { label: string; keys: string[] }> = {
    "group:mirror": {
      label: "Mirroring (flip left/right and top/bottom)",
      keys: ["mirrorX", "mirrorY"],
    },
  };

  function copyToAll() {
    const group = BULK_GROUPS[bulkKey];
    const keys = group ? group.keys : [bulkKey];
    const label = group ? group.label : SETTING_LABELS[bulkKey as keyof Settings];
    for (const preset of file.presets) {
      const changed = { ...preset.settings };
      for (const key of keys) {
        changed[key] = (settings as Record<string, unknown>)[key];
      }
      preset.settings = changed;
    }
    file = file;
    message = '"' + label + '" is now saved the same in all ' + file.presets.length + " presets.";
    if (keys.some((key) => isGlobal(settings.globalKeys, key))) {
      message +=
        " It is also set to be the same in every preset, so loading a preset leaves it alone.";
    }
    // Save straight away, so a preset loaded right after sees the change.
    saveNow();
  }

  async function transfer(command: string, kind: string) {
    try {
      message = await invoke<string>(command, { kind });
    } catch (error) {
      message = String(error);
    }
  }

  onMount(() => {
    invoke("get_presets").then((raw) => {
      file = normalise(raw);
      loaded = true;
    });

    const unlisteners = [
      // A preset was loaded (by a hotkey, OSC or the Load button).
      listen<string>("presets-active", (event) => {
        file.activeId = event.payload;
        file = file;
      }),
      // A presets file was imported.
      listen<unknown>("presets-replaced", (event) => {
        file = normalise(event.payload);
      }),
    ];

    return () => {
      for (const unlisten of unlisteners) {
        unlisten.then((fn) => fn());
      }
    };
  });
</script>

<div class="presets">
  {#if warnings.length > 0}
    <div class="warning">
      <strong>Some hotkeys could not be set:</strong>
      {#each warnings as warning}
        <div>{warning}</div>
      {/each}
    </div>
  {/if}

  {#each file.presets as preset, index (preset.id)}
    <div class="preset" class:active={preset.id === file.activeId}>
      <div class="heading">
        <span class="number">{index + 1}</span>
        <input class="name" type="text" placeholder="Name" bind:value={preset.name} />
        {#if preset.id === file.activeId}
          <span class="badge">Last loaded</span>
        {/if}
      </div>
      <div class="buttons">
        <button type="button" on:click={() => load(preset)}>Load</button>
        <button type="button" on:click={() => saveHere(preset)}>
          Save current settings here
        </button>
        <button type="button" class="danger" on:click={() => remove(preset)}>
          {confirmDeleteId === preset.id ? "Click again to delete" : "Delete"}
        </button>
      </div>
      <div class="row">
        <span class="label">Hotkey</span>
        <HotkeyField bind:value={preset.hotkey} />
      </div>
      <label class="row">
        <span class="label">OSC address</span>
        <input
          type="text"
          placeholder="Optional, for example /show/speaker-one"
          bind:value={preset.osc}
        />
      </label>
      <div class="hint">/prompter/preset/{index + 1} also loads this preset.</div>
    </div>
  {/each}

  <button
    type="button"
    class="add"
    on:click={addPreset}
    disabled={file.presets.length >= MAX_PRESETS}
  >
    + Add a preset ({file.presets.length} of {MAX_PRESETS})
  </button>

  <div class="bulk">
    <span class="label">Change one setting in every preset</span>
    <div class="bulk-row">
      <select bind:value={bulkKey}>
        <option value="group:mirror">{BULK_GROUPS["group:mirror"].label}</option>
        {#each PRESETTABLE_KEYS as key}
          <option value={key}>{SETTING_LABELS[key as keyof Settings]}</option>
        {/each}
      </select>
      <button type="button" on:click={copyToAll}>Copy my current value into all presets</button>
    </div>
  </div>

  <div class="transfer">
    <button type="button" on:click={() => transfer("export_json", "presets")}>
      Export presets...
    </button>
    <button type="button" on:click={() => transfer("import_json", "presets")}>
      Import presets...
    </button>
    <button type="button" on:click={() => transfer("export_json", "settings")}>
      Export settings...
    </button>
    <button type="button" on:click={() => transfer("import_json", "settings")}>
      Import settings...
    </button>
  </div>

  {#if message}
    <p class="message">{message}</p>
  {/if}
</div>

<style>
  .presets {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }
  .preset {
    padding: 0.7rem 0.8rem;
    background: #232325;
    border: 1px solid #3a3a3c;
    border-radius: 6px;
  }
  .preset.active {
    border-color: #9ecbff;
  }
  .heading {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-bottom: 0.5rem;
  }
  .number {
    min-width: 1.6rem;
    padding: 0.1rem 0;
    text-align: center;
    background: #3a3a3c;
    border-radius: 999px;
    font-size: 0.85em;
  }
  .name {
    flex: 1;
  }
  .badge {
    font-size: 0.75em;
    color: #9ecbff;
    white-space: nowrap;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin-bottom: 0.6rem;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-bottom: 0.4rem;
  }
  .label {
    min-width: 6rem;
    color: #aaaaaa;
  }
  .row input[type="text"] {
    flex: 1;
  }
  .hint {
    color: #8a8a8e;
    font-size: 0.85em;
  }
  input[type="text"] {
    padding: 0.35rem 0.5rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
  }
  button {
    padding: 0.35rem 0.7rem;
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
    opacity: 0.5;
    cursor: default;
  }
  .danger:hover:not(:disabled) {
    background: #5a2a2a;
  }
  .add {
    align-self: flex-start;
  }
  .bulk {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }
  .bulk-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }
  select {
    padding: 0.35rem 0.5rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
  }
  .transfer {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }
  .message {
    margin: 0;
    color: #c8c8cc;
  }
  .warning {
    padding: 0.5rem 0.7rem;
    background: #3a2a2a;
    border: 1px solid #6a3a3a;
    border-radius: 6px;
    color: #ffb4b4;
  }
</style>
