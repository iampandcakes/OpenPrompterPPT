// score.ts
//
// How well did voice follow keep up with a recorded session? See
// docs/VOICE-TUNING.md for the whole routine. In short:
//
//   npm run voice:score -- "<session folder>"
//   npm run voice:score -- "<session folder>" --tune accept=0.45 --tune heardWords=10
//   npm run voice:score -- "<session folder>" --sweep accept=0.4,0.5,0.6 --sweep weakAccept=0.25,0.33
//   npm run voice:score -- "<session folder>" --run replay-ggml-small.en-hint-live.jsonl --details
//
// Options:
//   --run FILE     score only this run (default: events.jsonl and every replay-*.jsonl)
//   --tune K=V     change one matcher setting (see Tuning in src/lib/follow.ts); repeatable
//   --sweep K=a,b  try each value (several --sweep: every combination); best first
//   --nudges       also replay the operator's nudges (off: the matcher on its own)
//   --details      list each wrong jump and stall, and the readings Whisper got most
//                  wrong, with the time to listen to in audio.wav
//   --json         print the numbers as JSON

import { readFileSync, readdirSync, existsSync } from "node:fs";
import { join, basename } from "node:path";
import {
  parseLines,
  slidesOf,
  pausesOf,
  referencePoints,
  runMatcher,
  heardScores,
  scoreRun,
  overall,
  mmss,
  DEFAULT_TUNING,
  ON_TRACK_WORDS,
} from "./scoring.ts";
import type { Event, HeardScores, Scores, Tuning } from "./scoring.ts";

function fail(message: string): never {
  console.error(message);
  process.exit(1);
}

const args = process.argv.slice(2);
let folder = "";
let onlyRun = "";
const tune: Partial<Tuning> = {};
const sweeps: [keyof Tuning, number[]][] = [];
let nudges = false;
let details = false;
let asJson = false;

function tuningKey(key: string): keyof Tuning {
  if (!(key in DEFAULT_TUNING)) fail('Unknown setting "' + key + '". Settings: ' + Object.keys(DEFAULT_TUNING).join(", "));
  return key as keyof Tuning;
}

for (let i = 0; i < args.length; i++) {
  const a = args[i];
  if (a === "--run") onlyRun = args[++i] ?? "";
  else if (a === "--tune") {
    const [key, value] = (args[++i] ?? "").split("=");
    const n = Number(value);
    if (!Number.isFinite(n)) fail("--tune needs KEY=NUMBER, for example --tune accept=0.45");
    tune[tuningKey(key)] = n;
  } else if (a === "--sweep") {
    const [key, list] = (args[++i] ?? "").split("=");
    const values = (list ?? "").split(",").map(Number);
    if (values.length === 0 || values.some((n) => !Number.isFinite(n))) fail("--sweep needs KEY=a,b,c, for example --sweep accept=0.4,0.5");
    sweeps.push([tuningKey(key), values]);
  } else if (a === "--nudges") nudges = true;
  else if (a === "--details") details = true;
  else if (a === "--json") asJson = true;
  else if (a.startsWith("--")) fail("Unknown option " + a);
  else folder = a;
}
if (!folder) fail('Say which session folder to score, for example:\n  npm run voice:score -- "C:\\...\\recordings\\2026-11-28 20-15-03"');
if (!existsSync(folder)) fail("No such folder: " + folder);

const read = (name: string): Event[] => parseLines(readFileSync(join(folder, name), "utf8"));

const runs = onlyRun
  ? [onlyRun]
  : readdirSync(folder)
      .filter((n) => n === "events.jsonl" || (n.startsWith("replay-") && n.endsWith(".jsonl")))
      .sort((a, b) => (a === "events.jsonl" ? -1 : b === "events.jsonl" ? 1 : a.localeCompare(b)));
if (runs.length === 0) fail("No events.jsonl or replay-*.jsonl in " + folder);

const referenceFile = join(folder, "reference.jsonl");
const words = existsSync(referenceFile) ? parseLines(readFileSync(referenceFile, "utf8"), true).filter((e) => e.kind === "word") : [];
if (words.length === 0) {
  console.log(
    "No reference.jsonl yet, so only the readings can be counted, not how far behind the notes were.\n" +
      'Make it once with:  npm run voice:replay -- "' + folder + '" --reference\n'
  );
}

// Every combination of the swept values.
function combinations(): Partial<Tuning>[] {
  let out: Partial<Tuning>[] = [{ ...tune }];
  for (const [key, values] of sweeps) {
    const next: Partial<Tuning>[] = [];
    for (const base of out) for (const v of values) next.push({ ...base, [key]: v });
    out = next;
  }
  return out;
}

const pct = (x: number) => (Number.isFinite(x) ? (100 * x).toFixed(0) + "%" : "-");
const secs = (x: number) => (Number.isFinite(x) ? x.toFixed(1) + " s" : "-");
const msText = (x: number) => (Number.isFinite(x) ? Math.round(x) + " ms" : "-");
const tuningText = (t: Partial<Tuning>) =>
  Object.keys(t).length === 0 ? "default" : Object.entries(t).map(([k, v]) => k + "=" + v).join(" ");

type Row = { run: string; tuning: Partial<Tuning>; scores: Scores; heard: HeardScores | null };
const rows: Row[] = [];

for (const name of runs) {
  if (!existsSync(join(folder, name))) fail("No such file in the folder: " + name);
  const events = read(name);
  // A session made from a .wav file has no live readings: nothing to score.
  if (!events.some((e) => e.kind === "reading")) continue;
  const end = Math.max(0, ...events.map((e) => e.t), ...words.map((w) => Number(w.end ?? w.t)));
  const slides = slidesOf(events, end + 1);
  const pauses = pausesOf(events, end + 1);
  const refs = referencePoints(slides, words);
  // How well Whisper heard: the same for every matcher setting.
  const heard = words.length > 0 ? heardScores(events, words) : null;
  for (const tuning of combinations()) {
    const run = runMatcher(events, slides, { tuning, nudges });
    rows.push({ run: basename(name), tuning, scores: scoreRun(slides, refs, run, pauses), heard });
  }
}

if (rows.length === 0) fail("No readings to score yet. Replay the session first:  npm run voice:replay -- \"" + folder + "\"");
if (sweeps.length > 0) rows.sort((a, b) => overall(b.scores) - overall(a.scores));

if (asJson) {
  console.log(JSON.stringify(rows, null, 2));
  process.exit(0);
}

console.log("Session: " + folder);
if (words.length > 0) {
  const scored = rows[0]?.scores.scoredSeconds ?? 0;
  console.log("Reference: " + words.length + " words. Scored " + mmss(scored) + " of on-script speech" + (nudges ? " (with the operator's nudges)" : " (matcher on its own, no nudges)") + ".");
}
console.log("");

const header = ["run", "tuning", "heard right", "made up", "on track", "lag (median)", "lag (90%)", "unsure", "wrong jumps", "longest stall", "readings", "Whisper ms (median / 90%)"];
const table = rows.map((r) => [
  r.run,
  tuningText(r.tuning),
  r.heard ? pct(r.heard.heardRight) : "-",
  r.heard ? pct(r.heard.madeUp) : "-",
  pct(r.scores.onTrack),
  secs(r.scores.medianLag),
  secs(r.scores.p90Lag),
  pct(r.scores.unsure),
  String(r.scores.wrongJumps.length),
  secs(r.scores.longestStall),
  String(r.scores.readings),
  msText(r.scores.msMedian) + " / " + msText(r.scores.msP90),
]);
const widths = header.map((h, i) => Math.max(h.length, ...table.map((row) => row[i].length)));
const line = (cells: string[]) => cells.map((c, i) => c.padEnd(widths[i])).join("  ");
console.log(line(header));
console.log(widths.map((w) => "-".repeat(w)).join("  "));
for (const row of table.slice(0, 40)) console.log(line(row));
if (table.length > 40) console.log("... and " + (table.length - 40) + " more (use --json for all)");
console.log("");
console.log(
  "heard right: share of the words said that Whisper got right, in each reading's window. made up: share of the words Whisper gave that were not said.\n" +
    "on track: share of the time the notes were within " + ON_TRACK_WORDS + " words of the speaker. " +
    "lag: how many seconds ago the speaker said the word the notes line is on (negative: ahead).\n" +
    "wrong jump: the notes moved well away from the speaker. stall: the speaker read on 25+ words and the notes did not move."
);

if (details) {
  for (const r of rows.slice(0, sweeps.length > 0 ? 1 : rows.length)) {
    console.log("\n" + r.run + " (" + tuningText(r.tuning) + "):");
    const problems = [
      ...r.scores.wrongJumps.map((p) => ({ ...p, kind: "wrong jump" })),
      ...r.scores.stalls.map((p) => ({ ...p, kind: "stall" })),
    ].sort((a, b) => a.t - b.t);
    if (problems.length === 0) console.log("  No wrong jumps or stalls.");
    for (const p of problems) {
      console.log("  " + mmss(p.t).padStart(7) + "  slide " + p.slide + "  " + p.kind + ": " + p.what + (p.heard ? '  (heard: "' + p.heard + '")' : ""));
    }
    if (r.heard && r.heard.worst.length > 0) {
      console.log("  Readings Whisper got most wrong (time is the end of the sound sent):");
      for (const w of r.heard.worst) {
        console.log("  " + mmss(w.end).padStart(7) + "  missed " + (w.saidWords - w.right) + " of " + w.saidWords + ", made up " + w.madeUp + " of " + w.heardWords);
        console.log("           said:  " + w.said);
        console.log("           heard: " + w.heard);
      }
    }
  }
}
