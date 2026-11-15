<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import Presets from "$lib/Presets.svelte";
  import HotkeyField from "$lib/HotkeyField.svelte";
  import {
    DEFAULTS,
    FONT_CHOICES,
    fontStack,
    loadSettings,
    mergeSettings,
    saveSettings,
  } from "$lib/settings";
  import type { Settings } from "$lib/settings";
  import { loadFolderFonts } from "$lib/fonts";

  let settings: Settings = { ...DEFAULTS };
  let loaded = false;
  let saveError = "";
  let hotkeyWarnings: string[] = [];
  let folderFonts: string[] = [];
  let fontFolders: string[] = [];
  let saveTimer: ReturnType<typeof setTimeout> | undefined;

  function queueSave(value: Settings) {
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveSettings(value)
        .then(async () => {
          saveError = "";
          // Check whether the clicker key (or any hotkey) could be set.
          hotkeyWarnings = await invoke<string[]>("get_hotkey_warnings");
        })
        .catch((error) => {
          saveError = String(error);
        });
    }, 150);
  }

  $: if (loaded) queueSave(settings);

  // Keep the settings window on top, or not, as chosen in the Window section.
  function applyOnTop(on: boolean) {
    invoke("set_settings_on_top", { on }).catch(() => {});
  }
  $: if (loaded) applyOnTop(settings.settingsOnTop);

  // Flips this window like the teleprompter, if that option is on.
  let mirrorStyle = "";
  $: mirrorStyle = settings.mirrorSettingsWindow
    ? "transform: scale(" +
      (settings.mirrorX ? -1 : 1) +
      ", " +
      (settings.mirrorY ? -1 : 1) +
      ");"
    : "";

  function resetAll() {
    settings = { ...DEFAULTS };
  }

  onMount(() => {
    loadSettings().then((value) => {
      settings = value;
      loaded = true;
    });
    loadFolderFonts().then((result) => {
      folderFonts = result.families;
      fontFolders = result.folders;
    });

    // A preset (or an imported settings file) replaced the settings.
    const unlisten = listen<unknown>("settings-replaced", (event) => {
      settings = mergeSettings(event.payload);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  });
</script>

<main style={mirrorStyle}>
  <h1>Teleprompter settings</h1>
  <p class="note">Changes apply to the teleprompter straight away.</p>
  {#if saveError}
    <p class="error">Could not save: {saveError}</p>
  {/if}

  <section>
    <h2>Presets</h2>
    <p class="note">
      A preset remembers all your settings, such as text, colours and look
      ahead, so you can switch with one key press or one OSC message. Press
      Ctrl+Alt+1 for the first preset, 2 for the second, and so on. In
      Companion, the path /prompter/preset/1 loads the first preset, and
      /prompter/preset/2 the second.
    </p>
    <Presets {settings} />
  </section>

  <section>
    <h2>Text</h2>
    <label>
      <span>Font</span>
      <select bind:value={settings.fontFamily}>
        {#if folderFonts.length > 0}
          <optgroup label="From your fonts folder">
            {#each folderFonts as name}
              <option value={name}>{name}</option>
            {/each}
          </optgroup>
        {/if}
        <optgroup label="Built into Windows">
          {#each FONT_CHOICES as name}
            <option value={name}>{name}</option>
          {/each}
        </optgroup>
      </select>
    </label>
    <label>
      <span>Other installed font</span>
      <input
        type="text"
        placeholder="Type a font name (optional)"
        bind:value={settings.customFont}
      />
    </label>
    <p class="note">
      To add fonts, put .woff2, .woff, .otf or .ttf files in a fonts folder
      (subfolders are fine) and restart the app. Looked for in:
      {#each fontFolders as folder}
        <code>{folder}</code>
      {/each}
    </p>
    <div class="preview" style="background: {settings.backgroundColor}">
      <div
        style="font-family: {fontStack(settings)}; font-size: {settings.fontSize}px; line-height: {settings.lineHeight}; color: {settings.textColor}; opacity: {settings.textOpacity / 100}"
      >
        <p>The quick brown fox jumps over the lazy dog.</p>
        <p>Pack my box with five dozen liquor jugs. 0123456789</p>
      </div>
    </div>
    <p class="note">The preview uses your real text size and line spacing.</p>
    <label>
      <span>Text size <em>{settings.fontSize}px</em></span>
      <input type="range" min="16" max="120" step="1" bind:value={settings.fontSize} />
    </label>
    <label>
      <span>Text opacity <em>{settings.textOpacity}%</em></span>
      <input type="range" min="10" max="100" step="1" bind:value={settings.textOpacity} />
    </label>
    <label>
      <span>Line spacing <em>{settings.lineHeight}</em></span>
      <input type="range" min="1" max="2.5" step="0.05" bind:value={settings.lineHeight} />
    </label>
    <label>
      <span>Left margin <em>{settings.marginLeft}px</em></span>
      <input type="range" min="0" max="200" step="2" bind:value={settings.marginLeft} />
    </label>
    <label>
      <span>Right margin <em>{settings.marginRight}px</em></span>
      <input type="range" min="0" max="200" step="2" bind:value={settings.marginRight} />
    </label>
    <label>
      <span>Text colour</span>
      <input type="color" bind:value={settings.textColor} />
    </label>
    <label>
      <span>Background colour</span>
      <input type="color" bind:value={settings.backgroundColor} />
    </label>
    <label>
      <span>Background window opacity <em>{settings.backgroundOpacity}%</em></span>
      <input type="range" min="0" max="100" step="1" bind:value={settings.backgroundOpacity} />
    </label>
  </section>

  <section>
    <h2>Mirroring</h2>
    <label class="check">
      <input type="checkbox" bind:checked={settings.mirrorX} />
      <span>Flip left and right</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.mirrorY} />
      <span>Flip top and bottom</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.mirrorSettingsWindow} />
      <span>Also flip this settings window the same way</span>
    </label>
    <p class="note">Turn on both to turn everything upside down.</p>
  </section>

  <section>
    <h2>Reading line</h2>
    <label class="check">
      <input type="checkbox" bind:checked={settings.bandEnabled} />
      <span>Show a highlight band behind one line</span>
    </label>
    <label>
      <span>Band position <em>{settings.bandPosition}% from the top</em></span>
      <input type="range" min="0" max="90" step="1" bind:value={settings.bandPosition} />
    </label>
    <label>
      <span>Band width <em>{settings.bandWidth}% of the window</em></span>
      <input type="range" min="10" max="100" step="1" bind:value={settings.bandWidth} />
    </label>
    <label>
      <span>Band colour</span>
      <input type="color" bind:value={settings.bandColor} />
    </label>
    <label>
      <span>Band strength <em>{settings.bandOpacity}%</em></span>
      <input type="range" min="0" max="100" step="1" bind:value={settings.bandOpacity} />
    </label>
    <label>
      <span>Band height scale <em>{settings.bandHeightScale.toFixed(2)}x</em></span>
      <input type="range" min="0.8" max="3.0" step="0.05" bind:value={settings.bandHeightScale} />
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.dimOutside} />
      <span>Dim the text above and below the line</span>
    </label>
    <label>
      <span>Dimming <em>{settings.dimAmount}%</em></span>
      <input type="range" min="0" max="95" step="1" bind:value={settings.dimAmount} />
    </label>
  </section>

  <section>
    <h2>Scrolling</h2>
    <label>
      <span>Starting speed <em>level {settings.defaultSpeed}</em></span>
      <input type="range" min="1" max="30" step="1" bind:value={settings.defaultSpeed} />
    </label>
    <label>
      <span>Nudge distance <em>{settings.nudge}px</em></span>
      <input type="range" min="20" max="600" step="10" bind:value={settings.nudge} />
    </label>
    <label>
      <span>Nudge smoothness <em>{settings.nudgeSmoothing}</em></span>
      <input type="range" min="1" max="20" step="1" bind:value={settings.nudgeSmoothing} />
    </label>
    <p class="note">A lower smoothness number gives a softer, longer glide.</p>
  </section>

  <section>
    <h2>Clicker button</h2>
    <p class="note">
      Use a spare button on your clicker for scrolling. In the clicker's own
      software, set that button to press a key nothing else uses, such as
      F24, then choose the same key here. One press scrolls down, two quick
      presses scroll up, and three go back to the top.
    </p>
    <label class="check">
      <input type="checkbox" bind:checked={settings.clickerEnabled} />
      <span>Use a clicker button for scrolling</span>
    </label>
    <div class="keyrow">
      <span>Key</span>
      <HotkeyField bind:value={settings.clickerKey} />
    </div>
    <label>
      <span>Double-press speed <em>{settings.clickerDoubleMs} ms</em></span>
      <input type="range" min="150" max="600" step="10" bind:value={settings.clickerDoubleMs} />
    </label>
    <p class="note">
      A longer time makes double presses easier, but one press waits that long
      before it scrolls.
    </p>
    {#if hotkeyWarnings.length > 0}
      <p class="error">
        Some hotkeys could not be set: {hotkeyWarnings.join("; ")}
      </p>
    {/if}
  </section>

  <section>
    <h2>Look ahead</h2>
    <label>
      <span>Show the next slide's notes</span>
      <select bind:value={settings.lookAheadMode}>
        <option value="inline">After the current notes</option>
        <option value="strip">In a strip at the bottom</option>
        <option value="off">Off</option>
      </select>
    </label>
    <label>
      <span>Look-ahead strength <em>{settings.lookAheadOpacity}%</em></span>
      <input type="range" min="10" max="100" step="1" bind:value={settings.lookAheadOpacity} />
    </label>
  </section>

  <section>
    <h2>Web strip</h2>
    <p class="note">
      Shows any web page, such as a timer, clock or cue display, in a strip
      at the top or bottom, or as a background layer behind the text.
    </p>
    <label class="check">
      <input type="checkbox" bind:checked={settings.stripEnabled} />
      <span>Show the web strip</span>
    </label>
    <label>
      <span>Web address</span>
      <input
        type="text"
        placeholder="http://localhost:4001/timer"
        bind:value={settings.stripUrl}
      />
    </label>
    <p class="note">For example, the Ontime timer page: http://localhost:4001/timer</p>
    <label>
      <span>Position / Mode</span>
      <select bind:value={settings.stripPosition}>
        <option value="top">Top Strip</option>
        <option value="bottom">Bottom Strip</option>
        <option value="background">Background Layer (Behind Text)</option>
      </select>
    </label>
    <label>
      <span>Height <em>{settings.stripHeight === 0 ? "off" : settings.stripHeight + "px"}</em></span>
      <input type="range" min="0" max="600" step="10" bind:value={settings.stripHeight} />
    </label>
    <label>
      <span>Page scale / zoom <em>{settings.stripScale}%</em></span>
      <input type="range" min="10" max="200" step="5" bind:value={settings.stripScale} />
    </label>
    <p class="note">Adjust the scale if the page gets cut off or clipped.</p>
  </section>

  <section>
    <h2>Window</h2>
    <label class="check">
      <input type="checkbox" bind:checked={settings.showBar} />
      <span>Show the status line at the top</span>
    </label>
    <p class="note">Ctrl+Alt+H hides or shows the status line straight away.</p>
    <label class="check">
      <input type="checkbox" bind:checked={settings.slideHotkeys} />
      <span>Slide hotkeys: Ctrl+Alt+Left is the previous slide, Ctrl+Alt+Right is the next</span>
    </label>
    <p class="note">Turn these off if another program on this computer uses those keys.</p>
    <label class="check">
      <input type="checkbox" bind:checked={settings.showBuilds} />
      <span>Show builds left (animation clicks on the slide)</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.showConnectionLight} />
      <span>Show the PowerPoint connection light</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.showPresetName} />
      <span>Show the loaded preset's name under the Settings link</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.settingsOnTop} />
      <span>Keep this settings window on top</span>
    </label>
  </section>

  <button class="reset" on:click={resetAll}>Reset everything to defaults</button>
</main>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    background: #1c1c1e;
    color: #eeeeee;
    font-family: "Segoe UI", sans-serif;
    font-size: 14px;
  }
  main {
    max-width: 480px;
    margin: 0 auto;
    padding: 1rem 1.25rem 2rem;
  }
  h1 {
    font-size: 1.3rem;
    margin: 0 0 0.25rem;
  }
  h2 {
    font-size: 1rem;
    margin: 0 0 0.75rem;
    color: #9ecbff;
  }
  section {
    margin-top: 1.25rem;
    padding-top: 1rem;
    border-top: 1px solid #3a3a3c;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    margin-bottom: 0.8rem;
  }
  label.check {
    flex-direction: row;
    align-items: center;
    gap: 0.6rem;
  }
  em {
    font-style: normal;
    color: #aaaaaa;
    margin-left: 0.4rem;
  }
  input[type="text"],
  select {
    padding: 0.4rem 0.5rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
  }
  input[type="color"] {
    width: 3rem;
    height: 2rem;
    padding: 0;
    border: 1px solid #48484a;
    background: none;
  }
  .note {
    color: #9a9a9e;
    margin: 0.25rem 0 0.75rem;
  }
  .error {
    color: #ff8080;
  }
  .keyrow {
    display: flex;
    align-items: center;
    gap: 0.8rem;
    margin-bottom: 0.8rem;
  }
  code {
    display: block;
    margin-top: 0.2rem;
    color: #c8c8cc;
    word-break: break-all;
  }
  .preview {
    margin: 0 0 0.5rem;
    padding: 0.6rem 0.8rem;
    border-radius: 4px;
    max-height: 16rem;
    overflow: auto;
  }
  .preview p {
    margin: 0 0 0.4em;
  }
  .reset {
    margin-top: 1.5rem;
    padding: 0.5rem 0.9rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    cursor: pointer;
  }
</style>
