<script lang="ts">
  import { onMount, tick } from "svelte";
  import { listen, emit } from "@tauri-apps/api/event";
  import { invoke } from "@tauri-apps/api/core";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import {
    DEFAULTS,
    fontStack,
    outlineColor,
    loadSettings,
    mergeSettings,
  } from "$lib/settings";
  import type { Settings } from "$lib/settings";
  import { loadFolderFonts } from "$lib/fonts";
  import { formatClock } from "$lib/clock";
  import { Follower, hintText } from "$lib/follow";
  import type { FollowState } from "$lib/follow";
  import { wordOffsets, offsetOfWord, wordAtOffset } from "$lib/voicepos";
  import { enableAutoscroll } from "$lib/autoscroll";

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
    // A page or section break in a Word / PDF document: a thin line, with an optional label.
    divider?: string;
  };

  let s: Settings = { ...DEFAULTS };

  // Ctrl+Alt+H hides or shows the top bar. null means "follow the setting".
  let barOverride: boolean | null = null;
  let barShown = true;
  $: barShown = barOverride ?? s.barPosition !== "off";
  // If the bar is switched off in the settings but brought back with the
  // hotkey, it appears at the top.
  let barAtBottom = false;
  $: barAtBottom = s.barPosition === "bottom";

  let status = "Waiting for PowerPoint...";
  let slide = 0;
  let total = 0;
  let mode = "";
  let notesHtml = "";
  let lastByType: Record<string, string> = {};

  // The name of the preset that was loaded last (shown if switched on).
  let presetName = "";
  async function refreshPresetName() {
    try {
      const raw = (await invoke("get_presets")) as {
        activeId?: string;
        presets?: { id?: string; name?: string }[];
      };
      const found = (raw.presets ?? []).find((p) => p.id === raw.activeId);
      presetName = found?.name ?? "";
    } catch (error) {
      presetName = "";
    }
  }

  // A short message when a preset loads, such as "Preset: Speaker one".
  let toast = "";
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  function showToast(text: string, ms = 2500) {
    toast = text;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toast = "";
    }, ms);
  }

  // A Word or PDF document in place of PowerPoint (see src-tauri/src/docsource.rs).
  let docName = ""; // the open document's file name, or "" when following PowerPoint
  let docMenu = false;
  let dropHint = false;
  let recent: { path: string; name: string; exists: boolean }[] = [];

  async function toggleDocMenu(event: MouseEvent) {
    event.stopPropagation();
    docMenu = !docMenu;
    if (docMenu) {
      recent = await invoke<typeof recent>("recent_documents").catch(() => []);
    }
  }

  let picking = false;

  async function openDocument(path?: string) {
    docMenu = false;
    // The file picker can take a moment to appear the first time, so a
    // second click does not open a second one.
    if (!path) {
      if (picking) return;
      picking = true;
    }
    try {
      const name = path
        ? await invoke<string>("open_document", { path })
        : await invoke<string | null>("pick_document");
      if (name) showToast("Opened " + name);
    } catch (e) {
      showToast(String(e), 6000);
    } finally {
      if (!path) picking = false;
    }
  }

  async function closeDocument() {
    docMenu = false;
    await invoke("close_document").catch(() => {});
    showToast("Back to PowerPoint");
  }

  // The text of the current slide's notes, and of the next slide's notes.
  let current: Paragraph[] = [];
  let ahead: { slide: number; plain: string; list: Paragraph[] } | null = null;

  // Builds (animation clicks) on the current slide. Only in a slideshow.
  // Video or audio on the slide (the bridge sends times in milliseconds).
  let video = { present: false, playing: false, position: 0, length: 0, error: "", note: "" };

  // Milliseconds as minutes and seconds, such as 1:25.
  function mmss(ms: number): string {
    const total = Math.max(0, Math.round(ms / 1000));
    const minutes = Math.floor(total / 60);
    const seconds = total % 60;
    return minutes + ":" + (seconds < 10 ? "0" : "") + seconds;
  }

  let clicksIndex = 0;
  let clicksCount = 0;

  // The PowerPoint link: ok (a deck is open), waiting, or lost (no reply).
  // ok: a deck is open. notRunning: PowerPoint is closed (the light blinks).
  // noDeck: PowerPoint is open but no deck is (the light pulses slowly).
  // lost: the PowerPoint link has stopped replying.
  let connection: "ok" | "notRunning" | "noDeck" | "lost" = "notRunning";

  // Whether PowerPoint is the window in focus (so a clicker would reach it).
  let pptFocused = false;
  let focusKnown = false; // stays false until the bridge reports focus
  let focusProcess = "";

  // The computer's time, for the top bar.
  let now = new Date();
  let clockText = "";
  $: clockText = formatClock(now, s.clock24h, s.clockSeconds);
  let lastBridgeMs = Date.now();
  // Set while this laptop is a display that is not linked to its host.
  let linkProblem = "";
  // A line about the two-laptop link, shown in the light's tooltip.
  let netNote = "";
  let connectionTitleBase = "";
  let connectionTitle = "";
  $: connectionTitleBase =
    connection === "ok"
      ? "Connected to PowerPoint"
      : connection === "notRunning"
        ? "PowerPoint is not running"
        : connection === "noDeck"
          ? "PowerPoint is open, with no presentation"
          : linkProblem
            ? "Not linked to the other laptop"
            : "No reply from the PowerPoint link";

  $: connectionTitle = connectionTitleBase + (netNote ? " \u00b7 " + netNote : "");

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

  // ---- Voice follow ----
  // The Rust side listens and sends the words it hears ("voice-text"). The
  // follower (follow.ts) works out where those words are in the notes, and
  // the page eases the notes to that spot.
  const follower = new Follower("");
  let offsets: number[] = [];
  let voiceTarget: number | null = null; // where the notes are easing to
  let voiceState = "off"; // from Rust: off, needsFiles, loading, listening, paused, error
  let voiceDetail = "";
  let voicePaused = false;
  let followState: FollowState = "waiting";
  let notesPlain = ""; // the notes as plain text, the way the follower counts their words

  // ---- The diagnostics log (shown in Settings > Voice Follow) ----
  // Kept here because the matcher lives in this window. The settings window
  // asks for the log when it opens and then receives each new line live.
  type LogEntry = Record<string, unknown>;
  let voiceLog: LogEntry[] = [];
  function pushLog(entry: LogEntry) {
    voiceLog = [...voiceLog, entry].slice(-300);
    emit("voice-log-entry", entry).catch(() => {});
  }
  function logNote(text: string) {
    pushLog({ kind: "note", at: Date.now(), text });
  }
  function sendLogDump() {
    emit("voice-log-dump", voiceLog).catch(() => {});
  }

  // ---- Giving the recogniser the notes as a hint (a setting, off by default) ----
  let hintSentFor = -1000;
  let hintOn = false;
  function sendHint(force = false) {
    const wanted = s.voiceFollow && s.voiceHint && notesPlain.length > 0;
    if (!wanted) {
      if (hintOn) {
        hintOn = false;
        invoke("set_voice_hint", { text: "" }).catch(() => {});
      }
      return;
    }
    const tokens = follower.tokens;
    if (tokens.length === 0) return;
    const position = follower.current().position;
    if (!force && Math.abs(position - hintSentFor) < 8) return;
    hintSentFor = position;
    hintOn = true;
    invoke("set_voice_hint", { text: hintText(notesPlain, tokens, position) }).catch(() => {});
  }

  // ---- Recording a session (Settings > Voice Follow > Diagnostics Log) ----
  // The Rust side records the sound; this adds what happened on the page, so
  // the session can be replayed and scored later (docs/VOICE-TUNING.md).
  let recording = false;
  function recordEvent(event: Record<string, unknown>) {
    if (recording) invoke("voice_record_event", { event }).catch(() => {});
  }
  // Where things stand, so a recording started mid-slide has the notes.
  function recordState() {
    recordEvent({ kind: "slide", slide, notes: notesPlain, words: follower.wordCount });
    const position = follower.current().position;
    if (position > 0) recordEvent({ kind: "move", word: position, by: "start" });
    if (voicePaused) recordEvent({ kind: "pause" });
  }
  function handleRecording(event: { payload: unknown }) {
    try {
      const raw = event.payload;
      const status = (typeof raw === "string" ? JSON.parse(raw) : raw) as { on: boolean };
      const was = recording;
      recording = !!status.on;
      if (recording && !was) recordState();
    } catch {
      // ignore
    }
  }
  $: {
    // Turning the setting on or off takes effect straight away.
    s.voiceFollow;
    s.voiceHint;
    sendHint(true);
  }
  const VOICE_EASE = 4; // higher = quicker catch up

  // Measure the notes again (new slide, new text size, window resized).
  // `restart` is true on a new slide: following starts again at the top.
  function rebuildFollower(restart: boolean) {
    if (!content) return;
    const texts = Array.from(content.querySelectorAll<HTMLElement>(":scope > .para .text")).map(
      (e) => e.textContent ?? ""
    );
    const keep = follower.current().position;
    notesPlain = texts.join("\n");
    follower.setNotes(notesPlain);
    offsets = wordOffsets(content);
    if (restart) {
      followState = "waiting";
      voiceTarget = null;
      logNote("Slide " + slide + ": " + follower.wordCount + " words of notes. Following starts at the top.");
      recordEvent({ kind: "slide", slide, notes: notesPlain, words: follower.wordCount });
    } else {
      follower.moveTo(keep);
    }
    sendHint(true);
  }

  // The operator moved the notes (wheel, nudge, top): voice follow carries on from there.
  function reanchor(y: number) {
    voiceTarget = null;
    if (offsets.length > 0) {
      const word = wordAtOffset(offsets, y);
      follower.moveTo(word);
      if (s.voiceFollow) logNote("You moved the notes. Following carries on from word " + word + ".");
      recordEvent({ kind: "move", word, by: "operator" });
      sendHint();
    }
  }

  function handleVoiceStatus(event: { payload: unknown }) {
    try {
      const raw = event.payload;
      const status = (typeof raw === "string" ? JSON.parse(raw) : raw) as { state: string; detail: string };
      voiceState = status.state;
      voiceDetail = status.detail;
    } catch {
      // ignore a bad status
    }
  }

  type Reading = {
    seq: number;
    text: string;
    ms: number;
    window?: number;
    speech?: number;
    newest?: number;
    floor?: number;
    threshold?: number;
    hinted?: boolean;
    skippedSilent?: number;
    skippedStale?: number;
    ignored?: string;
  };

  function handleVoiceText(event: { payload: unknown }) {
    if (!s.voiceFollow || slide === 0) return;
    try {
      const raw = event.payload;
      const heard = (typeof raw === "string" ? JSON.parse(raw) : raw) as Reading;
      const entry: LogEntry = { kind: "reading", at: Date.now(), slide, ...heard };
      if (voicePaused) {
        pushLog({ ...entry, ignored: "voice follow is paused" });
        return;
      }
      if (heard.ignored) {
        pushLog(entry);
        return;
      }
      const update = follower.hear(heard.text);
      followState = update.state;
      recordEvent({
        kind: "follow",
        seq: heard.seq,
        slide,
        position: update.position,
        state: update.state,
        moved: update.moved,
        confidence: Math.round(update.confidence * 1000) / 1000,
        why: update.why,
      });
      pushLog({
        ...entry,
        state: update.state,
        position: update.position,
        words: follower.wordCount,
        moved: update.moved,
        confidence: update.confidence,
        score: update.score,
        used: update.words,
        why: update.why,
      });
      if (update.moved && offsets.length > 0) {
        const y = offsetOfWord(offsets, update.position);
        if (y !== null) voiceTarget = y;
        sendHint();
      }
    } catch {
      // ignore a bad reading
    }
  }

  function setVoicePaused(paused: boolean) {
    voicePaused = paused;
    if (paused) voiceTarget = null;
    logNote(paused ? "Voice follow paused." : "Voice follow resumed.");
    recordEvent({ kind: paused ? "pause" : "resume" });
    invoke("set_voice_paused", { paused }).catch(() => {});
  }

  // What the voice label says, and whether to show it at all.
  let voiceLabel = "";
  $: voiceLabel = !s.voiceFollow
    ? ""
    : voicePaused
      ? "Voice paused"
      : voiceState === "needsFiles"
        ? "Voice: files missing"
        : voiceState === "error"
          ? "Voice: error"
          : voiceState === "loading"
            ? "Voice: starting..."
            : voiceState === "listening"
              ? followState === "unsure"
                ? "Voice: unsure"
                : followState === "following"
                  ? "Voice: following"
                  : "Voice: listening"
              : "";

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

  // Sets a colour variable, or removes it so the normal colour is used.
  function setOptionalColor(style: CSSStyleDeclaration, name: string, value: string) {
    if (value) style.setProperty(name, value);
    else style.removeProperty(name);
  }

  function applySettings(next: Settings) {
    const speedChanged = next.defaultSpeed !== s.defaultSpeed;
    const lookChanged = next.lookAheadMode !== s.lookAheadMode;
    // Changing the top bar setting takes over from the hotkey.
    if (next.barPosition !== s.barPosition) barOverride = null;
    s = next;
    onTop = next.keepOnTop;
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
    root.setProperty("--margin-top", next.marginTop + "px");
    root.setProperty("--margin-bottom", next.marginBottom + "px");
    root.setProperty("--outline-width", next.textOutlineWidth + "px");
    root.setProperty("--outline-color", outlineColor(next));
    root.setProperty("--band-color", next.bandColor);
    root.setProperty("--band-opacity", next.bandOpacity + "%");
    root.setProperty("--band-width", next.bandWidth + "%");
    root.setProperty("--band-scale", String(next.bandHeightScale));
    root.setProperty("--dim-amount", next.dimAmount + "%");
    root.setProperty("--strip-scale", String(next.stripScale / 100));
    root.setProperty("--strip-scale-inv", String(100 / next.stripScale));
    root.setProperty("--next-opacity", String(next.lookAheadOpacity / 100));
    root.setProperty("--bar-scale", String(next.barScale / 100));
    root.setProperty("--slide-info-scale", String(next.slideInfoScale / 100));
    root.setProperty("--builds-scale", String(next.buildsScale / 100));
    root.setProperty("--clock-scale", String(next.clockScale / 100));
    setOptionalColor(root, "--slide-info-color", next.slideInfoColor);
    setOptionalColor(root, "--builds-color", next.buildsColor);
    setOptionalColor(root, "--clock-color", next.clockColor);
    root.setProperty("--video-scale", String(next.videoScale / 100));
    setOptionalColor(root, "--video-color", next.videoColor);
    root.setProperty("--fw-scale", String(next.focusWarningScale / 100));
    root.setProperty("--fw-color", next.focusWarningColor || "#ff4d00");
    applyStripMargins(next);
    root.setProperty("--strip-ox", next.stripOffsetX + "px");

    if (lookChanged) renderNotes();
    tick().then(() => {
      layout();
      rebuildFollower(false);
    });
  }

  // The web strip margins can be large, but the page in the strip always
  // keeps at least 20px of width, however small the window is.
  const MIN_STRIP_WIDTH = 20;
  function applyStripMargins(next: Settings) {
    const room = Math.max(0, window.innerWidth - MIN_STRIP_WIDTH);
    const left = Math.min(next.stripMarginLeft, room);
    const right = Math.min(next.stripMarginRight, room - left);
    const root = document.documentElement.style;
    root.setProperty("--strip-ml", left + "px");
    root.setProperty("--strip-mr", right + "px");
  }

  function onStripResize() {
    applyStripMargins(s);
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
    if (voiceTarget !== null) {
      const gap = voiceTarget - pos;
      if (Math.abs(gap) < 0.5) {
        setPos(voiceTarget);
        voiceTarget = null;
      } else {
        setPos(pos + gap * (1 - Math.exp(-seconds * VOICE_EASE)));
      }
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
    reanchor(pos);
  }

  function onResize() {
    layout();
  }

  // "edit" becomes "Edit", "show" becomes "Show".
  function capitalise(text: string): string {
    return text.charAt(0).toUpperCase() + text.slice(1);
  }

  // What the top bar says about builds and video.
  let buildsText = "";
  let buildsVisible = false;
  $: buildsVisible = s.showBuilds && (clicksCount > 0 || s.buildsDisplay === "always");
  $: buildsText =
    s.buildsFormat === "left"
      ? clicksCount - clicksIndex + " Builds Left"
      : "Build " + clicksIndex + " of " + clicksCount;

  let videoShown = false;
  let focusWarningShown = false;
  let videoVisible = false;
  let videoLine1 = "";
  let videoLine2 = "";
  $: videoVisible = s.videoDisplay !== "off";
  $: {
    if (!video.present) {
      videoLine1 = "Not Playing";
      videoLine2 = "Remaining 0:00";
    } else if (video.error) {
      videoLine1 = "Video time unavailable";
      videoLine2 = "";
    } else {
      const started = video.playing || video.position > 0;
      videoLine1 = (video.playing ? "Playing " : started ? "Paused " : "Ready ") + mmss(video.position);
      videoLine2 = "Remaining " + (video.length > 0 ? mmss(video.length - video.position) : "--:--");
    }
  }
  $: videoShown = videoVisible && (video.present || s.videoDisplay === "always");

  // Show the large "not in focus" warning?
  $: focusWarningShown =
    s.focusWarning !== "off" && connection === "ok" && focusKnown && !pptFocused && mode !== "document";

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
      if (p.divider !== undefined) {
        out.push("<div class='doc-divider'>" + esc(p.divider) + "</div>");
        continue;
      }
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

  // The divider and notes shown after the current notes (look ahead).
  function nextBlockHtml(): string {
    if (s.lookAheadMode !== "inline") return "";
    if (!ahead) {
      const end = mode === "document" ? "End of document" : "End of notes";
      return "<div class='next-block'><div class='next-divider'>" + end + "</div></div>";
    }
    return (
      "<div class='next-block'>" +
      "<div class='next-divider'>Next &middot; Slide " + ahead.slide + "</div>" +
      toHtml(ahead.list) +
      "</div>"
    );
  }

  let restartFollow = false; // set when a new slide's notes are about to be drawn

  // Draws the notes (and the look ahead, if it is shown after them).
  function renderNotes() {
    if (slide === 0) {
      notesHtml = "";
      return;
    }
    notesHtml = toHtml(current) + nextBlockHtml();
    const fresh = restartFollow;
    restartFollow = false;
    tick().then(() => {
      layout();
      rebuildFollower(fresh);
    });
  }

  // How far down the notes the next slide's first paragraph starts, measured
  // from where this slide's notes start. Returns -1 if it is not shown.
  function nextStartOffset(): number {
    if (!content) return -1;
    const first = content.querySelector(".next-block .para") as HTMLElement | null;
    if (!first) return -1;
    return first.offsetTop - parseFloat(content.style.paddingTop || "0");
  }

  // Turns the bridge's paragraphs into a list, using plain text if needed.
  function listFrom(rich: Paragraph[] | undefined, plain: string): Paragraph[] {
    const list = rich ?? [];
    if (textLength(list) === 0 && plain.length > 0) {
      return plainToParagraphs(plain);
    }
    return list;
  }

  function handleBridge(event: { payload: string }) {
    // Any message at all, even a repeat, shows the PowerPoint link is alive.
    lastBridgeMs = Date.now();

    const data = JSON.parse(event.payload);

    // Work out the connection light first, so repeats still update it.
    if (data.type === "slide") {
      connection = "ok";
    } else if (data.type === "status") {
      if (data.state === "link_connected") {
        // Linked to the host laptop. Its slide, status and focus follow.
        linkProblem = "";
        return;
      }
      if (typeof data.state === "string" && data.state.startsWith("link_")) {
        connection = "lost";
        linkProblem = data.state;
      } else if (data.state === "bridge_stopped") connection = "lost";
      else if (data.state === "no_powerpoint") connection = "notRunning";
      else connection = "noDeck";
      if (!String(data.state).startsWith("link_")) linkProblem = "";
    }

    // The bridge repeats itself every 2 seconds; ignore exact repeats.
    if (lastByType[data.type] === event.payload) return;
    lastByType[data.type] = event.payload;

    if (data.type === "slide") {
      delete lastByType.status;

      // A new slide starts from the top. Editing notes on the same
      // slide keeps your place.
      const changed = data.slide !== slide || data.mode !== mode;
      if (changed) pending = 0;

      // If the slide we have moved to was already showing below the notes
      // as the "next" slide, keep the reading position instead of jumping
      // back to the top.
      let carry = -1;
      if (changed && s.lookAheadMode === "inline" && ahead && ahead.slide === data.slide) {
        carry = nextStartOffset();
      }

      slide = data.slide;
      total = data.total;
      mode = data.mode;
      docName = data.mode === "document" ? String(data.document ?? "") : "";
      current = listFrom(data.paragraphs, data.notes ?? "");

      if (data.next) {
        const nextPlain: string = data.next.notes ?? "";
        ahead = {
          slide: data.next.slide,
          plain: nextPlain,
          list: listFrom(data.next.paragraphs, nextPlain),
        };
      } else {
        ahead = null;
      }

      if (changed) {
        clicksIndex = 0;
        clicksCount = 0;
      }
      status = "";
      if (changed) restartFollow = true;
      renderNotes();

      let target = pos;
      if (changed) target = carry >= 0 ? Math.max(0, pos - carry) : 0;
      tick().then(() => setPos(target));
    } else if (data.type === "clicks") {
      clicksIndex = data.index;
      clicksCount = data.count;
    } else if (data.type === "video") {
      video = {
        present: data.present === true,
        playing: data.playing === true,
        position: Number(data.position) || 0,
        length: Number(data.length) || 0,
        error: typeof data.error === "string" ? data.error : "",
        note: typeof data.lengthNote === "string" ? data.lengthNote : "",
      };
    } else if (data.type === "focus") {
      pptFocused = data.powerpoint === true;
      focusKnown = true;
      focusProcess = typeof data.process === "string" ? data.process : "";
    } else if (data.type === "status") {
      delete lastByType.slide;
      delete lastByType.clicks;
      docName = ""; // a closed document, with PowerPoint not ready

      if (data.state === "no_powerpoint") {
        status = "PowerPoint is NOT running";
      } else if (data.state === "bridge_stopped") {
        status = "PowerPoint link stopped. Restarting...";
      } else if (data.state === "link_setup") {
        status = "Open Settings > Network and enter the host laptop's address and pairing code";
      } else if (data.state === "link_connecting") {
        status = "Connecting to the other laptop...";
      } else if (data.state === "link_denied") {
        status = "The other laptop refused the pairing code";
      } else if (data.state === "link_lost") {
        status = "Lost the link to the other laptop. Trying again...";
      } else {
        status = "No Open Presentation Found";
      }
      current = [];
      ahead = null;
      notesHtml = "";
      slide = 0;
      mode = "";
      pending = 0;
      clicksIndex = 0;
      clicksCount = 0;
      video = { present: false, playing: false, position: 0, length: 0, error: "", note: "" };
      tick().then(() => setPos(0));
    }
  }

  onMount(() => {
    loadSettings().then(applySettings);
    invoke<string>("get_voice_status")
      .then((raw) => handleVoiceStatus({ payload: raw }))
      .catch(() => {});
    invoke<unknown>("get_voice_recording")
      .then((raw) => handleRecording({ payload: raw }))
      .catch(() => {});
    refreshPresetName();
    // Fonts from the "fonts" folder change the size of the text, so
    // measure again once they have loaded.
    loadFolderFonts().then(() => layout());

    const unlisteners = [
      listen<string>("bridge-event", handleBridge),
      // Drop a Word or PDF file on the window to open it.
      getCurrentWebview().onDragDropEvent((event) => {
        const kind = event.payload.type;
        dropHint = kind === "enter" || kind === "over";
        if (kind === "drop" && event.payload.paths.length > 0) {
          openDocument(event.payload.paths[0]);
        }
      }),
      listen<string>("control", handleControl),
      // Companion / OSC opened or closed a document.
      listen<{ text: string; error: boolean }>("document-message", (event) => {
        showToast(event.payload.text, event.payload.error ? 6000 : 2500);
      }),
      listen<unknown>("voice-status", handleVoiceStatus),
      listen<unknown>("voice-text", handleVoiceText),
      listen<unknown>("voice-recording", handleRecording),
      listen<unknown>("voice-log-request", sendLogDump),
      listen<unknown>("voice-log-clear", () => {
        voiceLog = [];
      }),
      listen<boolean>("ontop", (event) => {
        onTop = event.payload;
      }),
      listen<string>("toast", (event) => showToast(event.payload)),
      listen<string>("net-status", (event) => {
        try {
          const info = JSON.parse(event.payload);
          netNote =
            info.role === "standalone" || !info.detail
              ? ""
              : (info.role === "host" ? "Host: " : "Display: ") + info.detail;
        } catch {
          netNote = "";
        }
      }),
      listen<string>("presets-active", () => refreshPresetName()),
      listen<unknown>("presets-replaced", () => refreshPresetName()),
      listen<unknown>("presets-changed", () => refreshPresetName()),
      listen<string>("preset-applied", (event) => {
        showToast("Preset: " + event.payload);
      }),
      listen<unknown>("settings-changed", (event) => {
        applySettings(mergeSettings(event.payload));
      }),
    ];

    viewport.addEventListener("wheel", onWheel, { passive: true });
    // Middle-click scrolling over the notes. Voice follow carries on from
    // wherever the notes are left.
    const stopAutoscroll = enableAutoscroll({
      pick: (target) =>
        target instanceof Node && viewport.contains(target)
          ? (dy) => {
              voiceTarget = null;
              pending = 0;
              setPos(pos + dy);
            }
          : null,
      onEnd: () => reanchor(pos),
      // This window never takes focus, so losing it means nothing here.
      stopOnBlur: false,
    });
    window.addEventListener("resize", onResize);
    window.addEventListener("resize", onStripResize);
    const resizeObserver = new ResizeObserver(() => {
      layout();
      rebuildFollower(false);
    });
    resizeObserver.observe(viewport);
    frameId = requestAnimationFrame(frame);

    // If the PowerPoint link goes quiet for 6 seconds, show it as lost.
    const clockTimer = setInterval(() => {
      now = new Date();
    }, 1000);

    const watchdog = setInterval(() => {
      if (Date.now() - lastBridgeMs > 6000) connection = "lost";
    }, 1000);

    return () => {
      for (const unlisten of unlisteners) {
        unlisten.then((fn) => fn());
      }
      viewport.removeEventListener("wheel", onWheel);
      stopAutoscroll();
      window.removeEventListener("resize", onResize);
      window.removeEventListener("resize", onStripResize);
      cancelAnimationFrame(frameId);
      clearInterval(watchdog);
      clearInterval(clockTimer);
      resizeObserver.disconnect();
    };
  });

  // ---- Status for remote controllers (the Bitfocus Companion module) ----
  // Whenever something a button might show changes, tell the Rust side,
  // which passes it on to Companion over OSC. Only changes are sent.
  let remoteStatusSent = "";
  $: {
    const remoteStatus = JSON.stringify({
      playing,
      speed: level,
      slide,
      total,
      mode,
      document: docName,
      builds: clicksIndex,
      buildsTotal: clicksCount,
      connection,
      pptFocused,
      voiceFollow: s.voiceFollow,
      voicePaused,
      voiceState,
      followState,
      onTop,
      bar: barShown,
      textSize: s.fontSize,
      preset: presetName,
      videoPresent: video.present,
      videoPlaying: video.playing,
      videoPosition: Math.round(video.position / 1000),
      videoLength: Math.round(video.length / 1000),
    });
    if (remoteStatus !== remoteStatusSent) {
      remoteStatusSent = remoteStatus;
      invoke("set_remote_status", { status: remoteStatus }).catch(() => {});
    }
  }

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
    if (command === "up") {
      pending -= s.nudge;
      reanchor(pos + pending);
    }
    if (command === "down") {
      pending += s.nudge;
      reanchor(pos + pending);
    }
    if (command === "top") {
      pending = 0;
      setPos(0);
      reanchor(0);
    }
    if (command === "voice") setVoicePaused(!voicePaused);
    if (command === "voice:on") setVoicePaused(false);
    if (command === "voice:off") setVoicePaused(true);
    if (command === "bar") {
      barOverride = !(barOverride ?? s.barPosition !== "off");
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
    <div class="bar" class:bottom-bar={barAtBottom}>
      <div class="left">
        <div class="line">
          <span class="mode-cell keep">
            {#if s.showConnectionLight}
              <span class="light-wrap">
                <span
                  class="light"
                  class:ok={connection === "ok"}
                  class:not-running={connection === "notRunning"}
                  class:no-deck={connection === "noDeck"}
                  class:lost={connection === "lost"}
                ></span>
                <span class="tip">{connectionTitle}</span>
              </span>
            {/if}
            <span class="info-slide mode-text">{mode ? capitalise(mode) + " Mode" : ""}</span>
          </span>
          {#if s.showFocusIndicator && mode !== "document"}
            <span
              class="focus focus-cell keep"
              class:in-focus={pptFocused}
              class:unknown={!(connection === "ok" && focusKnown)}
              title={"Window in focus: " + (focusProcess || "unknown")}
            >
              {pptFocused ? "PowerPoint in Focus" : "PowerPoint not in Focus"}
            </span>
          {/if}
          <span class="builds-cell info-builds keep" class:unknown={!buildsVisible}>{buildsText}</span>
        </div>
        <div class="line clock-line">
          {#if s.showClock}
            <span class="info-clock keep">{clockText}</span>
          {/if}
        </div>
      </div>

      <div class="middle">
        {#if status}
          <span class="info-slide status-text">{status}</span>
        {:else if mode === "document"}
          <span class="slide-big info-slide keep doc-name" title={docName}>{docName}</span>
        {:else}
          <span class="slide-big info-slide keep">SLIDE {slide} of {total}</span>
        {/if}
      </div>

      <div class="video" class:unknown={!videoShown} title={video.error || video.note}>
        <span class="line info-video keep">{videoLine1}</span>
        <span class="line info-video keep">{videoLine2}</span>
      </div>

      <div class="right">
        <span class="line keep">
          <span class="ctl-text">
            {playing ? "Playing" : "Paused"}
            &middot; Speed {level}
            {#if s.voiceFollow}&middot; {voicePaused ? "Voice Paused" : "Voice"}{/if}
            {#if onTop}&middot; On-Top{/if}
            &middot;
          </span>
          <span class="doc-menu-wrap">
            <button class="link" on:click={toggleDocMenu}>{docName ? "Document" : "Open"}</button>
            {#if docMenu}
              <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
              <div class="doc-menu" on:click|stopPropagation>
                <button on:click={() => openDocument()}>Open Word or PDF...</button>
                {#if recent.length}
                  <div class="doc-recent-title">Recent</div>
                {/if}
                {#each recent as r (r.path)}
                  <button class="doc-recent" disabled={!r.exists} title={r.path} on:click={() => openDocument(r.path)}>
                    {r.name}{r.exists ? "" : " (missing)"}
                  </button>
                {/each}
                {#if docName}
                  <button class="doc-close" on:click={closeDocument}>Close document, back to PowerPoint</button>
                {/if}
              </div>
            {/if}
          </span>
          <span class="ctl-text">&middot;</span>
          <button class="link settings-link" on:click={openSettings}>Settings</button>
        </span>
        <span class="line preset-name keep">{s.showPresetName && presetName ? presetName : ""}</span>
      </div>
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

  <!-- The notes sit in .viewport, inside the margins. The background web strip
       and the warnings fill the whole area. -->
  <div class="viewport-area">
    {#if s.stripEnabled && s.stripHeight > 0 && s.stripPosition === "background" && s.stripUrl}
      <div class="strip-bg">
        <div class="iframe-wrapper">
          <iframe title="Web strip background" src={s.stripUrl}></iframe>
        </div>
      </div>
    {/if}

    {#if focusWarningShown}
      <div class="focus-warning" class:fw-top={s.focusWarning === "top"}>
        Clicker Disabled - PowerPoint not in Focus
      </div>
    {/if}
    <div class="viewport" bind:this={viewport}>
      {#if s.bandEnabled}
        <div class="band"></div>
      {/if}
      <div class="notes" class:outlined={s.textOutlineWidth > 0} bind:this={content}>{@html notesHtml}</div>
      {#if s.dimOutside}
        <div class="dim dim-top"></div>
        <div class="dim dim-bottom"></div>
      {/if}
    </div>
    {#if s.voiceFollow && s.voiceIndicator && voiceLabel}
      <div
        class="voice-pill"
        class:good={voiceLabel === "Voice: following"}
        class:warn={voiceLabel === "Voice: unsure" || voiceLabel === "Voice paused"}
        class:bad={voiceLabel === "Voice: error" || voiceLabel === "Voice: files missing"}
        title={voiceDetail}
      >
        {voiceLabel}
      </div>
    {/if}
  </div>

  {#if s.lookAheadMode === "strip" && slide > 0 && mode !== "document"}
    <div class="lookahead">
      <div class="lookahead-title">
        {#if ahead}Next &middot; Slide {ahead.slide}{:else}Last slide{/if}
      </div>
      <div class="lookahead-text">
        {#if ahead}{ahead.plain || "(no notes)"}{/if}
      </div>
    </div>
  {/if}

  {#if toast}
    <div class="toast">{toast}</div>
  {/if}
  {#if dropHint}
    <div class="drop-hint">Drop a Word (.docx) or PDF file to open it</div>
  {/if}
</main>
<svelte:window on:click={() => (docMenu = false)} on:keydown={(e) => e.key === "Escape" && (docMenu = false)} />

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
    align-items: flex-start;
    justify-content: space-between;
    gap: 1.2em;
    box-sizing: border-box;
    /* Always two lines high, so text appearing or going away never moves
       the notes. */
    height: 3.4em;
    padding: 0.35em 1.5rem;
    position: relative;
    container-type: inline-size;
    font-family: Segoe UI;
    font-size: calc(0.9rem * var(--bar-scale, 1));
    opacity: 1;
    color: #999999;
  }
  .bar.bottom-bar {
    order: 5;
  }
  .bar .line {
    display: block;
    line-height: 1.35;
    min-height: 1.35em;
  }
  .left {
    flex: none;
  }
  .left .line {
    display: flex;
    align-items: baseline;
    gap: 1.2em;
  }
  .mode-cell {
    min-width: 7.5em;
  }
  .focus-cell {
    min-width: 11.5em;
  }
  .builds-cell {
    min-width: 6.5em;
  }
  .middle {
    flex: 1;
    min-width: 0;
    text-align: center;
  }
  .info-slide.slide-big {
    font-size: calc(1.9em * var(--slide-info-scale, 1));
    line-height: 1;
  }
  .status-text {
    line-height: 1.35;
  }
  .video {
    flex: none;
    min-width: 9em;
  }
  .info-video {
    font-size: calc(1em * var(--video-scale, 1));
    color: var(--video-color, inherit);
  }
  .unknown {
    visibility: hidden;
  }
  .keep {
    white-space: nowrap;
  }
  .right {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
  }
  .preset-name {
    opacity: 0.85;
  }
  .light-wrap {
    position: relative;
    display: inline-block;
  }
  .light-wrap .tip {
    display: none;
    position: absolute;
    left: 0;
    top: 1.6em;
    z-index: 20;
    padding: 0.3em 0.7em;
    background: #3a3a3a;
    color: #ffffff;
    border-radius: 6px;
    white-space: nowrap;
  }
  .light-wrap:hover .tip {
    display: block;
  }

  /* A narrow window drops the small details one step at a time. The slide
     count stays big in the middle, and Settings stays reachable. The widths
     are in em, so they follow the top bar size setting. */
  @container (max-width: 82em) {
    .focus-cell {
      display: none;
    }
  }
  @container (max-width: 68em) {
    .builds-cell,
    .video {
      display: none;
    }
    .preset-name {
      visibility: hidden;
    }
  }
  @container (max-width: 50em) {
    .mode-text,
    .left .clock-line,
    .ctl-text {
      display: none;
    }
    /* Without the dot between them, room so the two hover pills don't overlap. */
    .link.settings-link {
      margin-left: 0.7rem;
    }
    .mode-cell {
      min-width: 0;
    }
    .middle {
      position: absolute;
      left: 0;
      right: 0;
      top: 0.35em;
      pointer-events: none;
    }
    .left,
    .right {
      position: relative;
      z-index: 2;
    }
  }

  .focus-warning {
    position: absolute;
    left: 8%;
    right: 8%;
    bottom: 0.8rem;
    z-index: 6;
    padding: 0.5em 1em;
    box-sizing: border-box;
    text-align: center;
    border-radius: 999px;
    background: var(--fw-color, #ff4d00);
    color: #ffffff;
    font-family: Segoe UI, sans-serif;
    font-size: calc(2rem * var(--fw-scale, 1));
    pointer-events: none;
  }
  .focus-warning.fw-top {
    bottom: auto;
    top: 0.8rem;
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
    position: relative;
    z-index: 1;
    background: #3a3a3a;
    color: #ffffff;
    text-decoration: none;
  }
  .voice-pill {
    position: absolute;
    right: 0.6rem;
    top: 0.5rem;
    z-index: 5;
    padding: 0.15rem 0.7rem;
    border-radius: 999px;
    background: rgba(40, 40, 44, 0.85);
    color: #d0d0d4;
    font-family: sans-serif;
    font-size: 0.85rem;
    pointer-events: none;
  }
  .voice-pill.good {
    background: rgba(20, 90, 45, 0.9);
    color: #b5f2c8;
  }
  .voice-pill.warn {
    background: rgba(120, 90, 15, 0.92);
    color: #ffe3a0;
  }
  .voice-pill.bad {
    background: rgba(130, 40, 25, 0.92);
    color: #ffc4b4;
  }
  .doc-menu-wrap {
    position: relative;
  }
  .doc-menu {
    position: absolute;
    right: -0.6rem;
    top: 1.6em;
    z-index: 20;
    display: flex;
    flex-direction: column;
    min-width: 16rem;
    max-width: 28rem;
    padding: 0.3rem;
    background: #2a2a2a;
    border: 1px solid rgba(255, 255, 255, 0.2);
    border-radius: 0.5rem;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.5);
    font-family: sans-serif;
    font-size: 0.95rem;
  }
  .doc-menu button {
    padding: 0.45rem 0.7rem;
    background: none;
    border: none;
    border-radius: 0.35rem;
    color: #ffffff;
    font: inherit;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
  }
  .doc-menu button:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.12);
  }
  .doc-menu .doc-recent-title {
    margin: 0.25rem 0.2rem 0.1rem;
    padding: 0.35rem 0.5rem 0.1rem;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
    color: #8a8a8a;
    font-size: 0.75rem;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }
  .doc-menu .doc-recent {
    padding: 0.3rem 0.7rem;
    font-size: 0.85rem;
  }
  .doc-menu button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .doc-menu .doc-close {
    margin-top: 0.25rem;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
    border-radius: 0 0 0.35rem 0.35rem;
  }
  .doc-name {
    display: inline-block;
    max-width: 40vw;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    vertical-align: bottom;
  }
  .drop-hint {
    position: fixed;
    inset: 1rem;
    z-index: 30;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 3px dashed rgba(255, 255, 255, 0.6);
    border-radius: 1rem;
    background: rgba(0, 0, 0, 0.6);
    color: #ffffff;
    font-family: sans-serif;
    font-size: 1.6rem;
    pointer-events: none;
  }
  .toast {
    position: fixed;
    left: 50%;
    bottom: 1.2rem;
    transform: translateX(-50%);
    z-index: 10;
    padding: 0.4rem 1.1rem;
    background: #3a3a3a;
    color: #ffffff;
    border-radius: 999px;
    font-family: sans-serif;
    font-size: 1rem;
    pointer-events: none;
  }
  .light {
    display: inline-block;
    width: 0.7em;
    height: 0.7em;
    margin-right: 0.6em;
    border-radius: 50%;
    background: #777777;
  }
  .light.ok {
    background: #3ddc84;
    box-shadow: 0 0 6px #3ddc84;
  }
  .light.not-running {
    background: #f5b942;
    animation: blink 1s steps(1, end) infinite;
  }
  .light.no-deck {
    background: #f5b942;
    animation: pulse 2.6s ease-in-out infinite;
  }
  @keyframes blink {
    0%,
    49% {
      opacity: 1;
    }
    50%,
    100% {
      opacity: 0.15;
    }
  }
  @keyframes pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.3;
    }
  }
  .info-slide {
    font-size: calc(1em * var(--slide-info-scale, 1));
    color: var(--slide-info-color, inherit);
  }
  .info-builds {
    font-size: calc(1em * var(--builds-scale, 1));
    color: var(--builds-color, inherit);
  }
  .info-clock {
    font-size: calc(1em * var(--clock-scale, 1));
    color: var(--clock-color, inherit);
  }
  .focus {
    color: #ff9c6b;
  }
  .focus.in-focus {
    color: #3ddc84;
  }
  .light.lost {
    background: #ff5c5c;
    box-shadow: 0 0 6px #ff5c5c;
  }
  .strip {
    order: 1;
    flex: none;
    overflow: hidden;
    position: relative;
    box-sizing: border-box;
    padding-left: var(--strip-ml, 0px);
    padding-right: var(--strip-mr, 0px);
  }
  .strip.bottom {
    order: 4;
  }
  .strip-bg {
    position: absolute;
    inset: 0;
    z-index: 0;
    pointer-events: none;
    opacity: 0.35;
    overflow: hidden;
    box-sizing: border-box;
    padding-left: var(--strip-ml, 0px);
    padding-right: var(--strip-mr, 0px);
  }
  .iframe-wrapper {
    margin-left: var(--strip-ox, 0px);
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
  .viewport-area {
    order: 2;
    flex: 1;
    position: relative;
    overflow: hidden;
  }
  .viewport {
    position: absolute;
    left: 0;
    right: 0;
    top: var(--margin-top, 0px);
    bottom: var(--margin-bottom, 0px);
    overflow: hidden;
    padding: 0 var(--margin-right, 24px) 0 var(--margin-left, 24px);
  }
  /* An outline round the letters, drawn behind them so they keep their shape.
     The stroke is twice the width because half of it is under the letter. */
  .notes.outlined {
    -webkit-text-stroke: calc(var(--outline-width, 2px) * 2) var(--outline-color, #000000);
    paint-order: stroke fill;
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
  .notes :global(.next-block) {
    margin-top: 0.8em;
    opacity: var(--next-opacity, 0.45);
  }
  .notes :global(.doc-divider) {
    margin: 0.5em 0 0.9em;
    padding-top: 0.3em;
    border-top: 1px solid currentColor;
    opacity: 0.5;
    font-size: 0.45em;
    letter-spacing: 0.12em;
    text-transform: uppercase;
  }
  .notes :global(.next-divider) {
    margin: 0.6em 0 0.8em;
    padding-top: 0.4em;
    border-top: 2px solid currentColor;
    font-size: 0.55em;
    letter-spacing: 0.12em;
    text-transform: uppercase;
  }
  .lookahead {
    /* A row of its own below the notes. The notes area gets shorter to make
       room, so the notes are cut off above it instead of running underneath. */
    order: 3;
    flex: none;
    padding: 0.5rem 1rem 0.6rem;
    border-top: 1px solid rgba(255, 255, 255, 0.2);
    color: var(--text-color, #ffffff);
    font-family: var(--font-family, sans-serif);
    opacity: var(--next-opacity, 0.45);
  }
  .lookahead-title {
    margin-bottom: 0.25rem;
    line-height: 1.2;
    font-size: 0.8rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
  .lookahead-text {
    display: -webkit-box;
    -webkit-line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
    font-size: calc(var(--font-size, 32px) * 0.55);
    line-height: 1.35;
    /* Always room for three lines, so the notes above do not jump around. */
    height: calc(3 * 1.35 * var(--font-size, 32px) * 0.55);
    white-space: pre-line;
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
    /* Stops where the band starts, however thick the band is. */
    height: calc(
      var(--band-top, 0px) -
        (var(--font-size, 32px) * var(--line-height, 1.5) * (var(--band-scale, 1) - 1)) / 2
    );
  }
  .dim-bottom {
    /* Starts where the band ends, however thick the band is. */
    top: calc(
      var(--band-top, 0px) +
        (var(--font-size, 32px) * var(--line-height, 1.5) * (var(--band-scale, 1) + 1)) / 2
    );
    bottom: 0;
  }
</style>
