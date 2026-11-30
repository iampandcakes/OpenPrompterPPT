// follow.ts
//
// Works out where the speaker is up to in the notes, from what a speech
// recogniser hears. It knows nothing about audio or the screen: it is given
// the notes text and, every second or so, the latest few words that were
// heard, and it says which word of the notes comes next.
//
// Recognisers make mistakes (wrong words, missed words, extra words), and
// speakers ad-lib, skip ahead and repeat themselves. So this does not look
// for an exact match. It lines up what was heard against the notes near
// where the speaker last was, scores how well they fit (common little words
// like "the" count for less, and words that sound alike count as close), and
// only moves when the fit is good enough. When it cannot tell, it holds
// still and says it is "unsure", rather than guessing and jumping about.

// ---------------------------------------------------------------------
// Words
// ---------------------------------------------------------------------

export type Token = {
  word: string; // lower case, no punctuation
  start: number; // where it starts in the original text
  end: number; // where it ends
  numeric: boolean; // contains a digit, so it may be spoken as several words
};

// Splits text into words. Apostrophes stay inside a word (don't -> dont).
export function tokenize(text: string): Token[] {
  const tokens: Token[] = [];
  const pattern = /[\p{L}\p{N}]+(?:['’][\p{L}\p{N}]+)*/gu;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(text)) !== null) {
    const raw = match[0];
    const word = raw
      .toLowerCase()
      .normalize("NFD")
      .replace(/[̀-ͯ]/g, "")
      .replace(/['’]/g, "");
    if (word.length === 0) continue;
    tokens.push({
      word,
      start: match.index,
      end: match.index + raw.length,
      numeric: /\d/.test(word),
    });
  }
  return tokens;
}

// Little words that recognisers often get wrong or drop. They count for less.
const SMALL_WORDS = new Set(
  (
    "a an the and or but nor so of to in on at by for with as is are was were be been am it its " +
    "this that these those i you he she we they me him her us them my your his our their " +
    "do does did have has had will would can could just then than there here if not no yes"
  ).split(" ")
);

// Noises that are not part of the notes.
const FILLERS = new Set(["um", "uh", "uhm", "umm", "er", "erm", "ah", "hmm", "mm", "mhm", "huh"]);

// Things recognisers invent when they hear silence or background noise.
const PHANTOMS = ["thank you", "thanks for watching", "you", "bye", "thank you for watching", "the end"];

function weight(word: string): number {
  return word.length <= 2 || SMALL_WORDS.has(word) ? 0.35 : 1.0;
}

// A rough "how it sounds" key, so words that sound alike (there/their,
// write/right, color/colour) compare as close.
export function soundKey(word: string): string {
  let w = word;
  w = w.replace(/^kn/, "n").replace(/^wr/, "r").replace(/^ps/, "s").replace(/^wh/, "w");
  w = w
    .replace(/ph/g, "f")
    .replace(/ck/g, "k")
    .replace(/c(?=[eiy])/g, "s")
    .replace(/c/g, "k")
    .replace(/q/g, "k")
    .replace(/x/g, "ks")
    .replace(/z/g, "s")
    .replace(/gh/g, "")
    .replace(/(.)\1+/g, "$1");
  // Keep the first letter, drop the other vowels and h/w/y.
  return w.length === 0 ? w : w[0] + w.slice(1).replace(/[aeiouhwy]/g, "");
}

function editDistance(a: string, b: string): number {
  if (a === b) return 0;
  const m = a.length;
  const n = b.length;
  if (m === 0) return n;
  if (n === 0) return m;
  let previous = new Array<number>(n + 1);
  let current = new Array<number>(n + 1);
  for (let j = 0; j <= n; j++) previous[j] = j;
  for (let i = 1; i <= m; i++) {
    current[0] = i;
    for (let j = 1; j <= n; j++) {
      const cost = a.charCodeAt(i - 1) === b.charCodeAt(j - 1) ? 0 : 1;
      current[j] = Math.min(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + cost);
    }
    [previous, current] = [current, previous];
  }
  return previous[n];
}

const NUMBER_WORDS = new Set(
  (
    "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen " +
    "sixteen seventeen eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety " +
    "hundred thousand million billion first second third fourth fifth percent dollars dollar"
  ).split(" ")
);

// How close two words are, from 0 (different) to 1 (the same).
export function similarity(heard: string, wanted: Token): number {
  const a = heard;
  const b = wanted.word;
  if (a === b) return 1;
  if (wanted.numeric) {
    // "2026" may be heard as "twenty twenty six", "two thousand and twenty six", and so on.
    return /\d/.test(a) || NUMBER_WORDS.has(a) ? 0.7 : 0;
  }
  const longest = Math.max(a.length, b.length);
  if (longest >= 4) {
    const closeness = 1 - editDistance(a, b) / longest;
    if (closeness >= 0.72) return closeness;
  } else if (longest === 3 && a[0] === b[0] && editDistance(a, b) <= 1) {
    return 0.7;
  }
  if (a.length >= 3 && b.length >= 3 && soundKey(a) === soundKey(b)) return 0.8;
  // A plural, or -ed / -ing, on the same word.
  if (longest >= 5 && (a.startsWith(b) || b.startsWith(a)) && Math.abs(a.length - b.length) <= 3) return 0.75;
  return 0;
}

// ---------------------------------------------------------------------
// Lining up what was heard with the notes
// ---------------------------------------------------------------------

const MISMATCH = -0.4; // heard something else where the notes have a word (times the word's weight)
const GAP = -0.35; // a word heard that is not in the notes, or a word in the notes not heard

type Fit = { end: number; score: number; confidence: number };

// What bestFit needs to know about the notes, worked out once per slide.
type Prepared = {
  tokens: Token[];
  ids: Int32Array; // for each notes word, which distinct word it is
  distinct: Token[]; // one token for each different word in the notes
  weights: Float64Array; // for each notes word, how much it counts
};

function prepare(tokens: Token[]): Prepared {
  const index = new Map<string, number>();
  const distinct: Token[] = [];
  const ids = new Int32Array(tokens.length);
  const weights = new Float64Array(tokens.length);
  tokens.forEach((token, i) => {
    let id = index.get(token.word);
    if (id === undefined) {
      id = distinct.length;
      index.set(token.word, id);
      distinct.push(token);
    }
    ids[i] = id;
    weights[i] = weight(token.word);
  });
  return { tokens, ids, distinct, weights };
}

// Finds where the heard words fit best in notes[from, to). Returns the index
// just after the last matched word (the word that should come next), the raw
// score and a 0-1 confidence. Only the end of what was heard matters most:
// the alignment is allowed to ignore early heard words (ad-libs) for free.
// `rows[i][id]` is how close heard word i is to the distinct notes word `id`.
function bestFit(
  heard: string[],
  rows: Float32Array[],
  notes: Prepared,
  from: number,
  to: number,
  penalty: (end: number) => number
): Fit | null {
  const m = heard.length;
  const n = to - from;
  if (m === 0 || n <= 0) return null;

  const heardWeights = heard.map(weight);
  let maximum = 0;
  for (const w of heardWeights) maximum += w;

  // rows: heard words, columns: notes words. previous row first.
  let previous = new Float64Array(n + 1); // row 0 is all zeros: free to start anywhere
  let current = new Float64Array(n + 1);

  for (let i = 1; i <= m; i++) {
    current[0] = 0;
    const row = rows[i - 1];
    const heardWeight = heardWeights[i - 1];
    for (let j = 1; j <= n; j++) {
      const at = from + j - 1;
      const noteWeight = notes.weights[at];
      const w = Math.max(noteWeight, heardWeight * 0.5);
      const s = row[notes.ids[at]];
      const diagonal = previous[j - 1] + (s > 0 ? w * s : MISMATCH * w);
      const skipHeard = previous[j] + GAP * heardWeight;
      const skipNotes = current[j - 1] + GAP * noteWeight * 0.6;
      current[j] = Math.max(0, diagonal, skipHeard, skipNotes);
    }
    [previous, current] = [current, previous];
  }

  // `previous` now holds the last row.
  let best: Fit | null = null;
  let bestAdjusted = -Infinity;
  for (let j = 1; j <= n; j++) {
    const end = from + j;
    const adjusted = previous[j] - penalty(end);
    if (adjusted > bestAdjusted) {
      bestAdjusted = adjusted;
      best = { end, score: previous[j], confidence: maximum > 0 ? Math.min(1, previous[j] / maximum) : 0 };
    }
  }
  return best;
}

// Finds where these words best fit anywhere in the notes, preferring places
// near `near` (pass null for no preference). Used offline, to line up what
// was really said with the notes when scoring a recording (tools/score.ts).
const preparedCache = new WeakMap<Token[], { prepared: Prepared; rows: Map<string, Float32Array> }>();
export function locate(notes: Token[], heard: string[], near: number | null): { end: number; confidence: number } | null {
  const words = heard.filter((w) => w.length > 0 && !FILLERS.has(w));
  // The same notes are searched many times in a row, so keep the work.
  let cached = preparedCache.get(notes);
  if (!cached) {
    cached = { prepared: prepare(notes), rows: new Map() };
    preparedCache.set(notes, cached);
  }
  const { prepared, rows: rowCache } = cached;
  const rows = words.map((w) => {
    let row = rowCache.get(w);
    if (!row) {
      row = new Float32Array(prepared.distinct.length);
      for (let i = 0; i < prepared.distinct.length; i++) row[i] = similarity(w, prepared.distinct[i]);
      rowCache.set(w, row);
    }
    return row;
  });
  const penalty = near === null ? () => 0 : (end: number) => 0.003 * Math.abs(end - near);
  const fit = bestFit(words, rows, prepared, 0, notes.length, penalty);
  return fit ? { end: fit.end, confidence: fit.confidence } : null;
}

// The hint offered to the recogniser as its "prompt". Whisper reads a prompt
// as the words said just before the sound it is given, and it is given the
// last 8 seconds, which overlap what the speaker has already said. So:
// - The notes coming up must not be in it: Whisper then avoids "repeating"
//   them and makes something else up.
// - The notes just said must stop before the sound starts (the gap), or
//   Whisper leaves out the start of the sound as already written down.
// What it can hold: a short list of the unusual words (names, jargon) around
// the speaker's place, so they are spelt right, then the notes said before
// the sound. The replay tool can try other shapes (docs/VOICE-TUNING.md).
export type HintShape = {
  said: number; // words of notes said before the sound
  gap: number; // words left out just before the speaker's place (about 8 s of speech)
  terms: number; // unusual words listed, at most
  lookahead: number; // how far ahead of the place (in words) to look for them
  ahead: number; // words of the notes coming up, as they are (the old hint; 0 = none)
};
// On the first test recording (Nov 2026) the list of unusual words alone did best
// of the shapes tried (docs/VOICE-TUNING.md), so by default no notes are sent as they are.
export const HINT_SHAPE: HintShape = { said: 0, gap: 20, terms: 12, lookahead: 60, ahead: 0 };

function isUnusual(t: Token, raw: string): boolean {
  if (t.numeric || t.word.length >= 7) return true;
  return /^\p{Lu}/u.test(raw) && t.word.length >= 3 && !SMALL_WORDS.has(t.word);
}

export function hintText(notesText: string, tokens: Token[], position: number, shape: HintShape = HINT_SHAPE): string {
  if (tokens.length === 0) return "";
  const at = Math.max(0, Math.min(tokens.length, position));
  const saidEnd = Math.max(0, at - shape.gap); // the word after the last one said that is sent
  // Unusual words from the start of the sound to a little way ahead.
  const terms: string[] = [];
  const seen = new Set<string>();
  for (let i = saidEnd; i < Math.min(tokens.length, at + shape.lookahead) && terms.length < shape.terms; i++) {
    const t = tokens[i];
    const raw = notesText.slice(t.start, t.end);
    if (!isUnusual(t, raw) || seen.has(t.word)) continue;
    seen.add(t.word);
    terms.push(raw);
  }
  const parts: string[] = [];
  if (terms.length > 0) parts.push(terms.join(", ") + ".");
  const first = Math.max(0, (shape.ahead > 0 ? at : saidEnd) - shape.said);
  const last = shape.ahead > 0 ? Math.min(tokens.length, at + shape.ahead) : saidEnd;
  if (last > first) parts.push(notesText.slice(tokens[first].start, tokens[last - 1].end));
  return parts.join(" ");
}

// ---------------------------------------------------------------------
// The follower
// ---------------------------------------------------------------------

export type FollowState = "waiting" | "following" | "unsure";

export type Update = {
  state: FollowState;
  // The index (in the notes' words) of the word that comes next.
  position: number;
  confidence: number; // of the latest reading, 0 to 1
  moved: boolean; // did the position change on this reading
  // For the diagnostics log: what the matcher made of this reading, in words.
  why: string;
  score: number; // the raw match score of the best fit found (0 if none)
  words: number; // how many heard words were used
};

export type Tuning = {
  heardWords: number; // how many of the newest heard words to line up
  accept: number; // the least confidence needed to move on one reading
  weakAccept: number; // with two readings in a row agreeing, this much is enough
  minScore: number; // the least raw score needed (about two real words matching)
  maxForward: number; // the most it will move forward on one ordinary reading
  maxBack: number; // the most it will step back (the speaker repeated something)
  firstSearch: number; // how far into the notes to look for the very first words
  ahead: number; // how far ahead of the current spot to look normally
  jumpConfidence: number; // the confidence needed for a big jump
  unsureAfter: number; // readings in a row that do not fit before saying "unsure"
  searchAllAfter: number; // readings in a row that do not fit before searching the whole notes
};

export const DEFAULT_TUNING: Tuning = {
  heardWords: 12,
  accept: 0.5,
  weakAccept: 0.33,
  minScore: 1.6,
  maxForward: 30,
  maxBack: 6,
  firstSearch: 80,
  ahead: 45,
  jumpConfidence: 0.7,
  unsureAfter: 3,
  searchAllAfter: 6,
};

export class Follower {
  private notes: Token[] = [];
  private prepared: Prepared = prepare([]);
  // How close each heard word is to every different word in the notes. A
  // word is only compared once, however many readings it turns up in.
  private rowCache = new Map<string, Float32Array>();
  private tuning: Tuning;
  private position = 0;
  private state: FollowState = "waiting";
  private misses = 0;
  private heardAnything = false;
  private pendingJump: number | null = null;
  private weakAt: number | null = null; // where the last weak reading pointed
  private noteWords = new Set<string>();

  constructor(text = "", tuning: Partial<Tuning> = {}) {
    this.tuning = { ...DEFAULT_TUNING, ...tuning };
    this.setNotes(text);
  }

  // New notes (a new slide): start again from the top.
  setNotes(text: string) {
    this.notes = tokenize(text);
    this.prepared = prepare(this.notes);
    this.rowCache.clear();
    this.noteWords = new Set(this.notes.map((t) => t.word));
    this.reset();
  }

  reset() {
    this.position = 0;
    this.state = "waiting";
    this.misses = 0;
    this.heardAnything = false;
    this.pendingJump = null;
    this.weakAt = null;
  }

  get wordCount(): number {
    return this.notes.length;
  }

  get tokens(): Token[] {
    return this.notes;
  }

  current(): Update {
    return { state: this.state, position: this.position, confidence: 0, moved: false, why: "", score: 0, words: 0 };
  }

  // The operator moved the notes themselves (a nudge or a jump). Carry on
  // from this word.
  moveTo(position: number) {
    this.position = Math.max(0, Math.min(this.notes.length, position));
    this.misses = 0;
    this.pendingJump = null;
    if (this.state === "unsure") this.state = "following";
  }

  // Gives the newest words the recogniser heard (the whole latest reading is
  // fine; only the end of it is used).
  hear(text: string | string[]): Update {
    const t = this.tuning;
    const raw = Array.isArray(text) ? text : tokenize(text).map((x) => x.word);
    const words = raw.filter((w) => w.length > 0 && !FILLERS.has(w)).slice(-t.heardWords);

    if (this.notes.length === 0 || words.length === 0) {
      return this.ignored(this.notes.length === 0 ? "ignored: this slide has no notes" : "ignored: no usable words (only fillers)", words.length);
    }

    // Silence and background noise make recognisers say things like "thank you".
    // Ignore a short reading like that unless it really is in the notes.
    if (words.length <= 4) {
      const phrase = words.join(" ");
      if (PHANTOMS.includes(phrase) && !words.every((w) => this.noteWords.has(w))) {
        return this.ignored('ignored: "' + phrase + '" is a common phantom phrase (noise or silence)', words.length);
      }
    }

    const searchingAll = this.misses >= t.searchAllAfter;
    const first = !this.heardAnything;
    const n = this.notes.length;
    const margin = words.length + 2;

    let from: number;
    let to: number;
    let penalty: (end: number) => number;
    if (searchingAll) {
      from = 0;
      to = n;
      penalty = (end) => 0.002 * Math.abs(end - this.position);
    } else if (first) {
      from = 0;
      to = Math.min(n, t.firstSearch + margin);
      penalty = (end) => 0.004 * end;
    } else {
      from = Math.max(0, this.position - t.maxBack - margin);
      to = Math.min(n, this.position + t.ahead + margin);
      const position = this.position;
      penalty = (end) => {
        const d = end - position;
        return d >= 0 ? 0.01 * d : 0.3 + 0.06 * -d;
      };
    }

    const fit = bestFit(words, words.map((w) => this.row(w)), this.prepared, from, to, penalty);
    if (!fit || fit.score < t.minScore) {
      this.weakAt = null;
      return this.miss(
        "no match: nothing in " + (searchingAll ? "the whole notes" : "the nearby notes") + " fits these words (best score " + (fit ? fit.score.toFixed(1) : "0") + ", needs " + t.minScore + ")",
        true,
        true,
        fit ? fit.score : 0,
        words.length
      );
    }
    if (fit.confidence < t.accept) {
      // Not sure enough on its own. But if the last reading pointed to about
      // the same place, two weak readings agreeing is good evidence (this is
      // what keeps it going with a poor microphone or a strong accent).
      const agrees =
        fit.confidence >= t.weakAccept && this.weakAt !== null && Math.abs(fit.end - this.weakAt) <= 12 + words.length / 2;
      this.weakAt = fit.confidence >= t.weakAccept ? fit.end : null;
      if (agrees) return this.accept(fit, "matched: two weak readings agree", words.length);
      return this.miss(
        "unsure fit (confidence " + fit.confidence.toFixed(2) + ", needs " + t.accept + "); waiting for another reading to agree",
        true,
        false,
        fit.score,
        words.length
      );
    }

    const advance = fit.end - this.position;
    const ordinary = first || (advance >= -t.maxBack && advance <= t.maxForward);

    if (ordinary && !searchingAll) {
      // A small step back is only believed if the fit is strong.
      if (advance < 0 && fit.confidence < 0.7)
        return this.miss("a step back of " + -advance + " words was not believed (confidence " + fit.confidence.toFixed(2) + ")", true, true, fit.score, words.length);
      return this.accept(fit, first ? "matched: first words found" : "matched", words.length);
    }

    // A big jump (skipped ahead, jumped back, or found again after being lost).
    // Believe it only if the fit is strong and the next reading agrees.
    if (fit.confidence >= t.jumpConfidence) {
      if (this.pendingJump !== null && Math.abs(fit.end - this.pendingJump) <= 10 + words.length) {
        return this.accept(fit, "matched: big jump confirmed by two readings", words.length);
      }
      this.pendingJump = fit.end;
      return this.miss("big jump to word " + fit.end + " seen once; waiting for a second reading to agree", false, true, fit.score, words.length);
    }
    return this.miss(
      "big jump to word " + fit.end + " not believed (confidence " + fit.confidence.toFixed(2) + ", needs " + t.jumpConfidence + ")",
      true,
      true,
      fit.score,
      words.length
    );
  }

  private ignored(why: string, words: number): Update {
    return { state: this.state, position: this.position, confidence: 0, moved: false, why, score: 0, words };
  }

  private row(word: string): Float32Array {
    let row = this.rowCache.get(word);
    if (!row) {
      const distinct = this.prepared.distinct;
      row = new Float32Array(distinct.length);
      for (let i = 0; i < distinct.length; i++) row[i] = similarity(word, distinct[i]);
      if (this.rowCache.size > 4000) this.rowCache.clear();
      this.rowCache.set(word, row);
    }
    return row;
  }

  private accept(fit: Fit, why: string, words: number): Update {
    const moved = fit.end !== this.position;
    this.weakAt = null;
    this.position = fit.end;
    this.state = "following";
    this.misses = 0;
    this.heardAnything = true;
    this.pendingJump = null;
    return { state: this.state, position: this.position, confidence: fit.confidence, moved, why: why + (moved ? "" : " (same place)"), score: fit.score, words };
  }

  private miss(why: string, clearPending = true, clearWeak = true, score = 0, words = 0): Update {
    if (clearPending) this.pendingJump = null;
    if (clearWeak) this.weakAt = null;
    this.misses += 1;
    if (this.misses >= this.tuning.unsureAfter && this.heardAnything) {
      this.state = "unsure";
    }
    return { state: this.state, position: this.position, confidence: 0, moved: false, why, score, words };
  }
}
