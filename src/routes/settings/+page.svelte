<script lang="ts">
  import { onMount, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import Presets from "$lib/Presets.svelte";
  import HotkeyField from "$lib/HotkeyField.svelte";
  import OptionalColor from "$lib/OptionalColor.svelte";
  import ScopeToggle from "$lib/ScopeToggle.svelte";
  import KeybindList from "$lib/KeybindList.svelte";
  import MicSettings from "$lib/MicSettings.svelte";
  import VoiceSettings from "$lib/VoiceSettings.svelte";
  import VoiceLog from "$lib/VoiceLog.svelte";
  import {
    DEFAULTS,
    FONT_CHOICES,
    MACHINE_KEYS,
    MIN_STRIP_HEIGHT,
    fontStack,
    outlineStyle,
    isGlobal,
    loadSettings,
    mergeSettings,
    PRESETTABLE_KEYS,
    SETTING_LABELS,
    saveSettings,
    withScope,
  } from "$lib/settings";
  import type { Settings } from "$lib/settings";
  import { loadFolderFonts } from "$lib/fonts";
  import { enableAutoscroll, scrollableAncestor } from "$lib/autoscroll";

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

  // Builds are shown or hidden with one list. Underneath it is still two
  // settings (on/off, and when), so older presets keep working.
  let buildsChoice = "auto";
  $: buildsChoice = settings.showBuilds ? settings.buildsDisplay : "off";
  function setBuilds(value: string) {
    if (value === "off") {
      settings.showBuilds = false;
    } else {
      settings.showBuilds = true;
      settings.buildsDisplay = value as Settings["buildsDisplay"];
    }
  }

  // The PowerPoint focus label and the large warning are chosen with one
  // list too. Underneath it is still two settings, so older presets work.
  let focusChoice = "off";
  $: focusChoice =
    settings.focusWarning !== "off" ? settings.focusWarning : settings.showFocusIndicator ? "small" : "off";
  function setFocus(value: string) {
    settings.showFocusIndicator = value !== "off";
    settings.focusWarning = value === "top" || value === "bottom" ? value : "off";
  }

  // Ticks and unticks one setting in the list of settings presets leave alone.
  function toggleGlobal(key: string) {
    settings.globalKeys = withScope(settings.globalKeys, [key], !isGlobal(settings.globalKeys, key));
  }

  // The sections shown in the menu on the left. "words" are extra search
  // words, so searching "flip" finds Mirroring and so on.
  const SECTIONS = [
    { id: "presets", name: "Presets", words: "preset hotkey osc companion speaker save load" },
    { id: "text", name: "Text", words: "font size colour color opacity margin spacing background top bottom position outline stroke border" },
    { id: "window", name: "Window", words: "on top focus warning clicker light connection status line hotkeys icon" },
    { id: "topbar", name: "Top Bar", words: "status clock time size colour builds slide info video bar position top bottom" },
    { id: "reading", name: "Reading Line", words: "band highlight dim line" },
    { id: "lookahead", name: "Look Ahead", words: "next slide notes" },
    { id: "strip", name: "Web Strip", words: "web page timer ontime url iframe margin offset" },
    { id: "mirroring", name: "Mirror", words: "mirroring flip reverse upside down" },
    { id: "clicker", name: "Clicker Button", words: "clicker f24 key double press" },
    { id: "scrolling", name: "Scrolling", words: "speed nudge smooth scroll hold" },
    { id: "keys", name: "Keyboard", words: "shortcuts hotkeys keybinds keys rebind clicker import export" },
    { id: "voice", name: "Voice Follow", words: "diagnostics log hint prompt noise whisper model helper offline speech recognition microphone mic input audio sound gain level meter volume listen speech voice follow auto scroll" },
    { id: "network", name: "Network", words: "two laptops host display pairing code address port remote cross computer wifi ethernet osc companion bitfocus udp" },
  ];

  let active = "presets";
  let query = "";
  let noMatches = false;
  let content: HTMLElement | undefined;

  function goTo(id: string) {
    query = "";
    active = id;
    if (content) content.scrollTop = 0;
  }

  // Shows only the active section, or, while searching, only the settings
  // that match what was typed.
  function refresh() {
    if (!content) return;
    const words = query.trim().toLowerCase().split(/\s+/).filter((w) => w.length > 0);
    const sections = Array.from(content.querySelectorAll<HTMLElement>("section.sec"));
    let anyShown = false;

    for (const section of sections) {
      const info = SECTIONS.find((item) => item.id === section.dataset.id);
      const children = Array.from(section.children) as HTMLElement[];

      if (words.length === 0) {
        const show = section.dataset.id === active;
        section.style.display = show ? "" : "none";
        for (const child of children) child.style.display = "";
        if (show) anyShown = true;
        continue;
      }

      // Does the section's own name or word list match every word?
      const sectionText = ((info?.name ?? "") + " " + (info?.words ?? "")).toLowerCase();
      const sectionMatches = words.every((w) => sectionText.includes(w));

      // Settings whose own name matches are shown. If none match, the
      // section's name and extra words can still bring the whole section up.
      const matchFlags = children.map((child) => {
        if (child.tagName === "H2") return false;
        const label = child.tagName === "LABEL" ? child.querySelector("span") : null;
        let text = ((label ? label.textContent : child.textContent) ?? "").toLowerCase();
        // The preset list and the "same in every preset" list hold lots of
        // text from other settings, so only a few words stand for each.
        if (child.classList.contains("presets")) {
          text = "preset presets hotkey osc address save load export import copy change one setting";
        } else if (child.classList.contains("scope-list")) {
          text = "which settings are the same in every preset global";
        }
        return words.every((w) => text.includes(w));
      });
      const anyChildMatches = matchFlags.some((flag) => flag);

      let shownChildren = 0;
      children.forEach((child, index) => {
        if (child.tagName === "H2") return;
        const show = anyChildMatches ? matchFlags[index] : sectionMatches;
        child.style.display = show ? "" : "none";
        if (show) shownChildren += 1;
      });
      const showSection = shownChildren > 0;
      section.style.display = showSection ? "" : "none";
      if (showSection) anyShown = true;
    }
    noMatches = words.length > 0 && !anyShown;
  }

  // Shows the right settings, then starts at the top so the first match is
  // what you see. (This is a separate function on purpose: changing
  // "content" inside the $: block below would make it run forever.)
  function refreshAndScroll() {
    refresh();
    if (content) content.scrollTop = 0;
  }

  $: {
    query;
    active;
    loaded;
    tick().then(refreshAndScroll);
  }

  function resetAll() {
    // This laptop's network details stay, so a reset does not undo pairing.
    const kept: Record<string, unknown> = {};
    for (const key of MACHINE_KEYS) {
      kept[key] = (settings as Record<string, unknown>)[key];
    }
    settings = { ...DEFAULTS, ...kept } as Settings;
  }

  // The two-laptop link (see "Network" below).
  type NetStatus = { role: string; state: string; detail: string; clients: number };
  let netStatus: NetStatus = { role: "standalone", state: "off", detail: "", clients: 0 };
  let thisAddress = "";
  let showCode = false;

  function readNetStatus(raw: unknown) {
    try {
      netStatus = typeof raw === "string" ? JSON.parse(raw) : (raw as NetStatus);
    } catch {
      // keep the old status
    }
  }

  // A code that is easy to read out and type: no 0/O or 1/I.
  function makeCode() {
    const letters = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    const bytes = new Uint8Array(8);
    crypto.getRandomValues(bytes);
    let code = "";
    for (const b of bytes) code += letters[b % letters.length];
    settings.pairingCode = code;
    showCode = true;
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

    invoke<string>("get_network_status").then(readNetStatus);
    invoke<{ addresses: string[]; name: string }>("get_network_info").then((info) => {
      thisAddress = info && info.addresses && info.addresses.length > 0 ? info.addresses[0] : "";
    });

    // A preset (or an imported settings file) replaced the settings.
    const unlisten = listen<unknown>("settings-replaced", (event) => {
      settings = mergeSettings(event.payload);
    });
    const unlistenNet = listen<string>("net-status", (event) => readNetStatus(event.payload));
    // Middle-click scrolling: scrolls whatever list is under the mouse (such
    // as the diagnostics log), or else the settings themselves.
    const stopAutoscroll = enableAutoscroll({
      pick: (target) => scrollableAncestor(target, content ?? null),
    });
    return () => {
      stopAutoscroll();
      unlisten.then((fn) => fn());
      unlistenNet.then((fn) => fn());
    };
  });
</script>

<div class="layout" style={mirrorStyle}>
<nav>
  <h1>Settings</h1>
  <input
    class="search"
    type="search"
    placeholder="Search settings..."
    bind:value={query}
  />
  <ul>
    {#each SECTIONS as item}
      <li>
        <button
          type="button"
          class:current={query.trim() === "" && active === item.id}
          on:click={() => goTo(item.id)}
        >
          {item.name}
        </button>
      </li>
    {/each}
  </ul>
  <button class="reset" on:click={resetAll}>Reset everything to defaults</button>
</nav>

<main bind:this={content}>
  <p class="note">Changes apply immediately to the teleprompter.</p>
  {#if saveError}
    <p class="error">Could not save: {saveError}</p>
  {/if}
  {#if noMatches}
    <p class="note">No settings match "{query}".</p>
  {/if}

  <section class="sec" data-id="presets">
    <h2>Presets</h2>
    <p class="note">
      A preset remembers all your settings, such as text, colours and look
      ahead, so you can switch with one key press or one OSC message. Press
      Ctrl+Alt+1 for the first preset, 2 for the second, and so on. In
      Companion, the path /prompter/preset/1 loads the first preset, and
      /prompter/preset/2 the second.
    </p>
    <Presets {settings} />
    <details class="scope-list">
      <summary>Choose which settings are the same in every preset</summary>
      <p class="note">
        Ticked settings are the same in every preset, so loading a preset
        leaves them alone. Unticked settings are remembered separately by
        each preset. You can also switch a few of the common ones next to
        their own controls.
      </p>
      <div class="checks">
        {#each PRESETTABLE_KEYS as key}
          <label class="check">
            <input
              type="checkbox"
              checked={isGlobal(settings.globalKeys, key)}
              on:change={() => toggleGlobal(key)}
            />
            <span>{SETTING_LABELS[key as keyof typeof SETTING_LABELS]}</span>
          </label>
        {/each}
      </div>
    </details>
  </section>

  <section class="sec" data-id="text">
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
        style="font-family: {fontStack(settings)}; font-size: {settings.fontSize}px; line-height: {settings.lineHeight}; color: {settings.textColor}; opacity: {settings.textOpacity / 100}; {outlineStyle(settings)}"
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
      <input type="range" min="0" max="1200" step="2" bind:value={settings.marginLeft} />
    </label>
    <label>
      <span>Right margin <em>{settings.marginRight}px</em></span>
      <input type="range" min="0" max="1200" step="2" bind:value={settings.marginRight} />
    </label>
    <label>
      <span>Top margin <em>{settings.marginTop}px</em></span>
      <input type="range" min="0" max="900" step="2" bind:value={settings.marginTop} />
    </label>
    <label>
      <span>Bottom margin <em>{settings.marginBottom}px</em></span>
      <input type="range" min="0" max="900" step="2" bind:value={settings.marginBottom} />
    </label>
    <p class="note">
      The four margins place the text anywhere in the window: the notes only show inside them. The
      reading line and its position follow the text area.
    </p>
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
    <label>
      <span>Text outline <em>{settings.textOutlineWidth > 0 ? settings.textOutlineWidth + "px" : "Off"}</em></span>
      <input type="range" min="0" max="10" step="0.5" bind:value={settings.textOutlineWidth} />
    </label>
    {#if settings.textOutlineWidth > 0}
      <label>
        <span>Outline colour</span>
        <input type="color" bind:value={settings.textOutlineColor} />
      </label>
      <label>
        <span>Outline opacity <em>{settings.textOutlineOpacity}%</em></span>
        <input type="range" min="0" max="100" step="1" bind:value={settings.textOutlineOpacity} />
      </label>
    {/if}
    <p class="note">
      An outline keeps the text readable when the background is see-through, over slides or video.
    </p>
  </section>

  <section class="sec" data-id="window">
    <h2>Window</h2>
    <label class="check">
      <input type="checkbox" bind:checked={settings.showConnectionLight} />
      <span>Show the PowerPoint connection status light</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.showPresetName} />
      <span>Show the loaded preset under the Settings button</span>
      <ScopeToggle keys={["showPresetName"]} bind:globalKeys={settings.globalKeys} />
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.keepOnTop} />
      <span>Keep the teleprompter window on top</span>
      <ScopeToggle keys={["keepOnTop"]} bind:globalKeys={settings.globalKeys} />
    </label>
    <p class="note">Ctrl+Alt+T switches this on and off.</p>
    <label class="check">
      <input type="checkbox" bind:checked={settings.allowCapture} />
      <span>Show the teleprompter in screenshots, recordings and screen sharing</span>
      <ScopeToggle keys={["allowCapture"]} bind:globalKeys={settings.globalKeys} />
    </label>
    <p class="note">Off by default, so the notes stay hidden when you share your screen or record it.</p>
    <label>
      <span>PowerPoint focus warning</span>
      <select value={focusChoice} on:change={(e) => setFocus(e.currentTarget.value)}>
        <option value="off">Off</option>
        <option value="small">Small: a label in the top bar</option>
        <option value="top">Large: over the top of the notes</option>
        <option value="bottom">Large: over the bottom of the notes</option>
      </select>
    </label>
    <p class="note">
      If PowerPoint is not in focus, your clicker will not change slides. The large warning only appears
      while PowerPoint is not in focus, and the top bar label is shown with it.</p>
    {#if focusChoice === "top" || focusChoice === "bottom"}
      <label>
        <span>Warning size <em>{settings.focusWarningScale}%</em></span>
        <input type="range" min="40" max="300" step="5" bind:value={settings.focusWarningScale} />
      </label>
      <div class="keyrow">
        <span>Warning colour</span>
        <input type="color" bind:value={settings.focusWarningColor} />
      </div>
    {/if}
    <label class="check">
      <input type="checkbox" bind:checked={settings.settingsOnTop} />
      <span>Keep this settings window on top</span>
      <ScopeToggle keys={["settingsOnTop"]} bind:globalKeys={settings.globalKeys} />
    </label>
  </section>

  <section class="sec" data-id="topbar">
    <h2>Top Bar</h2>
    <label>
      <span>Top bar position</span>
      <select bind:value={settings.barPosition}>
        <option value="top">At the top</option>
        <option value="bottom">At the bottom</option>
        <option value="off">Off</option>
      </select>
    </label>
    <p class="note">The shortcut for showing or hiding the top bar is in the Keyboard section.</p>
    <label>
      <span>Whole top bar size <em>{settings.barScale}%</em></span>
      <input type="range" min="50" max="300" step="5" bind:value={settings.barScale} />
    </label>

    <h3>Slide Info</h3>
    <p class="note">The big "SLIDE 3 of 10" and the mode ("Show Mode").</p>
    <label>
      <span>Size <em>{settings.slideInfoScale}%</em></span>
      <input type="range" min="50" max="300" step="5" bind:value={settings.slideInfoScale} />
    </label>
    <div class="keyrow">
      <span>Colour</span>
      <OptionalColor bind:value={settings.slideInfoColor} />
    </div>

    <h3>Builds</h3>
    <p class="note">The number of animations left on the current slide.</p>
    <label>
      <span>Show builds</span>
      <select value={buildsChoice} on:change={(e) => setBuilds(e.currentTarget.value)}>
        <option value="auto">Only when the slide has builds</option>
        <option value="always">Always (Build 0 of 0 when there are none)</option>
        <option value="off">Off</option>
      </select>
    </label>
    <label>
      <span>Wording</span>
      <select bind:value={settings.buildsFormat}>
        <option value="of">Build 2 of 5</option>
        <option value="left">3 Builds Left</option>
      </select>
    </label>
    <label>
      <span>Size <em>{settings.buildsScale}%</em></span>
      <input type="range" min="50" max="300" step="5" bind:value={settings.buildsScale} />
    </label>
    <div class="keyrow">
      <span>Colour</span>
      <OptionalColor bind:value={settings.buildsColor} />
    </div>

    <h3>Video Time</h3>
    <label>
      <span>Show video time</span>
      <select bind:value={settings.videoDisplay}>
        <option value="auto">Only when the slide has a video</option>
        <option value="always">Always (Not Playing, Remaining 0:00)</option>
        <option value="off">Off</option>
      </select>
    </label>
    <label>
      <span>Size <em>{settings.videoScale}%</em></span>
      <input type="range" min="50" max="300" step="5" bind:value={settings.videoScale} />
    </label>
    <div class="keyrow">
      <span>Colour</span>
      <OptionalColor bind:value={settings.videoColor} />
    </div>

    <h3>Clock</h3>
    <label class="check">
      <input type="checkbox" bind:checked={settings.showClock} />
      <span>Show this computer's time in the top bar</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.clock24h} />
      <span>24 hour clock</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.clockSeconds} />
      <span>Show seconds</span>
    </label>
    <label>
      <span>Size <em>{settings.clockScale}%</em></span>
      <input type="range" min="50" max="300" step="5" bind:value={settings.clockScale} />
    </label>
    <div class="keyrow">
      <span>Colour</span>
      <OptionalColor bind:value={settings.clockColor} />
    </div>
  </section>

  <section class="sec" data-id="reading">
    <h2>Reading Line</h2>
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

  <section class="sec" data-id="lookahead">
    <h2>Look Ahead</h2>
    <label>
      <span>Show the next slide's notes</span>
      <select bind:value={settings.lookAheadMode}>
        <option value="inline">Under the current slide's notes</option>
        <option value="strip">In a strip at the bottom</option>
        <option value="off">Off</option>
      </select>
    </label>
    <label>
      <span>Look-ahead strength <em>{settings.lookAheadOpacity}%</em></span>
      <input type="range" min="10" max="100" step="1" bind:value={settings.lookAheadOpacity} />
    </label>
  </section>

  <section class="sec" data-id="strip">
    <h2>Web Strip</h2>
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
      <span>Height <em>{settings.stripHeight}px</em></span>
      <input type="range" min={MIN_STRIP_HEIGHT} max="600" step="10" bind:value={settings.stripHeight} />
    </label>
    <label>
      <span>Page scale / zoom <em>{settings.stripScale}%</em></span>
      <input type="range" min="10" max="200" step="5" bind:value={settings.stripScale} />
    </label>
    <p class="note">Adjust the scale if the page gets cut off or clipped.</p>
    <label>
      <span>Left margin <em>{settings.stripMarginLeft}px</em></span>
      <input type="range" min="0" max="950" step="5" bind:value={settings.stripMarginLeft} />
    </label>
    <label>
      <span>Right margin <em>{settings.stripMarginRight}px</em></span>
      <input type="range" min="0" max="950" step="5" bind:value={settings.stripMarginRight} />
    </label>
    <label>
      <span>Horizontal offset <em>{settings.stripOffsetX}px</em></span>
      <input type="range" min="-600" max="600" step="5" bind:value={settings.stripOffsetX} />
    </label>
    <p class="note">
      Large margins squeeze the page, but it always keeps at least 20px of width.</p>
    <p class="note">
      The offset slides the page left (negative) or right (positive) inside
      the strip, which is handy for cropping or lining up a timer.</p>
  </section>

  <section class="sec" data-id="mirroring">
    <h2>Mirror</h2>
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
    <div class="scope-row">
      <span>Mirroring is</span>
      <ScopeToggle keys={["mirrorX", "mirrorY"]} bind:globalKeys={settings.globalKeys} />
    </div>
  </section>

  <section class="sec" data-id="clicker">
    <h2>Clicker Button</h2>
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

  <section class="sec" data-id="scrolling">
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
    <label>
      <span>Held nudge repeat <em>every {settings.nudgeRepeatMs} ms</em></span>
      <input type="range" min="60" max="400" step="10" bind:value={settings.nudgeRepeatMs} />
    </label>
    <p class="note">
      Hold Ctrl+Alt+Up or Ctrl+Alt+Down to keep nudging. A lower number
      repeats faster.</p>
  </section>

  <section class="sec" data-id="keys">
    <h2>Keyboard</h2>
    <p class="note">
      Click a shortcut, then press the keys you want. Backspace clears it, Esc cancels. These
      belong to this laptop: presets never change them, which suits a host and a display that
      need different keys. Export them to copy the same set to another laptop.
    </p>
    <label class="check">
      <input
        type="checkbox"
        checked={!settings.hotkeysEnabled}
        on:change={(e) => (settings.hotkeysEnabled = !e.currentTarget.checked)}
      />
      <span>Disable all application keybinds</span>
    </label>
    {#if settings.hotkeysEnabled}
      <KeybindList bind:keybinds={settings.keybinds} clickerKey={settings.clickerEnabled ? settings.clickerKey : ""} />
    {/if}
    <p class="note">The OSC port for Companion is in the Network section.</p>
  </section>

  <section class="sec" data-id="voice">
    <h2>Voice Follow</h2>
    <VoiceSettings
      bind:enabled={settings.voiceFollow}
      bind:indicator={settings.voiceIndicator}
      bind:hint={settings.voiceHint}
      bind:model={settings.voiceModel}
      bind:threads={settings.voiceThreads}
      bind:port={settings.voicePort}
    />
    <h3 class="sub">Microphone</h3>
    <MicSettings
      bind:device={settings.micDevice}
      bind:autoGain={settings.micAutoGain}
      bind:gainDb={settings.micGainDb}
    />
    <h3 class="sub">Diagnostics Log</h3>
    <VoiceLog model={settings.voiceModel} threads={settings.voiceThreads} port={settings.voicePort} hint={settings.voiceHint} />
  </section>

  <section class="sec" data-id="network">
    <h2>Network</h2>
    <p class="note">
      Use two laptops: one runs PowerPoint (the host), the other shows the notes (the display).
      Leave this on "One laptop" if you only use one.
    </p>
    <label>
      <span>This laptop's job</span>
      <select bind:value={settings.role}>
        <option value="standalone">One laptop (PowerPoint and notes here)</option>
        <option value="host">Host: runs PowerPoint and sends the notes</option>
        <option value="display">Display: shows the notes from the host</option>
      </select>
    </label>

    {#if settings.role === "host"}
      <div class="keyrow">
        <span>Tell the display this address</span>
        <code>{thisAddress || "not found - is this laptop on a network?"}</code>
      </div>
      <label>
        <span>Port</span>
        <input type="number" min="1024" max="65535" bind:value={settings.networkPort} />
      </label>
      <label>
        <span>Pairing code (at least 6 characters)</span>
        <input type={showCode ? "text" : "password"} bind:value={settings.pairingCode} />
      </label>
      <div class="keyrow">
        <button type="button" on:click={makeCode}>Make a new code</button>
        <button type="button" on:click={() => (showCode = !showCode)}>
          {showCode ? "Hide the code" : "Show the code"}
        </button>
      </div>
    {:else if settings.role === "display"}
      <label>
        <span>Host laptop address</span>
        <input type="text" placeholder="for example 192.168.1.20" bind:value={settings.hostAddress} />
      </label>
      <label>
        <span>Port</span>
        <input type="number" min="1024" max="65535" bind:value={settings.networkPort} />
      </label>
      <label>
        <span>Pairing code</span>
        <input type={showCode ? "text" : "password"} bind:value={settings.pairingCode} />
      </label>
      <div class="keyrow">
        <button type="button" on:click={() => (showCode = !showCode)}>
          {showCode ? "Hide the code" : "Show the code"}
        </button>
      </div>
      <label>
        <span>This laptop's name (shown on the host)</span>
        <input type="text" bind:value={settings.deviceName} />
      </label>
    {/if}

    {#if settings.role !== "standalone"}
      <p class="status-line" class:good={netStatus.state === "connected" || (netStatus.role === "host" && netStatus.state === "listening")} class:bad={netStatus.state === "denied" || netStatus.state === "error" || netStatus.state === "lost"}>
        {netStatus.detail || "Starting..."}
      </p>
    {/if}

    <p class="note">
      The two laptops must be on the same local network. Anything from outside your network is
      refused. The link is encrypted: the pairing code is never sent over the network, and the
      notes and commands cannot be read or changed by others on the same WiFi. Only people who
      know the code can join, so keep it private. Both laptops must be running the same version
      of the app.
    </p>
    <p class="note">
      The display's own hotkeys, Companion buttons and scrolling work as normal. Slide commands
      (next, previous, go to) are sent to the host. Network settings stay with this laptop, so
      presets never change them.
    </p>

    <h3 class="sub">Companion (OSC)</h3>
    <label>
      <span>OSC port for Companion (restart the app after changing)</span>
      <input type="number" min="1024" max="65535" bind:value={settings.oscPort} />
    </label>
    <p class="note">
      Bitfocus Companion and other OSC senders control the prompter by sending messages such as
      /prompter/toggle to this laptop on this port, from this computer or another one on the network.
    </p>
  </section>

</main>
</div>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    background: #1c1c1e;
    color: #eeeeee;
    font-family: "Segoe UI", sans-serif;
    font-size: 14px;
  }
  .layout {
    display: flex;
    height: 100vh;
    overflow: hidden;
  }
  nav {
    flex: none;
    width: 190px;
    box-sizing: border-box;
    padding: 1rem 0.75rem;
    background: #232326;
    border-right: 1px solid #3a3a3c;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    overflow-y: auto;
  }
  nav h1 {
    margin: 0;
  }
  nav ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  nav li button {
    width: 100%;
    text-align: left;
    padding: 0.5rem 0.6rem;
    background: none;
    color: inherit;
    border: 0;
    border-radius: 4px;
    font: inherit;
    cursor: pointer;
  }
  nav li button:hover {
    background: #2c2c2e;
  }
  nav li button.current {
    background: #0a4a8a;
    color: #fff;
  }
  .search {
    padding: 0.4rem 0.5rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
  }
  main {
    flex: 1;
    min-width: 0;
    box-sizing: border-box;
    padding: 1rem 1.5rem 2rem;
    overflow-y: auto;
  }
  main section {
    margin-top: 0;
    padding-top: 0;
    border-top: 0;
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
  input[type="password"],
  input[type="number"],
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
  h3 {
    margin: 1rem 0 0.4rem;
    font-size: 0.95rem;
    color: #c8c8cc;
  }
  .scope-row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-bottom: 0.8rem;
  }
  .scope-list {
    margin-top: 0.9rem;
  }
  .scope-list summary {
    cursor: pointer;
    color: #9ecbff;
  }
  .checks {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.2rem 1rem;
  }
  .checks .check {
    margin-bottom: 0.3rem;
  }
  .keyrow button {
    padding: 0.4rem 0.8rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
    cursor: pointer;
  }
  .keyrow button:hover {
    background: #3a3a3c;
  }
  .status-line {
    margin: 0.5rem 0 1rem;
    padding: 0.5rem 0.8rem;
    border-radius: 6px;
    background: #2c2c2e;
    color: #d0d0d4;
  }
  .status-line.good {
    background: #14391f;
    color: #8fe3a8;
  }
  .status-line.bad {
    background: #4a1d12;
    color: #ffb199;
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
    margin-top: auto;
    padding: 0.5rem 0.9rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    cursor: pointer;
  }
</style>
