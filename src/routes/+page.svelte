<script lang="ts">
  import { onMount } from "svelte";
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

  let status = "Waiting for PowerPoint...";
  let slide = 0;
  let total = 0;
  let mode = "";
  let notesHtml = "";
  let debug = "";
  let lastPayload = "";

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

  onMount(() => {
    const stop = listen<string>("bridge-event", (event) => {
      // The bridge repeats itself every 2 seconds; ignore exact repeats.
      if (event.payload === lastPayload) return;
      lastPayload = event.payload;

      const data = JSON.parse(event.payload);
      if (data.type === "slide") {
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

        // Temporary: shows what the bridge sent. Delete when notes work.
        if (data.paragraphs === undefined) {
          debug = "no paragraphs field (old bridge?)";
        } else {
          debug = "paragraphs: " + rich.length;
        }
        debug += ", notes: " + plain.length + " chars";

        status = "";
      } else if (data.type === "status") {
        if (data.state === "no_powerpoint") {
          status = "PowerPoint isn't running";
        } else {
          status = "No presentation open";
        }
      }
    });
    return () => {
      stop.then((unlisten) => unlisten());
    };
  });
</script>

<main>
  {#if status}
    <p class="status">{status}</p>
  {:else}
    <p class="status">Slide {slide} of {total} ({mode})</p>
    <p class="debug">{debug}</p>
    <div class="notes">{@html notesHtml}</div>
  {/if}
</main>

<style>
  :global(body) {
    margin: 0;
    background: #111;
    color: #fff;
    font-family: sans-serif;
  }
  main {
    padding: 1.5rem;
  }
  .status {
    opacity: 0.6;
    font-size: 1rem;
  }
  .debug {
    opacity: 0.4;
    font-size: 0.8rem;
  }
  .notes {
    font-size: 2rem;
    line-height: 1.5;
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
