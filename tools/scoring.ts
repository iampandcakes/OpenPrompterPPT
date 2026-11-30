// scoring.ts
//
// Scores how well voice follow kept up with a recorded session. Used by
// tools/score.ts (the command) and tests/scoring.test.ts.
//
// It needs two things from the session folder:
//   - a "run": events.jsonl (what happened live) or a replay-....jsonl (the
//     same sound replayed by src-tauri/examples/replay.rs). Its slides and
//     readings are played through the matcher (follow.ts) again, so a change
//     of tuning can be tried in seconds without asking Whisper again.
//   - reference.jsonl: every word really said, and when (also made by the
//     replay tool). These are lined up with each slide's notes to find where
//     the speaker really was at each moment.
//
// Then, every quarter of a second while the speaker is on script, it
// compares where the notes line was with where the speaker was.

import { Follower, locate, tokenize, similarity, DEFAULT_TUNING } from "../src/lib/follow.ts";
import type { Token, Tuning, FollowState } from "../src/lib/follow.ts";

export type Event = { t: number; kind: string; [key: string]: unknown };

// Events are put in time order. Pass inOrder = true to keep the file's order
// (the reference words, whose order is what was said).
export function parseLines(text: string, inOrder = false): Event[] {
  const out: Event[] = [];
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    try {
      const value = JSON.parse(line);
      if (value && typeof value === "object" && typeof value.kind === "string") {
        out.push({ ...value, t: Number(value.t ?? 0) });
      }
    } catch {
      // skip a damaged line
    }
  }
  return inOrder ? out : out.sort((a, b) => a.t - b.t);
}

// ---------------------------------------------------------------------
// Slides, pauses
// ---------------------------------------------------------------------

export type Slide = {
  index: number; // 0, 1, 2... in the order shown (the same slide may be shown twice)
  slide: number; // its number in PowerPoint
  start: number;
  end: number;
  text: string;
  tokens: Token[];
};

export function slidesOf(events: Event[], endTime: number): Slide[] {
  const slides: Slide[] = [];
  for (const e of events) {
    if (e.kind !== "slide") continue;
    const text = String(e.notes ?? "");
    if (slides.length > 0) {
      const last = slides[slides.length - 1];
      // The same notes again straight away (a recording's first state, then
      // the page re-measuring) is not a new slide.
      if (last.text === text && e.t - last.start < 0.5) continue;
      last.end = e.t;
    }
    slides.push({ index: slides.length, slide: Number(e.slide ?? 0), start: e.t, end: endTime, text, tokens: tokenize(text) });
  }
  return slides;
}

// The times voice follow was paused, as [from, to) pairs.
export function pausesOf(events: Event[], endTime: number): [number, number][] {
  const out: [number, number][] = [];
  let since: number | null = null;
  for (const e of events) {
    if (e.kind === "pause" && since === null) since = e.t;
    if (e.kind === "resume" && since !== null) {
      out.push([since, e.t]);
      since = null;
    }
  }
  if (since !== null) out.push([since, endTime]);
  return out;
}

// ---------------------------------------------------------------------
// The reference: where the speaker really was
// ---------------------------------------------------------------------

export type RefPoint = { t: number; position: number; word: string };

const REF_WINDOW = 8; // words lined up at a time
const REF_MIN_WORDS = 4;
const REF_CONFIDENCE = 0.65;
const REF_JUMP_CONFIDENCE = 0.85;

// For each slide, the moments the speaker was clearly on script and the
// notes word they had reached. Ad-libs (words that do not fit the notes well)
// leave no points, so those stretches are not scored.
//
// Words are lined up a few at a time, so just after a skip or an ad-lib the
// window still holds words from before, and the first few new words are not
// placed. Once the window settles, those words are filled in after all
// (counting back from the new place), as long as each really is the notes
// word it lands on. Without this the reference would trail the speaker for a
// few words after every skip, and voice follow catching up quickly would be
// counted as a wrong jump.
export function referencePoints(slides: Slide[], words: Event[]): RefPoint[][] {
  return slides.map((slide) => {
    const points: RefPoint[] = [];
    if (slide.tokens.length === 0) return points;
    const window: { word: string; t: number; raw: string }[] = [];
    let last: number | null = null;
    let lastT = -Infinity;
    let previousT = -Infinity;
    for (const w of words) {
      // Whisper's word times can overlap a little where its segments meet.
      // The words are in the order said, so time never goes backwards.
      const t = Math.max(previousT, Number(w.end ?? w.t));
      previousT = t;
      if (t < slide.start || t >= slide.end) continue;
      const raw = String(w.word ?? "");
      for (const token of tokenize(raw)) window.push({ word: token.word, t, raw });
      while (window.length > REF_WINDOW) window.shift();
      if (window.length < REF_MIN_WORDS) continue;
      const fit = locate(slide.tokens, window.map((x) => x.word), last);
      if (!fit || fit.confidence < REF_CONFIDENCE) continue;
      const step = last === null ? 0 : fit.end - last;
      if (last !== null && (step < -20 || step > 40) && fit.confidence < REF_JUMP_CONFIDENCE) continue;

      // Fill in the words since the last placed one, newest first.
      let position = fit.end;
      const filled: RefPoint[] = [];
      for (let j = window.length - 2; j >= 0 && window[j].t > lastT; j--) {
        position -= 1;
        if (position <= 0) break;
        if (similarity(window[j].word, slide.tokens[position - 1]) >= 0.7) {
          filled.push({ t: window[j].t, position, word: window[j].raw });
        }
      }
      points.push(...filled.reverse());
      last = fit.end;
      lastT = t;
      points.push({ t, position: fit.end, word: raw });
    }
    return points;
  });
}

// ---------------------------------------------------------------------
// Playing the run through the matcher
// ---------------------------------------------------------------------

export type Step = { t: number; position: number; state: FollowState; moved: boolean; text: string; why: string };

export type RunOptions = { tuning?: Partial<Tuning>; nudges?: boolean };

export type Run = { steps: Step[][]; ms: number[]; readings: number; used: number };

export function runMatcher(events: Event[], slides: Slide[], options: RunOptions = {}): Run {
  const follower = new Follower("", options.tuning ?? {});
  const steps: Step[][] = slides.map(() => []);
  const ms: number[] = [];
  let current = -1;
  let paused = false;
  let readings = 0;
  let used = 0;
  for (const e of events) {
    if (e.kind === "slide") {
      // Keep in step with slidesOf (which drops repeats).
      const next = slides.findIndex((s, i) => i > current && s.start === e.t);
      if (next >= 0) {
        current = next;
        follower.setNotes(slides[current].text);
        steps[current].push({ t: e.t, position: 0, state: "waiting", moved: false, text: "", why: "new slide" });
      }
      continue;
    }
    if (current < 0) continue;
    if (e.kind === "pause") paused = true;
    if (e.kind === "resume") paused = false;
    if (e.kind === "move") {
      // "start" is where the notes were when a recording began: always used.
      // The operator's own nudges are only used if asked, since a replay
      // with other settings would not have needed the same ones.
      if (e.by === "start" || options.nudges) {
        follower.moveTo(Number(e.word ?? 0));
        const now = follower.current();
        steps[current].push({ t: e.t, position: now.position, state: now.state, moved: true, text: "", why: "moved by " + e.by });
      }
    }
    if (e.kind === "reading") {
      readings++;
      // realMs: a replay with a fixed time (--ms) also keeps the real time.
      const took = typeof e.realMs === "number" ? e.realMs : e.ms;
      if (typeof took === "number") ms.push(took);
      if (paused || e.ignored) continue;
      used++;
      const update = follower.hear(String(e.text ?? ""));
      steps[current].push({ t: e.t, position: update.position, state: update.state, moved: update.moved, text: String(e.text ?? ""), why: update.why });
    }
  }
  return { steps, ms, readings, used };
}

// ---------------------------------------------------------------------
// The scores
// ---------------------------------------------------------------------

export type Problem = { t: number; slide: number; what: string; heard: string };

export type Scores = {
  scoredSeconds: number; // time the speaker was on script (what is scored)
  medianLag: number; // seconds the notes line was behind the speaker (negative: ahead)
  p90Lag: number;
  onTrack: number; // share of the time within ON_TRACK_WORDS of the speaker, 0-1
  unsure: number; // share of the time it said "unsure"
  wrongJumps: Problem[];
  stalls: Problem[]; // speaker read on 25+ words and the notes did not move
  longestStall: number; // seconds
  readings: number;
  msMedian: number;
  msP90: number;
};

export const ON_TRACK_WORDS = 12; // about one or two lines of notes
const SAMPLE = 0.25;
const KNOWN_FOR = 3; // a reference point is good for this long
const STALL_WORDS = 25;
const WRONG_JUMP_WORDS = 20;

function percentile(values: number[], p: number): number {
  if (values.length === 0) return NaN;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))];
}

function lastAtOrBefore<T extends { t: number }>(list: T[], t: number): T | null {
  let lo = 0;
  let hi = list.length - 1;
  let found: T | null = null;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (list[mid].t <= t) {
      found = list[mid];
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return found;
}

export function mmss(t: number): string {
  const s = Math.max(0, Math.floor(t));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const two = (n: number) => String(n).padStart(2, "0");
  return (h > 0 ? h + ":" + two(m) : String(m)) + ":" + two(s % 60);
}

export function scoreRun(slides: Slide[], refs: RefPoint[][], run: Run, pauses: [number, number][]): Scores {
  const lags: number[] = [];
  let samples = 0;
  let onTrack = 0;
  let unsure = 0;
  const wrongJumps: Problem[] = [];
  const stalls: Problem[] = [];
  let longestStall = 0;
  const paused = (t: number) => pauses.some(([a, b]) => t >= a && t < b);

  slides.forEach((slide, k) => {
    const points = refs[k];
    const steps = run.steps[k];
    if (points.length === 0 || slide.tokens.length === 0) return;

    // Wrong jumps: a move that took the notes well away from the speaker.
    let previous = 0;
    for (const step of steps) {
      if (step.moved && !step.why.startsWith("moved by")) {
        const ref = lastAtOrBefore(points, step.t);
        if (ref && step.t - ref.t <= KNOWN_FOR) {
          const before = Math.abs(previous - ref.position);
          const after = Math.abs(step.position - ref.position);
          if (after > WRONG_JUMP_WORDS && after > before + 10) {
            wrongJumps.push({
              t: step.t,
              slide: slide.slide,
              what: "jumped from word " + previous + " to " + step.position + "; the speaker was at word " + ref.position,
              heard: step.text,
            });
          }
        }
      }
      previous = step.position;
    }

    // Sample through the slide.
    let stallFrom: { t: number; ref: number; position: number } | null = null;
    const endStall = (t: number, ref: number) => {
      if (stallFrom && ref - stallFrom.ref >= STALL_WORDS) {
        const seconds = t - stallFrom.t;
        longestStall = Math.max(longestStall, seconds);
        stalls.push({
          t: stallFrom.t,
          slide: slide.slide,
          what: "stayed at word " + stallFrom.position + " for " + seconds.toFixed(1) + " s while the speaker read on to word " + ref,
          heard: "",
        });
      }
      stallFrom = null;
    };
    let lastRef = 0;
    for (let t = slide.start; t < slide.end; t += SAMPLE) {
      const ref = lastAtOrBefore(points, t);
      if (!ref || t - ref.t > KNOWN_FOR || paused(t)) {
        if (ref) endStall(t, ref.position);
        continue;
      }
      lastRef = ref.position;
      const step = lastAtOrBefore(steps, t);
      const position = step ? step.position : 0;
      const state = step ? step.state : "waiting";
      samples++;
      if (Math.abs(ref.position - position) <= ON_TRACK_WORDS) onTrack++;
      if (state === "unsure") unsure++;

      // How many seconds ago the speaker was where the notes line is.
      let lag: number;
      if (position <= ref.position) {
        const reached = points.find((p) => p.position >= position);
        lag = reached ? t - Math.min(reached.t, t) : 0;
      } else {
        const later = points.find((p) => p.t > t && p.position >= position);
        lag = later ? -(later.t - t) : -10;
      }
      lags.push(Math.max(-10, Math.min(30, lag)));

      if (!stallFrom || stallFrom.position !== position) {
        endStall(t, ref.position);
        stallFrom = { t, ref: ref.position, position };
      }
    }
    endStall(slide.end, lastRef);
  });

  return {
    scoredSeconds: samples * SAMPLE,
    medianLag: percentile(lags, 0.5),
    p90Lag: percentile(lags, 0.9),
    onTrack: samples ? onTrack / samples : NaN,
    unsure: samples ? unsure / samples : NaN,
    wrongJumps,
    stalls,
    longestStall,
    readings: run.readings,
    msMedian: percentile(run.ms, 0.5),
    msP90: percentile(run.ms, 0.9),
  };
}

// ---------------------------------------------------------------------
// Recognition: how well Whisper heard the words, matcher aside
// ---------------------------------------------------------------------
//
// Each reading is what Whisper made of a window of sound (its "window"
// seconds, ending at "end"). The reference says what was really said in that
// window. The two are lined up in order (the longest run of words in common,
// allowing gaps), and then:
//   heard right: the share of the words really said that are in the reading.
//     Words near the edges of the window (maybe cut off) are not counted against it.
//   made up: the share of the reading's words that were not said at all.
// The reference's word times are only good to about a second, so a word
// heard just outside the window by its times still counts as said.
// Spelling differences (organising, organizing) and numbers written either
// way (20, twenty) count as right. Every reading counts, ad-libs and
// paused time too, since this is about the recogniser, not the notes.

export type HeardReading = {
  t: number; // when the answer came
  end: number; // when the window ended
  said: string; // what the reference says was said in the window
  heard: string;
  right: number; // words said (within the window) that were heard
  saidWords: number;
  madeUp: number; // words heard that were not said
  heardWords: number;
};

export type HeardScores = {
  readings: number; // readings that could be checked
  heardRight: number; // 0-1, over all readings
  madeUp: number; // 0-1, over all readings
  worst: HeardReading[]; // the readings with the most wrong, worst first
};

const EDGE = 0.5; // seconds at each edge where a word said need not be heard
const SLACK = 1.5; // seconds either side of the window where a word heard still counts as said
const SAME_WORD = 0.85; // similarity() at or above this is the same word, spelt differently

function sameWord(heard: string, said: Token): boolean {
  const s = similarity(heard, said);
  return said.numeric ? s > 0 : s >= SAME_WORD;
}

// The longest run of words in common, in order. Returns, for each said word,
// whether it was matched, and how many heard words were matched.
function lineUp(heard: string[], said: Token[]): { matchedSaid: boolean[]; matchedHeard: number } {
  const n = heard.length;
  const m = said.length;
  const table: Uint16Array[] = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
  for (let i = 1; i <= n; i++) {
    for (let j = 1; j <= m; j++) {
      table[i][j] = sameWord(heard[i - 1], said[j - 1])
        ? table[i - 1][j - 1] + 1
        : Math.max(table[i - 1][j], table[i][j - 1]);
    }
  }
  const matchedSaid = new Array<boolean>(m).fill(false);
  let matchedHeard = 0;
  let i = n;
  let j = m;
  while (i > 0 && j > 0) {
    if (sameWord(heard[i - 1], said[j - 1]) && table[i][j] === table[i - 1][j - 1] + 1) {
      matchedSaid[j - 1] = true;
      matchedHeard++;
      i--;
      j--;
    } else if (table[i - 1][j] >= table[i][j - 1]) i--;
    else j--;
  }
  return { matchedSaid, matchedHeard };
}

const FILLER_WORDS = new Set(["um", "uh", "uhm", "umm", "er", "erm", "ah", "hmm", "mm", "mhm"]);

export function heardScores(events: Event[], words: Event[], worstCount = 5): HeardScores {
  const ref = words
    .filter((w) => w.kind === "word")
    .map((w) => ({ start: Number(w.start ?? w.t), end: Number(w.end ?? w.t), raw: String(w.word ?? "") }));
  let right = 0;
  let saidTotal = 0;
  let madeUp = 0;
  let heardTotal = 0;
  const checked: HeardReading[] = [];
  for (const e of events) {
    if (e.kind !== "reading" || typeof e.end !== "number" || typeof e.window !== "number") continue;
    const to = e.end;
    const from = to - e.window;
    // Every word said near the window may be heard; only those well inside it must be.
    const touching = ref.filter((w) => w.end > from - SLACK && w.start < to + SLACK);
    const said: Token[] = [];
    const inside: boolean[] = [];
    for (const w of touching) {
      for (const token of tokenize(w.raw)) {
        said.push(token);
        inside.push(w.start >= from + EDGE && w.end <= to - EDGE);
      }
    }
    const heard = tokenize(String(e.text ?? ""))
      .map((t) => t.word)
      .filter((w) => !FILLER_WORDS.has(w));
    const { matchedSaid, matchedHeard } = lineUp(heard, said);
    const mustHear = inside.filter(Boolean).length;
    const gotRight = matchedSaid.filter((ok, k) => ok && inside[k]).length;
    if (mustHear === 0 && heard.length === 0) continue;
    right += gotRight;
    saidTotal += mustHear;
    madeUp += heard.length - matchedHeard;
    heardTotal += heard.length;
    checked.push({
      t: e.t,
      end: to,
      said: touching.filter((w) => w.end > from && w.start < to).map((w) => w.raw).join(" "),
      heard: String(e.text ?? ""),
      right: gotRight,
      saidWords: mustHear,
      madeUp: heard.length - matchedHeard,
      heardWords: heard.length,
    });
  }
  const wrong = (r: HeardReading) => r.saidWords - r.right + r.madeUp;
  const worst = checked
    .filter((r) => wrong(r) > 0)
    .sort((a, b) => wrong(b) - wrong(a) || a.t - b.t)
    .slice(0, worstCount);
  return {
    readings: checked.length,
    heardRight: saidTotal ? right / saidTotal : NaN,
    madeUp: heardTotal ? madeUp / heardTotal : NaN,
    worst,
  };
}

// One number to sort tunings by (higher is better): time on track, less
// time unsure, and each wrong jump costs as much as 3% of time on track.
export function overall(s: Scores): number {
  return 100 * s.onTrack - 50 * s.unsure - 3 * s.wrongJumps.length - Math.max(0, s.p90Lag);
}

export { DEFAULT_TUNING };
export type { Tuning };
