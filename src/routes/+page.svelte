<script lang="ts">
  import { onMount, tick } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { invoke } from "@tauri-apps/api/core";
  import {
    DEFAULTS,
    fontStack,
    loadSettings,
    mergeSettings,
  } from "$lib/settings";
  import type { Settings } from "$lib/settings";
  import { loadFolderFonts } from "$lib/fonts";

  type Run = {
    t: string;
    b?: boolean;
    i?: boolean;
    u?: boolean;
    s?: boolean;
  };

  type Paragraph = {
    bullet: boolean;
    level: number;
    runs: Run[];
  };

  let s: Settings = { ...DEFAULTS };

  // Ctrl+Alt+H hides or shows the top bar. null means "follow the setting".
  let barOverride: boolean | null = null;
  let barShown = true;
  $: barShown = barOverride ?? s.showBar;

  let status = "Waiting for PowerPoint...";
  let slide = 0;
  let total = 0;
  let mode = "";
  let notesHtml = "";
  let lastPayload = "";

  const PIXELS_PER_LEVEL = 8;
  const MIN_LEVEL = 1;
  const MAX_LEVEL = 30;

  let playing = false;
  let level = DEFAULTS.defaultSpeed;
  let onTop = true;
  let pos = 0;
  let pending = 0;

  let viewport: HTMLDivElement;
  let content: HTMLDivElement;

  function setPos(value: number) {
    if (!viewport || !content) return;
    const max = Math.max(0, content.scrollHeight - viewport.clientHeight);
    pos = Math.min(Math.max(value, 0), max);
    content.style.transform = "translate3d(0," + -pos + "px,0)";
  }

  function layout() {
    if (!viewport || !content) return;
    const height = viewport.clientHeight;
    const top = height * (s.bandPosition / 100);
    document.documentElement.style.setProperty("--band-top", top + "px");
    content.style.paddingTop = top + "px";
    content.style.paddingBottom = Math.max(0, height - top) + "px";
    setPos(pos);
  }

  function applySettings(next: Settings) {
    const speedChanged = next.defaultSpeed !== s.defaultSpeed;
    // Changing the top bar setting takes over from the hotkey.
    if (next.showBar !== s.showBar) barOverride = null;
    s = next;
    if (speedChanged) {
      level = Math.min(MAX_LEVEL, Math.max(MIN_LEVEL, Math.round(s.defaultSpeed)));
    }

    const root = document.documentElement.style;
    root.setProperty("--font-family", fontStack(next));
    root.setProperty("--font-size", next.fontSize + "px");
    root.setProperty("--line-height", String(next.lineHeight));
    root.setProperty("--text-color", next.textColor);
    root.setProperty("--text-opacity", String(next.textOpacity / 100));
    root.setProperty("--bg-color", next.backgroundColor);
    root.setProperty("--bg-opacity", String(next.backgroundOpacity / 100));
    root.setProperty("--margin-left", next.marginLeft + "px");
    root.setProperty("--margin-right", next.marginRight + "px");
    root.setProperty("--band-color", next.bandColor);
    root.setProperty("--band-opacity", next.bandOpacity + "%");
    root.setProperty("--band-width", next.bandWidth + "%");
    root.setProperty("--band-scale", String(next.bandHeightScale));
    root.setProperty("--dim-amount", next.dimAmount + "%");
    root.setProperty("--strip-scale", String(next.stripScale / 100));
    root.setProperty("--strip-scale-inv", String(100 / next.stripScale));

    tick().then(layout);
  }

  let lastTime = 0;
  let frameId = 0;
  function frame(time: number) {
    if (lastTime === 0) lastTime = time;
    const seconds = Math.min((time - lastTime) / 1000, 0.1);
    lastTime = time;
    if (playing) {
      setPos(pos + level * PIXELS_PER_LEVEL * seconds);
    }
    if (pending !== 0) {
      if (Math.abs(pending) <= 0.5) {
        setPos(pos + pending);
        pending = 0;
      } else {
        const step = pending * (1 - Math.exp(-seconds * s.nudgeSmoothing));
        const before = pos;
        setPos(pos + step);
        const moved = pos - before;
        pending -= moved;
        if (Math.abs(moved) < Math.abs(step) * 0.5) pending = 0;
      }
    }
    frameId = requestAnimationFrame(frame);
  }

  function onWheel(event: WheelEvent) {
    setPos(pos + event.deltaY);
  }

  function onResize() {
    layout();
  }

  // "edit" becomes "Edit", "show" becomes "Show".
  function capitalise(text: string): string {
    return text.charAt(0).toUpperCase() + text.slice(1);
  }

  function openSettings() {
    invoke("open_settings_window");
  }

  function esc(text: string): string {
    return text
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }

  function runStyle(r: Run): string {
    let style = "";
    if (r.b) style += "font-weight: bold;";
    if (r.i) style += "font-style: italic;";
    const lines: string[] = [];
    if (r.u) lines.push("underline");
    if (r.s) lines.push("line-through");
    if (lines.length > 0) {
      style += "text-decoration: " + lines.join(" ") + ";";
    }
    return style;
  }

  function textLength(list: Paragraph[]): number {
    let n = 0;
    for (const p of list) {
      for (const r of p.runs) {
        n += r.t.length;
      }
    }
    return n;
  }

  function plainToParagraphs(text: string): Paragraph[] {
    const out: Paragraph[] = [];
    for (const line of text.split("\n")) {
      const runs: Run[] = [];
      if (line.length > 0) runs.push({ t: line });
      out.push({ bullet: false, level: 1, runs: runs });
    }
    return out;
  }

  function toHtml(list: Paragraph[]): string {
    const out: string[] = [];
    for (const p of list) {
      const indent = (p.level - 1) * 1.5;
      out.push("<div class='para' style='margin-left:" + indent + "em'>");
      if (p.bullet) out.push("<span class='dot'>•</span>");
      out.push("<span class='text'>");
      for (const r of p.runs) {
        out.push("<span style='" + runStyle(r) + "'>");
        out.push(esc(r.t));
        out.push("</span>");
      }
      out.push("</span></div>");
    }
    return out.join("");
  }

  function handleBridge(event: { payload: string }) {
    if (event.payload === lastPayload) return;
    lastPayload = event.payload;

    const data = JSON.parse(event.payload);
    if (data.type === "slide") {
      const changed = data.slide !== slide || data.mode !== mode;
      if (changed) pending = 0;

      slide = data.slide;
      total = data.total;
      mode = data.mode;

      const rich: Paragraph[] = data.paragraphs ?? [];
      const plain: string = data.notes ?? "";

      let list = rich;
      if (textLength(rich) === 0 && plain.length > 0) {
        list = plainToParagraphs(plain);
      }
      notesHtml = toHtml(list);
      status = "";

      tick().then(() => setPos(changed ? 0 : pos));
    } else if (data.type === "status") {
      if (data.state === "no_powerpoint") {
        status = "PowerPoint is NOT running";
      } else {
        status = "No Open Presentation Found";
      }
      notesHtml = "";
      slide = 0;
      mode = "";
      pending = 0;
      tick().then(() => setPos(0));
    }
  }

  onMount(() => {
    loadSettings().then(applySettings);
    // Fonts from the "fonts" folder change the size of the text, so
    // measure again once they have loaded.
    loadFolderFonts().then(() => layout());

    const unlisteners = [
      listen<string>("bridge-event", handleBridge),
      listen<string>("control", handleControl),
      listen<boolean>("ontop", (event) => {
        onTop = event.payload;
      }),
      listen<unknown>("settings-changed", (event) => {
        applySettings(mergeSettings(event.payload));
      }),
    ];

    viewport.addEventListener("wheel", onWheel, { passive: true });
    window.addEventListener("resize", onResize);
    frameId = requestAnimationFrame(frame);

    return () => {
      for (const unlisten of unlisteners) {
        unlisten.then((fn) => fn());
      }
      viewport.removeEventListener("wheel", onWheel);
      window.removeEventListener("resize", onResize);
      cancelAnimationFrame(frameId);
    };
  });

  function handleControl(event: { payload: string }) {
    const command = event.payload;
    if (command === "toggle") playing = !playing;
    if (command === "play") playing = true;
    if (command === "pause") playing = false;
    if (command.startsWith("speed:")) {
      const value = parseInt(command.substring(6), 10);
      if (!isNaN(value)) {
        level = Math.min(MAX_LEVEL, Math.max(MIN_LEVEL, value));
      }
    }
    if (command === "faster") level = Math.min(MAX_LEVEL, level + 1);
    if (command === "slower") level = Math.max(MIN_LEVEL, level - 1);
    if (command === "up") pending -= s.nudge;
    if (command === "down") pending += s.nudge;
    if (command === "top") {
      pending = 0;
      setPos(0);
    }
    if (command === "bar") {
      barOverride = !(barOverride ?? s.showBar);
      // The notes area changes height, so measure it again.
      tick().then(layout);
    }
  }
</script>

<main
  class="stage"
  style="transform: scale({s.mirrorX ? -1 : 1}, {s.mirrorY ? -1 : 1})"
>
  {#if barShown}
    <div class="bar">
      {#if status}
        <span>{status}</span>
      {:else}
        <span>
          Slide {slide} of {total} &middot;&ensp; {total - slide} Slides Left &middot;&ensp; {capitalise(mode)} Mode
        </span>
      {/if}
      <span>
        {playing ? "Playing" : "Paused"} &middot;&ensp; Speed {level}
        {#if onTop}&middot;&ensp; On-Top{/if}
        &middot;&ensp;
        <button class="link" on:click={openSettings}>Settings</button> 
       

      </span>
    </div>
  {/if}

  {#if s.stripEnabled && s.stripHeight > 0 && s.stripPosition !== "background"}
    <div
      class="strip"
      class:bottom={s.stripPosition === "bottom"}
      style="height: {s.stripHeight}px"
    >
      {#if s.stripUrl}
        <div class="iframe-wrapper">
          <iframe title="Web strip" src={s.stripUrl}></iframe>
        </div>
      {/if}
    </div>
  {/if}

  <div class="viewport" bind:this={viewport}>
    {#if s.stripEnabled && s.stripHeight > 0 && s.stripPosition === "background" && s.stripUrl}
      <div class="strip-bg">
        <div class="iframe-wrapper">
          <iframe title="Web strip background" src={s.stripUrl}></iframe>
        </div>
      </div>
    {/if}

    {#if s.bandEnabled}
      <div class="band"></div>
    {/if}
    <div class="notes" bind:this={content}>{@html notesHtml}</div>
    {#if s.dimOutside}
      <div class="dim dim-top"></div>
      <div class="dim dim-bottom"></div>
    {/if}
  </div>
</main>

<style>
  :global(html),
  :global(body) {
    height: 100%;
    margin: 0;
    overflow: hidden;
    background: transparent;
  }
  .stage {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background-color: color-mix(
      in srgb,
      var(--bg-color, #111111) calc(var(--bg-opacity, 1) * 100%),
      transparent
    );
  }
  .bar {
    order: 0;
    flex: none;
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.6rem 1.5rem;
    font-family: Segoe UI;
    font-size: 0.9rem;
    opacity: 1;
    color: #999999;
  }
  .link {
    background: none;
    border: none;
    /* The padding gives the hover box room. The negative margin cancels it
       out, so the word itself does not move. */
    padding: 0.15rem 0.6rem;
    margin: -0.15rem -0.6rem;
    border-radius: 999px;
    color: inherit;
    font: inherit;
    text-decoration: underline;
    cursor: pointer;
    transition: background-color 0.15s ease, color 0.15s ease;
  }
  .link:hover {
    background: #3a3a3a;
    color: #ffffff;
    text-decoration: none;
  }
  .strip {
    order: 1;
    flex: none;
    overflow: hidden;
    position: relative;
  }
  .strip.bottom {
    order: 3;
  }
  .strip-bg {
    position: absolute;
    inset: 0;
    z-index: 0;
    pointer-events: none;
    opacity: 0.35;
    overflow: hidden;
  }
  .iframe-wrapper {
    width: calc(var(--strip-scale-inv, 1) * 100%);
    height: calc(var(--strip-scale-inv, 1) * 100%);
    transform: scale(var(--strip-scale, 1));
    transform-origin: top left;
  }
  .strip iframe, .strip-bg iframe {
    width: 100%;
    height: 100%;
    border: 0;
  }
  .viewport {
    order: 2;
    flex: 1;
    position: relative;
    overflow: hidden;
    padding: 0 var(--margin-right, 24px) 0 var(--margin-left, 24px);
  }
  .band {
    position: absolute;
    left: 50%;
    width: var(--band-width, 100%);
    transform: translateX(-50%);
    top: calc(var(--band-top, 0px) - (((var(--font-size, 32px) * var(--line-height, 1.5)) * (var(--band-scale, 1) - 1)) / 2));
    height: calc((var(--font-size, 32px) * var(--line-height, 1.5)) * var(--band-scale, 1));
    background: color-mix(
      in srgb,
      var(--band-color, #3a3a3a) var(--band-opacity, 100%),
      transparent
    );
    pointer-events: none;
    z-index: 1;
  }
  .notes {
    position: relative;
    z-index: 2;
    font-family: var(--font-family, sans-serif);
    font-size: var(--font-size, 32px);
    line-height: var(--line-height, 1.5);
    color: var(--text-color, #ffffff);
    opacity: var(--text-opacity, 1);
    will-change: transform;
  }
  .notes :global(.para) {
    display: flex;
    gap: 0.5em;
    min-height: calc(var(--line-height, 1.5) * 1em);
    margin-bottom: 0.4em;
  }
  .notes :global(.text) {
    white-space: pre-wrap;
  }
  .dim {
    position: absolute;
    left: 0;
    right: 0;
    z-index: 3;
    pointer-events: none;
    background: color-mix(
      in srgb,
      var(--bg-color, #111111) var(--dim-amount, 50%),
      transparent
    );
  }
  .dim-top {
    top: 0;
    height: var(--band-top, 0px);
  }
  .dim-bottom {
    top: calc(
      var(--band-top, 0px) + var(--font-size, 32px) * var(--line-height, 1.5)
    );
    bottom: 0;
  }
</style>
