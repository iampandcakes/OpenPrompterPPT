// Tests for tools/scoring.ts and tools/follow-worker.ts. Run with:  npm test
//
// A pretend speaker reads made-up notes at a steady pace. The "reference" is
// every word with its time, and the "readings" are what a recogniser would
// have heard in the last few seconds, arriving a little later.

import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { parseLines, slidesOf, pausesOf, referencePoints, runMatcher, scoreRun, heardScores } from "../tools/scoring.ts";
import type { Event } from "../tools/scoring.ts";
import { tokenize } from "../src/lib/follow.ts";

const WORDS =
  "the committee met on tuesday to review the budget for next year and agreed that the new clinic " +
  "should open in march provided the building work finishes on time the director thanked the staff " +
  "for their patience during the long move and promised regular updates as the project continues " +
  "several members asked about parking for patients and visitors and the council will report back " +
  "at the next meeting finally the chair reminded everyone that the annual dinner is on the fifth " +
  "of june and that tickets are available from the front desk until the end of may";
const NOTES = WORDS.split(" ").map((w, i) => (i % 12 === 11 ? w + "." : w)).join(" ");

const PACE = 0.4; // seconds per word

// The words said: the notes in order, except `skip` (a range of word
// numbers left out) and `adlib` (extra words said before word `at`).
function speech(options: { skip?: [number, number]; adlib?: { at: number; words: string[] } } = {}) {
  const said: string[] = [];
  WORDS.split(" ").forEach((w, i) => {
    if (options.adlib && options.adlib.at === i) said.push(...options.adlib.words);
    if (options.skip && i >= options.skip[0] && i < options.skip[1]) return;
    said.push(w);
  });
  return said.map((word, i) => ({ t: 1 + i * PACE, kind: "word", word, start: 1 + i * PACE - 0.3, end: 1 + i * PACE }) as Event);
}

// Readings every `every` seconds of the last 8 seconds of words, arriving `delay` later.
function readings(words: Event[], every = 1.5, delay = 1.5, garble = false): Event[] {
  const out: Event[] = [{ t: 0, kind: "slide", slide: 1, notes: NOTES }];
  const end = Number(words[words.length - 1].end) + 2;
  let seq = 0;
  for (let t = 2; t < end; t += every) {
    const heard = words.filter((w) => Number(w.end) <= t && Number(w.end) > t - 8).map((w) => String(w.word));
    if (heard.length === 0) continue;
    const text = garble ? heard.map((w) => w.split("").reverse().join("")).join(" ") : heard.join(" ");
    out.push({ t: t + delay, kind: "reading", seq: ++seq, end: t, ms: delay * 1000, text });
  }
  return out;
}

function score(events: Event[], words: Event[], nudges = false) {
  events.sort((a, b) => a.t - b.t);
  const end = Math.max(...events.map((e) => e.t), ...words.map((w) => Number(w.end))) + 1;
  const slides = slidesOf(events, end);
  const refs = referencePoints(slides, words);
  return { refs, scores: scoreRun(slides, refs, runMatcher(events, slides, { nudges }), pausesOf(events, end)) };
}

test("the reference finds where the speaker is", () => {
  const words = speech();
  const { refs } = score(readings(words), words);
  const points = refs[0];
  assert.ok(points.length > WORDS.split(" ").length * 0.9, "most words placed: " + points.length);
  // Each placed word is where it really is in the notes.
  const tokens = tokenize(NOTES);
  for (const p of points) assert.equal(tokens[p.position - 1].word, p.word.toLowerCase());
});

test("a good run scores well and a hopeless one badly", () => {
  const words = speech();
  const good = score(readings(words), words).scores;
  assert.ok(good.onTrack > 0.85, "on track " + good.onTrack);
  assert.ok(good.medianLag > 0.5 && good.medianLag < 4, "lag " + good.medianLag);
  assert.equal(good.wrongJumps.length, 0);
  assert.equal(good.readings, readings(words).length - 1);

  const bad = score(readings(words, 1.5, 1.5, true), words).scores;
  assert.ok(bad.onTrack < 0.3, "on track " + bad.onTrack);
  assert.ok(bad.stalls.length > 0 && bad.longestStall > 10);

  // A slower recogniser is scored as further behind.
  const slow = score(readings(words, 3, 3), words).scores;
  assert.ok(slow.medianLag > good.medianLag + 1, slow.medianLag + " vs " + good.medianLag);
});

test("a skipped paragraph is not counted against a quick catch-up", () => {
  const words = speech({ skip: [30, 55] });
  const { refs, scores } = score(readings(words), words);
  // The reference picks the speaker up straight after the skip.
  const after = refs[0].find((p) => p.position > 55);
  assert.ok(after, "found again after the skip");
  const skipWordTime = Number(words.find((w) => w.word === WORDS.split(" ")[55])!.end);
  assert.ok(after!.t - skipWordTime < 1.0, "picked up after " + (after!.t - skipWordTime) + " s");
  assert.equal(scores.wrongJumps.length, 0);
});

test("ad-libs are not scored, and paused time is not scored", () => {
  const extra = "and if i may say so personally it has been a very long year for all of us here".split(" ");
  const words = speech({ adlib: { at: 40, words: extra } });
  const plain = score(readings(words), words).scores;
  const all = speech();
  // About the same time is scored as without the ad-lib (the ad-lib is left out).
  const without = score(readings(all), all).scores;
  assert.ok(Math.abs(plain.scoredSeconds - without.scoredSeconds) < extra.length * PACE * 0.6, plain.scoredSeconds + " vs " + without.scoredSeconds);

  const events = readings(all);
  events.push({ t: 10, kind: "pause" }, { t: 20, kind: "resume" });
  const paused = score(events, all).scores;
  assert.ok(paused.scoredSeconds <= without.scoredSeconds - 9, paused.scoredSeconds + " vs " + without.scoredSeconds);
});

test("nudges are only replayed when asked, except where a recording started", () => {
  const words = speech();
  const events = readings(words);
  events.push({ t: 5, kind: "move", word: 90, by: "operator" });
  const without = runMatcher(events.sort((a, b) => a.t - b.t), slidesOf(events, 99));
  assert.ok(!without.steps[0].some((s) => s.why === "moved by operator"));
  const withNudges = runMatcher(events, slidesOf(events, 99), { nudges: true });
  assert.ok(withNudges.steps[0].some((s) => s.why === "moved by operator" && s.position === 90));
  events.push({ t: 0.5, kind: "move", word: 3, by: "start" });
  const started = runMatcher(events.sort((a, b) => a.t - b.t), slidesOf(events, 99));
  assert.ok(started.steps[0].some((s) => s.why === "moved by start" && s.position === 3));
});

test("lines are read in time order, damaged lines are skipped", () => {
  const events = parseLines('{"t":2,"kind":"b"}\nnot json\n{"t":1,"kind":"a"}\n\n{"no":"kind"}\n');
  assert.deepEqual(events.map((e) => e.kind), ["a", "b"]);
  assert.deepEqual(parseLines('{"t":2,"kind":"b"}\n{"t":1,"kind":"a"}', true).map((e) => e.kind), ["b", "a"]);
});

test("the follow worker answers each event with the hint", async () => {
  const script = fileURLToPath(new URL("../tools/follow-worker.ts", import.meta.url));
  const child = spawn(process.execPath, ["--experimental-strip-types", "--no-warnings", script], { stdio: ["pipe", "pipe", "inherit"] });
  const lines = createInterface({ input: child.stdout! });
  const answers: { hint: string | null; position: number }[] = [];
  const next = () => new Promise<{ hint: string | null; position: number }>((resolve) => lines.once("line", (l) => resolve(JSON.parse(l))));
  const send = async (event: object) => {
    const answer = next();
    child.stdin!.write(JSON.stringify(event) + "\n");
    answers.push(await answer);
    return answers[answers.length - 1];
  };
  try {
    const first = await send({ kind: "slide", notes: NOTES });
    // At the start nothing has been said: only the unusual words coming up.
    assert.ok(first.hint && first.hint.includes("committee") && !first.hint.includes("met on"), String(first.hint));
    const heard = await send({ kind: "reading", text: WORDS.split(" ").slice(0, 20).join(" ") });
    assert.equal(heard.position, 20);
    // At 20 words in, nothing is yet said before the sound (the gap): still just unusual words.
    assert.ok(heard.hint && heard.hint.includes("building") && !heard.hint.includes("met on"), String(heard.hint));
    const same = await send({ kind: "reading", text: WORDS.split(" ").slice(14, 22).join(" ") });
    assert.equal(same.hint, null, "a small step does not change the hint");
    await send({ kind: "pause" });
    const paused = await send({ kind: "reading", text: WORDS.split(" ").slice(30, 40).join(" ") });
    assert.equal(paused.position, 22, "paused: not used");
  } finally {
    child.kill();
  }
});

test("heard right and made up are counted against the words said in each window", () => {
  // Ten words, one a second: "w0" said from 0 to 0.8 s, "w1" from 1 to 1.8 s...
  const said = ["the", "committee", "met", "on", "tuesday", "to", "review", "the", "budget", "today"];
  const words: Event[] = said.map((w, i) => ({ t: i + 0.8, kind: "word", word: w, start: i, end: i + 0.8 }));
  const reading = (end: number, window: number, text: string): Event => ({ t: end + 1, kind: "reading", end, window, text });

  // A window from 2 to 8 s. Words 3 to 6 are well inside it and must be heard;
  // words 2 and 7 touch its edges. All heard right, with a spelling slip and
  // spelling and filler noise that should not count.
  const perfect = heardScores([reading(8, 6, "met, um, on Tusday to review the")], words);
  assert.equal(perfect.heardRight, 1);
  assert.equal(perfect.madeUp, 0);
  assert.equal(perfect.worst.length, 0);

  // Three of the four missed and two made up.
  const poor = heardScores([reading(8, 6, "met on purple elephants")], words);
  assert.equal(poor.heardRight, 1 / 4);
  assert.equal(poor.madeUp, 2 / 4);
  assert.equal(poor.worst[0].saidWords - poor.worst[0].right, 3);
  assert.equal(poor.worst[0].said, "met on tuesday to review the");

  // A word just outside the window by the reference times is not made up
  // (times are rough), and one cut off at the edge need not be heard.
  const edges = heardScores([reading(8, 6, "committee on tuesday to review")], words);
  assert.equal(edges.madeUp, 0);
  assert.equal(edges.heardRight, 1);

  // Readings with no window (older recordings) are skipped.
  assert.equal(heardScores([{ t: 1, kind: "reading", text: "the committee" }], words).readings, 0);
});
