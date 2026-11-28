<script lang="ts">
  // The voice follow diagnostics log: every reading the speech recogniser
  // gave, what the room sounded like, and what the matcher decided and why.
  // The matcher lives in the main prompter window, which keeps the log and
  // sends it here; the Copy button turns it into text to paste into a message.
  import { onMount } from "svelte";
  import { listen, emit } from "@tauri-apps/api/event";
  import { invoke } from "@tauri-apps/api/core";

  export let model = "";
  export let threads = 0;
  export let port = 8178;
  export let hint = false;

  type Entry = {
    kind: "reading" | "note";
    at: number;
    text?: string;
    seq?: number;
    ms?: number;
    window?: number;
    speech?: number;
    newest?: number;
    floor?: number;
    threshold?: number;
    hinted?: boolean;
    skippedSilent?: number;
    skippedStale?: number;
    ignored?: string;
    state?: string;
    position?: number;
    words?: number;
    moved?: boolean;
    confidence?: number;
    score?: number;
    used?: number;
    why?: string;
  };
  type Detector = { decision: string; floor: number; threshold: number; window: number; speech: number; newest: number };

  let entries: Entry[] = [];
  let detector: Detector | null = null;
  let voiceState = "";
  let voiceDetail = "";
  let gainText = "";
  let heardFromMain = false;
  let waited = false;
  let copied = "";

  function parse<T>(raw: unknown): T | null {
    try {
      return (typeof raw === "string" ? JSON.parse(raw) : raw) as T;
    } catch {
      return null;
    }
  }

  onMount(() => {
    const stops = [
      listen<unknown>("voice-log-dump", (e) => {
        const list = parse<Entry[]>(e.payload);
        if (Array.isArray(list)) {
          entries = list;
          heardFromMain = true;
        }
      }),
      listen<unknown>("voice-log-entry", (e) => {
        const entry = parse<Entry>(e.payload);
        if (entry) {
          heardFromMain = true;
          entries = [...entries, entry].slice(-300);
        }
      }),
      listen<unknown>("voice-detector", (e) => {
        const d = parse<Detector>(e.payload);
        if (d) detector = d;
      }),
      listen<unknown>("voice-status", (e) => {
        const s = parse<{ state: string; detail: string }>(e.payload);
        if (s) {
          voiceState = s.state;
          voiceDetail = s.detail;
        }
      }),
      listen<unknown>("audio-level", (e) => {
        const l = parse<{ rms: number; gain: number }>(e.payload);
        if (l) gainText = "level " + Math.round(l.rms) + " dB after gain " + (l.gain >= 0 ? "+" : "") + l.gain.toFixed(0) + " dB";
      }),
    ];
    invoke<string>("get_voice_status")
      .then((raw) => {
        const s = parse<{ state: string; detail: string }>(raw);
        if (s) {
          voiceState = s.state;
          voiceDetail = s.detail;
        }
      })
      .catch(() => {});
    emit("voice-log-request").catch(() => {});
    const timer = setTimeout(() => (waited = true), 1500);
    return () => {
      clearTimeout(timer);
      stops.forEach((p) => p.then((fn) => fn()));
    };
  });

  const clock = (at: number) => new Date(at).toLocaleTimeString([], { hour12: false });
  const db = (value: number | undefined) => (value === undefined ? "?" : Math.round(value) + " dB");
  const sec = (value: number | undefined) => (value === undefined ? "?" : value.toFixed(1) + " s");

  function outcome(e: Entry): string {
    if (e.kind === "note") return "note";
    if (e.ignored) return "ignored";
    if (e.moved) return "moved";
    if (e.state === "unsure" || (e.why ?? "").startsWith("no match") || (e.why ?? "").startsWith("unsure") || (e.why ?? "").includes("not believed")) return "miss";
    return "same";
  }

  function matcherText(e: Entry): string {
    if (e.ignored) return "not used: " + e.ignored;
    const where = e.position !== undefined && e.words ? "word " + e.position + " of " + e.words : "";
    const conf = e.confidence ? ", confidence " + e.confidence.toFixed(2) : "";
    const score = e.score ? ", score " + e.score.toFixed(1) : "";
    return (e.state ?? "?") + (where ? " at " + where : "") + (e.moved ? " (moved)" : "") + conf + score + (e.why ? " - " + e.why : "");
  }

  function detailText(e: Entry): string {
    return (
      "window " + sec(e.window) + ", speech " + sec(e.speech) + " (newest " + sec(e.newest) + ")" +
      " | room " + db(e.floor) + ", speech limit " + db(e.threshold) +
      " | skipped since last: silent " + (e.skippedSilent ?? 0) + ", stale " + (e.skippedStale ?? 0) +
      " | hint " + (e.hinted ? "on" : "off")
    );
  }

  $: readings = entries.filter((e) => e.kind === "reading");
  $: summary = (() => {
    if (readings.length === 0) return "No readings yet.";
    const times = readings.map((r) => r.ms ?? 0).sort((a, b) => a - b);
    const median = times[Math.floor(times.length / 2)];
    const count = (name: string) => readings.filter((r) => outcome(r) === name).length;
    return (
      readings.length + " readings. Time per reading: median " + median + " ms, slowest " + times[times.length - 1] + " ms. " +
      "Moved the notes " + count("moved") + ", same place " + count("same") + ", no fit " + count("miss") + ", not used " + count("ignored") + "."
    );
  })();
  $: shown = entries.slice(-60).reverse();

  function report(): string {
    const lines: string[] = [];
    lines.push("OpenPrompterPPT voice follow log");
    lines.push("Created: " + new Date().toLocaleString());
    lines.push(
      "Settings: model " + (model || "chosen automatically") + ", threads " + (threads > 0 ? threads : "automatic") +
        ", port " + port + ", notes hint " + (hint ? "on" : "off") + ", voice state " + (voiceState || "?") + (voiceDetail ? " (" + voiceDetail + ")" : "")
    );
    if (gainText) lines.push("Microphone now: " + gainText);
    if (detector) {
      lines.push("Detector now: room " + db(detector.floor) + ", speech limit " + db(detector.threshold) + ", window " + sec(detector.window) + ", speech in it " + sec(detector.speech) + ", last decision " + detector.decision);
    }
    lines.push("Summary: " + summary);
    lines.push("");
    for (const e of entries) {
      if (e.kind === "note") {
        lines.push(clock(e.at) + "  -- " + e.text);
        continue;
      }
      lines.push(clock(e.at) + '  #' + e.seq + "  " + e.ms + ' ms  heard: "' + e.text + '"');
      lines.push("          " + detailText(e));
      lines.push("          matcher: " + matcherText(e));
    }
    return lines.join("\n");
  }

  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  let copyWorked = false;

  async function copy() {
    const text = report();
    copyWorked = true;
    try {
      await navigator.clipboard.writeText(text);
      copied = "Text copied to clipboard. Paste it into a message.";
    } catch {
      // Older web views: use a temporary text box.
      const box = document.createElement("textarea");
      box.value = text;
      document.body.appendChild(box);
      box.select();
      try {
        document.execCommand("copy");
        copied = "Text copied to clipboard. Paste it into a message.";
      } catch {
        copyWorked = false;
        copied = "Could not copy. Select the text in the list and copy it by hand.";
      }
      box.remove();
    }
    if (copiedTimer) clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = ""), 4000);
  }

  function clear() {
    entries = [];
    emit("voice-log-clear").catch(() => {});
  }
</script>

<div class="log">
  <p class="note">
    What the speech recogniser heard, how loud the room was, and how the notes moved. After a test, press
    <b>Copy log</b> and paste it into a message.
  </p>

  <div class="detector" aria-live="off">
    {#if detector}
      <span>Room noise <b>{db(detector.floor)}</b></span>
      <span>Speech limit <b>{db(detector.threshold)}</b></span>
      <span>Speech in window <b>{sec(detector.speech)}</b> of {sec(detector.window)}</span>
      <span>Detector <b>{detector.decision}</b></span>
    {:else}
      <span>The detector reports here once voice follow is listening.</span>
    {/if}
    {#if gainText}<span>Mic: {gainText}</span>{/if}
  </div>

  <div class="row">
    <button type="button" class:done={copied && copyWorked} on:click={copy}>
      {copied && copyWorked ? "Copied ✓" : "Copy log"}
    </button>
    <button type="button" on:click={clear}>Clear</button>
    <span class="copied" class:failed={!copyWorked} role="status">{copied}</span>
  </div>
  <p class="summary">{summary}</p>

  {#if waited && !heardFromMain && entries.length === 0}
    <p class="note">Nothing received yet. The log fills in while the prompter window is open, voice follow is on and a slide has notes.</p>
  {/if}

  <ul class="entries">
    {#each shown as e}
      {#if e.kind === "note"}
        <li class="note-line"><span class="time">{clock(e.at)}</span> {e.text}</li>
      {:else}
        <li class="reading {outcome(e)}">
          <div class="top">
            <span class="time">{clock(e.at)}</span>
            <span class="seq">#{e.seq}</span>
            <span class="ms" class:slow={(e.ms ?? 0) > 1500}>{e.ms} ms</span>
            <span class="heard">“{e.text}”</span>
          </div>
          <div class="detail">{detailText(e)}</div>
          <div class="detail match">{matcherText(e)}</div>
        </li>
      {/if}
    {/each}
  </ul>
</div>

<style>
  .note {
    color: #9a9a9e;
    margin: 0.25rem 0 0.7rem;
  }
  .detector {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem 1.2rem;
    padding: 0.5rem 0.8rem;
    border-radius: 6px;
    background: #2c2c2e;
    color: #b8b8bc;
    margin-bottom: 0.6rem;
  }
  .detector b {
    color: #eee;
    font-weight: 600;
  }
  .row {
    display: flex;
    align-items: center;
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
  button:hover {
    background: #3a3a3c;
  }
  .copied {
    color: #8fe3a8;
  }
  .copied.failed {
    color: #ffb199;
  }
  button.done {
    background: #14391f;
    border-color: #3aa564;
    color: #8fe3a8;
  }
  .summary {
    color: #b8b8bc;
    margin: 0.6rem 0;
  }
  .entries {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 26rem;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }
  .reading {
    padding: 0.4rem 0.7rem;
    border-radius: 6px;
    background: #202023;
    border-left: 4px solid #5a5a5e;
  }
  .reading.moved {
    border-left-color: #3aa564;
  }
  .reading.miss {
    border-left-color: #d9a43b;
  }
  .reading.ignored {
    border-left-color: #d9573b;
  }
  .top {
    display: flex;
    flex-wrap: wrap;
    gap: 0.2rem 0.7rem;
    align-items: baseline;
  }
  .time,
  .seq {
    color: #8a8a8e;
    font-variant-numeric: tabular-nums;
  }
  .ms {
    color: #9ec5f0;
    font-variant-numeric: tabular-nums;
  }
  .ms.slow {
    color: #ffb199;
    font-weight: 600;
  }
  .heard {
    color: #eee;
  }
  .detail {
    font-size: 0.82em;
    color: #8f8f94;
    margin-top: 0.1rem;
  }
  .detail.match {
    color: #b8b8bc;
  }
  .note-line {
    color: #8a8a8e;
    font-style: italic;
    padding: 0.1rem 0.7rem;
  }
</style>
