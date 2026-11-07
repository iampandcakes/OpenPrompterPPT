<script lang="ts">
  import { onMount, tick } from "svelte";
  import { listen } from "@tauri-apps/api/event";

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

  // ---- What is shown ----
  let status = "Waiting for PowerPoint...";
  let slide = 0;
  let total = 0;
  let mode = "";
  let notesHtml = "";
  let lastPayload = "";

  // ---- Scrolling ----
  const PIXELS_PER_LEVEL = 8; // speed level 1 = 8 pixels per second
  const MIN_LEVEL = 1;
  const MAX_LEVEL = 30;
  const NUDGE = 120; // pixels moved by the up/down controls
  const NUDGE_SMOOTHING = 10; // higher = snappier nudges, lower = softer

  let playing = false;
  let level = 3;
  let onTop = true;
  let pos = 0; // how far the notes have been scrolled, in pixels
  let pending = 0; // nudge distance still to travel, in pixels

  let viewport: HTMLDivElement;
  let content: HTMLDivElement;

  // Moves the notes to a position, keeping it within the text.
  function setPos(value: number) {
    if (!viewport || !content) return;
    const max = Math.max(0, content.scrollHeight - viewport.clientHeight);
    pos = Math.min(Math.max(value, 0), max);
    content.style.transform = "translate3d(0," + -pos + "px,0)";
  }

  // Runs on every screen refresh and moves the text while playing.
  let lastTime = 0;
  let frameId = 0;
  function frame(time: number) {
    if (lastTime === 0) lastTime = time;
    // Cap the step so the text never jumps after a pause in drawing.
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
        // Cover a share of the remaining distance each frame, so the
        // text glides in and settles gently.
        const step = pending * (1 - Math.exp(-seconds * NUDGE_SMOOTHING));
        const before = pos;
        setPos(pos + step);
        const moved = pos - before;
        pending -= moved;
        // Reached the top or bottom of the notes: nothing left to do.
        if (Math.abs(moved) < Math.abs(step) * 0.5) pending = 0;
      }
    }
    frameId = requestAnimationFrame(frame);
  }

  // Handles commands from hotkeys and OSC (and later, the browser remote).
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
    if (command === "up") pending -= NUDGE;
    if (command === "down") pending += NUDGE;
    if (command === "top") {
      pending = 0;
      setPos(0);
    }
  }

  function onWheel(event: WheelEvent) {
    setPos(pos + event.deltaY);
  }

  function onResize() {
    setPos(pos);
  }

  // ---- Building the notes ----

  // Makes text safe to put inside HTML.
  function esc(s: string): string {
    return s
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }

  // Turns a run's formatting flags into CSS.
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

  // Counts the characters of text across all paragraphs.
  function textLength(list: Paragraph[]): number {
    let n = 0;
    for (const p of list) {
      for (const r of p.runs) {
        n += r.t.length;
      }
    }
    return n;
  }

  // Plain text turned into paragraphs with no formatting.
  function plainToParagraphs(text: string): Paragraph[] {
    const out: Paragraph[] = [];
    for (const line of text.split("\n")) {
      const runs: Run[] = [];
      if (line.length > 0) runs.push({ t: line });
      out.push({ bullet: false, level: 1, runs: runs });
    }
    return out;
  }

  // Builds the notes as HTML, one block per paragraph.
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

  // Handles messages from the PowerPoint bridge.
  function handleBridge(event: { payload: string }) {
    // The bridge repeats itself every 2 seconds; ignore exact repeats.
    if (event.payload === lastPayload) return;
    lastPayload = event.payload;

    const data = JSON.parse(event.payload);
    if (data.type === "slide") {
      // A new slide starts from the top. Editing notes on the same
      // slide keeps your place.
      const changed = data.slide !== slide || data.mode !== mode;
      if (changed) pending = 0;

      slide = data.slide;
      total = data.total;
      mode = data.mode;

      const rich: Paragraph[] = data.paragraphs ?? [];
      const plain: string = data.notes ?? "";

      // Use the formatted notes if they have text, otherwise plain text.
      let list = rich;
      if (textLength(rich) === 0 && plain.length > 0) {
        list = plainToParagraphs(plain);
      }
      notesHtml = toHtml(list);
      status = "";

      // Wait for the new text to be drawn before measuring it.
      tick().then(() => setPos(changed ? 0 : pos));
    } else if (data.type === "status") {
      if (data.state === "no_powerpoint") {
        status = "PowerPoint isn't running";
      } else {
        status = "No presentation open";
      }
      notesHtml = "";
      slide = 0;
      mode = "";
      pending = 0;
      tick().then(() => setPos(0));
    }
  }

  onMount(() => {
    const unlisteners = [
      listen<string>("bridge-event", handleBridge),
      listen<string>("control", handleControl),
      listen<boolean>("ontop", (event) => {
        onTop = event.payload;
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
</script>

<main>
  <div class="bar">
    {#if status}
      <span>{status}</span>
    {:else}
      <span>
        Slide {slide} of {total} &middot; {total - slide} left ({mode})
      </span>
    {/if}
    <span>
      {playing ? "Playing" : "Paused"} &middot; speed {level}
      {#if onTop}&middot; on top{/if}
    </span>
  </div>

  <div class="viewport" bind:this={viewport}>
    <div class="notes" bind:this={content}>{@html notesHtml}</div>
  </div>
</main>

<style>
  :global(html),
  :global(body) {
    height: 100%;
    margin: 0;
    overflow: hidden;
    background: #111;
    color: #fff;
    font-family: sans-serif;
  }
  main {
    display: flex;
    flex-direction: column;
    height: 100vh;
  }
  .bar {
    flex: none;
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.6rem 1.5rem;
    font-size: 0.9rem;
    opacity: 0.6;
  }
  .viewport {
    flex: 1;
    overflow: hidden;
    padding: 0 1.5rem;
  }
  .notes {
    font-size: 2rem;
    line-height: 1.5;
    padding-bottom: 60vh;
    will-change: transform;
  }
  .notes :global(.para) {
    display: flex;
    gap: 0.5em;
    min-height: 1.5em;
    margin-bottom: 0.4em;
  }
  .notes :global(.text) {
    white-space: pre-wrap;
  }
</style>
