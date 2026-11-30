// follow-worker.ts
//
// The matcher (src/lib/follow.ts) as a little program, for the replay tool
// (src-tauri/examples/replay.rs) when it replays with "--hint live". The
// replay tool sends one JSON event per line (a slide, a nudge, a pause, a
// reading) and this answers each with one line: {"hint": text or null}.
// null means "the hint has not changed". It does what the prompter page does
// (src/routes/+page.svelte), so the hints are the ones the app would send.
//
// Not normally run by hand. If you do:
//   node --experimental-strip-types tools/follow-worker.ts

import { createInterface } from "node:readline";
import { Follower, HINT_SHAPE, hintText, type HintShape } from "../src/lib/follow.ts";

// To try another hint shape, set OPPT_HINT_SHAPE to some HintShape fields as
// JSON, for example {"gap":0}. The old hint was {"said":25,"gap":0,"terms":0,"ahead":60}.
const shape: HintShape = { ...HINT_SHAPE, ...JSON.parse(process.env.OPPT_HINT_SHAPE || "{}") };

const follower = new Follower("");
let notes = "";
let paused = false;
let hintSentFor = -1000;

// Like sendHint() on the prompter page.
function hint(force: boolean): string | null {
  const tokens = follower.tokens;
  if (tokens.length === 0) {
    hintSentFor = -1000;
    return force ? "" : null;
  }
  const position = follower.current().position;
  if (!force && Math.abs(position - hintSentFor) < 8) return null;
  hintSentFor = position;
  return hintText(notes, tokens, position, shape);
}

function handle(event: Record<string, unknown>): string | null {
  switch (event.kind) {
    case "slide":
      notes = String(event.notes ?? "");
      follower.setNotes(notes);
      return hint(true);
    case "move":
      follower.moveTo(Number(event.word ?? 0));
      return hint(false);
    case "pause":
      paused = true;
      return null;
    case "resume":
      paused = false;
      return null;
    case "reading": {
      if (paused || event.ignored) return null;
      const update = follower.hear(String(event.text ?? ""));
      return update.moved ? hint(false) : null;
    }
    default:
      return null;
  }
}

const lines = createInterface({ input: process.stdin });
lines.on("line", (line) => {
  let answer: string | null = null;
  try {
    answer = handle(JSON.parse(line));
  } catch {
    answer = null;
  }
  process.stdout.write(JSON.stringify({ hint: answer, position: follower.current().position }) + "\n");
});
