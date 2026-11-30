// Tests for src/lib/follow.ts. Run with:
//   node --experimental-strip-types --test tests/follow.test.ts
//
// The speakers here are simulated: they "say" the notes at a steady pace, and
// a pretend recogniser gets some words wrong, drops some and adds others, and
// re-reads the last few seconds each time (like Whisper does).

import test from "node:test";
import assert from "node:assert/strict";
import { Follower, tokenize, similarity, soundKey, hintText, HINT_SHAPE } from "../src/lib/follow.ts";

// A repeatable random number generator, so a failure can be reproduced.
function random(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const VOCAB = (
  "welcome everyone to today's session on safety culture in modern engineering teams our first topic " +
  "covers how reporting near misses builds trust across departments managers should listen carefully " +
  "before responding because early signals often arrive quietly consider the last quarter where three " +
  "separate crews noticed the same fault yet nobody connected the events together that gap is exactly " +
  "what we want to close with simple habits shared language and visible follow through every shift " +
  "starts with a short briefing where people name one risk and one fix the results speak clearly " +
  "incidents dropped by almost half while participation doubled across both sites thank you for " +
  "coming and please keep asking questions throughout the afternoon workshop sessions begin shortly"
).split(" ");

function makeScript(words: number, seed: number): string {
  const r = random(seed);
  const out: string[] = [];
  while (out.length < words) {
    const sentence = 6 + Math.floor(r() * 9);
    for (let i = 0; i < sentence && out.length < words; i++) out.push(VOCAB[Math.floor(r() * VOCAB.length)]);
    out[out.length - 1] += ".";
  }
  return out.join(" ");
}

const FILLER = ["um", "uh", "so", "like", "and", "okay"];

// A recogniser with some typical mistakes.
function hear(spoken: string[], r: () => number, errors = { wrong: 0.12, drop: 0.08, extra: 0.06 }): string[] {
  const out: string[] = [];
  for (const word of spoken) {
    const x = r();
    if (x < errors.drop) continue;
    if (x < errors.drop + errors.wrong) {
      // a similar-looking word, or a random one
      if (r() < 0.5 && word.length > 3) out.push(word.slice(0, -1) + (word.endsWith("s") ? "" : "s"));
      else out.push(VOCAB[Math.floor(r() * VOCAB.length)]);
    } else out.push(word);
    if (r() < errors.extra) out.push(FILLER[Math.floor(r() * FILLER.length)]);
  }
  return out;
}

const WORDS_PER_SECOND = 2.5;
const WINDOW_SECONDS = 8;

// Speaks tokens [from, to) at a steady pace and gives the follower a reading
// each second. Returns how far off the follower was at each reading.
function speak(
  f: Follower,
  words: string[],
  from: number,
  to: number,
  r: () => number,
  errors?: { wrong: number; drop: number; extra: number }
) {
  const log: { truth: number; position: number; state: string }[] = [];
  const startAt = from;
  for (let t = 1; startAt + t * WORDS_PER_SECOND <= to + WORDS_PER_SECOND; t++) {
    const upTo = Math.min(to, Math.floor(startAt + t * WORDS_PER_SECOND));
    const windowStart = Math.max(from, upTo - Math.floor(WINDOW_SECONDS * WORDS_PER_SECOND));
    const heard = hear(words.slice(windowStart, upTo), r, errors);
    const update = f.hear(heard);
    log.push({ truth: upTo, position: update.position, state: update.state });
  }
  return log;
}

function within(log: { truth: number; position: number }[], tolerance: number, skip = 3) {
  const rest = log.slice(skip);
  const good = rest.filter((e) => Math.abs(e.truth - e.position) <= tolerance).length;
  return good / rest.length;
}

test("tokenizer keeps offsets and drops punctuation", () => {
  const tokens = tokenize("Don't stop — it's 2026, okay?");
  assert.deepEqual(tokens.map((t) => t.word), ["dont", "stop", "its", "2026", "okay"]);
  assert.equal(tokens[3].numeric, true);
  assert.equal("Don't stop — it's 2026, okay?".slice(tokens[1].start, tokens[1].end), "stop");
});

test("words that sound alike or are spelled alike are close", () => {
  const tok = (w: string) => tokenize(w)[0];
  assert.equal(similarity("there", tok("there")), 1);
  assert.ok(similarity("their", tok("there")) >= 0.7);
  assert.ok(similarity("write", tok("right")) >= 0.7);
  assert.ok(similarity("colour", tok("color")) >= 0.7);
  assert.ok(similarity("incidents", tok("incident")) >= 0.7);
  assert.equal(similarity("banana", tok("engineering")), 0);
  assert.ok(similarity("twenty", tok("2026")) > 0.5);
  assert.equal(soundKey("knight"), soundKey("night"));
});

test("follows a steady reader through a long script despite recogniser mistakes", () => {
  for (const seed of [1, 2, 3, 4, 5]) {
    const script = makeScript(400, seed);
    const words = tokenize(script).map((t) => t.word);
    const f = new Follower(script);
    const r = random(seed * 100);
    const log = speak(f, words, 0, words.length, r);
    const closeness = within(log, 6);
    assert.ok(closeness >= 0.9, `seed ${seed}: only ${(closeness * 100).toFixed(0)}% of readings were within 6 words`);
    const following = log.slice(3).filter((e) => e.state === "following").length / (log.length - 3);
    assert.ok(following >= 0.9, `seed ${seed}: following only ${(following * 100).toFixed(0)}% of the time`);
  }
});

test("copes with a noisier recogniser (accent, poor microphone)", () => {
  let totalWithin = 0;
  const seeds = [11, 12, 13, 14, 15, 16];
  for (const seed of seeds) {
    const script = makeScript(300, seed);
    const words = tokenize(script).map((t) => t.word);
    const f = new Follower(script);
    const log = speak(f, words, 0, words.length, random(seed), { wrong: 0.25, drop: 0.12, extra: 0.1 });
    totalWithin += within(log, 8);
  }
  assert.ok(totalWithin / seeds.length >= 0.8, `average ${(100 * totalWithin / seeds.length).toFixed(0)}% within 8 words`);
});

test("never goes backwards by much while a steady reader moves forward", () => {
  const script = makeScript(300, 21);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const log = speak(f, words, 0, words.length, random(21));
  let highest = 0;
  for (const e of log) {
    assert.ok(e.position >= highest - 6, `slid back from ${highest} to ${e.position}`);
    highest = Math.max(highest, e.position);
  }
});

test("an ad-lib aside: holds still, says unsure, then picks up where it left off", () => {
  const script = makeScript(300, 31);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const r = random(31);
  speak(f, words, 0, 100, r);
  const before = f.current().position;
  assert.ok(Math.abs(before - 100) <= 8, `should be near 100, was ${before}`);

  // Ten seconds of talking about something that is not in the notes.
  const aside = "so actually last weekend my cousin drove down to the coast with his new boat and caught nothing at all which was hilarious honestly because the whole family had bet him dinner".split(" ");
  let unsureSeen = false;
  for (let i = 0; i < 8; i++) {
    const u = f.hear(hear(aside.slice(i * 3, i * 3 + 12), r));
    unsureSeen ||= u.state === "unsure";
    assert.ok(Math.abs(u.position - before) <= 2, `moved to ${u.position} during the aside`);
  }
  assert.ok(unsureSeen, "should have said unsure during the aside");

  // Back to the script, from where they stopped.
  const log = speak(f, words, 100, 160, r);
  assert.ok(log.slice(-3).every((e) => e.state === "following"), "should be following again");
  assert.ok(Math.abs(log[log.length - 1].position - 160) <= 8);
});

test("skipping a paragraph: believed after two agreeing readings, not on a single weak one", () => {
  const script = makeScript(400, 41);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const r = random(41);
  speak(f, words, 0, 80, r);

  // The speaker jumps from word 80 to word 200 and carries on.
  const log = speak(f, words, 200, 280, r);
  const first = log[0];
  assert.ok(Math.abs(first.position - 80) <= 10, "should not jump on the first reading alone");
  const last = log[log.length - 1];
  assert.ok(Math.abs(last.position - 280) <= 10, `should have caught up, was ${last.position}`);
  assert.equal(last.state, "following");
});

test("starting part-way through the notes is found after a few readings", () => {
  const script = makeScript(400, 51);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const log = speak(f, words, 250, 330, random(51));
  const last = log[log.length - 1];
  assert.ok(Math.abs(last.position - 330) <= 10, `found ${last.position}`);
});

test("silence 'hallucinations' do not move anything", () => {
  const script = makeScript(200, 61);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const r = random(61);
  speak(f, words, 0, 60, r);
  const before = f.current().position;
  for (const phantom of ["Thank you.", "you", "Thanks for watching!", "Bye."]) {
    const u = f.hear(phantom);
    assert.equal(u.position, before);
    assert.equal(u.moved, false);
  }
  assert.equal(f.current().state, "following");
});

test("a repeated phrase in the notes does not make it jump", () => {
  const script =
    "First we cover the budget. Please keep asking questions. Then we cover the schedule in detail now. " +
    "Please keep asking questions. After that we review the risks and the people involved. " +
    "Please keep asking questions. Finally we close with next steps.";
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const r = random(71);
  const log = speak(f, words, 0, words.length, r, { wrong: 0.05, drop: 0.03, extra: 0.03 });
  assert.ok(within(log, 6, 2) >= 0.85, "should stay with the speaker through the repeats");
});

test("numbers in the notes match however they are spoken", () => {
  const script = "Revenue grew by 12 percent in 2026 and we expect another strong result next year across all regions.";
  const f = new Follower(script);
  const u = f.hear("revenue grew by twelve percent in twenty twenty six and we expect another strong result");
  assert.equal(u.state, "following");
  assert.equal(u.position, 13, `position ${u.position}`); // just after "result"
});

test("the operator moving the notes by hand carries the follower with it", () => {
  const script = makeScript(300, 81);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const r = random(81);
  speak(f, words, 0, 40, r);
  f.moveTo(150);
  const log = speak(f, words, 150, 200, r);
  assert.ok(Math.abs(log[log.length - 1].position - 200) <= 8);
});

test("new notes start again from the top", () => {
  const f = new Follower(makeScript(100, 91));
  f.hear(tokenize(makeScript(100, 91)).map((t) => t.word).slice(0, 12));
  assert.ok(f.current().position > 0);
  f.setNotes("A brand new slide with different notes about something else entirely.");
  assert.equal(f.current().position, 0);
  assert.equal(f.current().state, "waiting");
});

test("empty notes and empty readings do nothing", () => {
  const f = new Follower("");
  assert.equal(f.hear("hello there").moved, false);
  const g = new Follower("Some notes here about the plan.");
  assert.equal(g.hear("").moved, false);
  assert.equal(g.hear("um uh").moved, false);
});

test("long notes are quick to search", () => {
  const script = makeScript(3000, 101);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const r = random(101);
  speak(f, words, 0, 100, r);
  // A reading that has to search the whole notes (lost for a while).
  for (let i = 0; i < 8; i++) f.hear("completely unrelated chatter about boats and fishing trips this weekend");
  const heard = hear(words.slice(2000, 2012), r);
  const start = performance.now();
  for (let i = 0; i < 20; i++) f.hear(heard);
  const each = (performance.now() - start) / 20;
  assert.ok(each < 50, `a full search took ${each.toFixed(1)} ms`);
});

test("a long stretch of unrelated talk never drags the position anywhere", () => {
  const script = makeScript(300, 111);
  const words = tokenize(script).map((t) => t.word);
  const f = new Follower(script);
  const r = random(111);
  speak(f, words, 0, 90, r);
  const before = f.current().position;
  const chatter =
    ("and then we went down to the shop because the car was not working and the man at the garage " +
     "said that it was going to be a long wait so we had some lunch and talked about the football and " +
     "what we were going to do on the weekend and whether the weather would be good enough for the beach " +
     "and he said that it was a good idea to go early because the car park fills up and the kids have to " +
     "get there before the crowds").split(" ");
  for (let i = 0; i < 80; i++) {
    const start = (i * 3) % (chatter.length - 12);
    const u = f.hear(hear(chatter.slice(start, start + 12), r));
    assert.ok(Math.abs(u.position - before) <= 3, `reading ${i}: drifted to ${u.position} from ${before}`);
  }
  assert.equal(f.current().state, "unsure");
});

test("a very poor recogniser still mostly keeps up, and says so when it cannot", () => {
  let within = 0, total = 0;
  for (const seed of [201, 202, 203, 204, 205, 206]) {
    const script = makeScript(300, seed);
    const words = tokenize(script).map((t) => t.word);
    const f = new Follower(script);
    const log = speak(f, words, 0, words.length, random(seed), { wrong: 0.35, drop: 0.2, extra: 0.1 });
    for (const e of log.slice(3)) {
      total++;
      if (Math.abs(e.truth - e.position) <= 8) within++;
    }
  }
  assert.ok(within / total >= 0.6, `only ${(100 * within / total).toFixed(0)}% within 8 words`);
});

test("every decision comes with a reason in words, for the diagnostics log", () => {
  const f = new Follower("Welcome everyone to the annual conference. Today we will talk about safety and growth.");
  const first = f.hear("welcome everyone to the annual conference");
  assert.equal(first.moved, true);
  assert.match(first.why, /^matched/);
  assert.ok(first.words >= 5 && first.score > 0);
  const lost = f.hear("banana helicopter seventeen purple elephants");
  assert.equal(lost.moved, false);
  assert.match(lost.why, /^no match/);
  const phantom = f.hear("thank you");
  assert.match(phantom.why, /^ignored/);
  const empty = new Follower("").hear("hello there everyone");
  assert.match(empty.why, /no notes/);
});

test("the hint holds no notes still to come and stops before the sound", () => {
  // Plain short words named by place: w(0) is "waa", w(1) "wab" and so on.
  const w = (i: number) => "w" + String.fromCharCode(97 + Math.floor(i / 26)) + String.fromCharCode(97 + (i % 26));
  const words = Array.from({ length: 120 }, (_, i) => (i === 70 ? "Ramanathan" : i === 90 ? "echocardiography" : w(i)));
  const notes = words.join(" ");
  const tokens = tokenize(notes);
  // The default: just the unusual words from the start of the sound to a little ahead.
  assert.equal(hintText(notes, tokens, 80), "Ramanathan, echocardiography.");
  // With notes already said as well (said: 30):
  const hint = hintText(notes, tokens, 80, { ...HINT_SHAPE, said: 30 });
  // The notes said before the sound: words 30 to 59 (80 less the gap of 20, 30 of them),
  // after the unusual words from the start of the sound to a little ahead.
  assert.equal(hint, "Ramanathan, echocardiography. " + words.slice(30, 60).join(" "));
  // Near the start nothing has been said before the sound yet: just the unusual words.
  assert.equal(hintText(notes, tokens, 20), "Ramanathan.");
  assert.equal(hintText(notes, tokens, 0), "");
  // The old shape (notes before and after the place) can still be asked for, to compare.
  const old = hintText(notes, tokens, 80, { ...HINT_SHAPE, said: 25, gap: 0, terms: 0, ahead: 60 });
  assert.equal(old, words.slice(55, 120).join(" "));
});
