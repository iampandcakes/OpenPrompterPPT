# Voice follow: recording, replaying and scoring

Tuning voice follow by reading aloud live is slow, and no two tries are the same. Instead:
record a session once, then replay the same speech as many times as needed with different
models and settings, and get numbers that can be compared.

## 1. Record a session (in the app)
1. Turn on voice follow and wait for "Voice: listening".
2. Settings > Voice Follow > Diagnostics Log > **Record session**.
3. Run the talk as normal: change slides, nudge, pause. The button shows how long it has been recording.
4. Press **Stop recording**. **Open recordings** shows the folder.

Each recording is a folder (named by date and time) in `%APPDATA%\com.sebastiancookwiss.openprompterppt\recordings`:
- `audio.wav`: what Whisper heard (16 kHz, after the gain). About 115 MB an hour; stops by itself at 3 hours.
- `events.jsonl`: every slide and its notes, every reading and what the matcher did, nudges,
  pauses and hints, each with its time in seconds into `audio.wav`.

Recordings never leave the laptop. They hold the speaker's voice and the notes, so treat them like the notes.

**Recordings of speakers made elsewhere** (a phone, Audacity) work too. Save as `.wav` and put the
notes in a text file (a line with only `---` starts the next slide), then:
```
npm run voice:replay -- --make-session "C:\path\speech.wav" --notes "C:\path\notes.txt"
```
With several slides, the slides are spread evenly over the sound to begin with. Set the real times by
editing the `"t"` of each slide line in `events.jsonl`.

## 2. Make the reference (once per recording)
```
npm run voice:replay -- "<session folder>" --reference
```
This gives Whisper the whole recording in long pieces. That is slower but far more accurate than
the live 8-second windows, and it says when each word was said. The result is `reference.jsonl`.
It uses the best model in the whisper folder. For the best reference, install the Large model
(Settings > Voice Follow > Set Up Automatically) or name one with `--model ggml-small.en.bin`.

## 3. Replay (optional, to try models and the hint)
```
npm run voice:replay -- "<session folder>"
npm run voice:replay -- "<session folder>" --model ggml-small.en.bin
npm run voice:replay -- "<session folder>" --hint live
npm run voice:replay -- "<session folder>" --fast
```
This plays `audio.wav` through the same listener the app uses, asking a real Whisper helper, with the
original slides, nudges and pauses. The time Whisper takes counts as passing, as it does live, so a slow
model falls behind just as it would on the night. The result is `replay-<model>-hint-<mode>.jsonl`.
- `--hint off | recorded | live`: no hint, the hints sent during the recording, or hints worked out
  afresh by the matcher (needs Node). The default is the setting at the time of the recording.
- `--fast`: pretend Whisper answers at once. This shows what the matcher could do with no delay.
- `--ms 1800`: pretend every reading takes 1800 ms. **Use this when comparing.** Whisper's real time
  varies a little from reading to reading, which changes which bits of sound get sent, so two plain
  replays of the same thing score differently (on the test recording, 79% to 92% on track). With
  `--ms` the same settings always give the same score. The real time is still kept, so the
  Whisper ms column still shows which setting is slower. Pick a value close to the real median.
- `--helper-arg ARG`: pass a setting to whisper-server (repeat for each word), for example
  `--helper-arg --no-fallback` or `--helper-arg --beam-size --helper-arg 5`.
  `whisper-server.exe --help` lists them.
- `--tag NAME`: add NAME to the output file name, so tries with different settings are kept apart.
- It runs its own helper on a free port from 8191, so the app can stay open.

**Trying hint shapes**: the hint's shape is `HINT_SHAPE` in `src/lib/follow.ts`. For a replay, set
`OPPT_HINT_SHAPE` to change it without editing code (with `--hint live`). In PowerShell:
```
$env:OPPT_HINT_SHAPE='{"gap":30}'; npm run voice:replay -- "<folder>" --ms 1800 --hint live --tag gap30
$env:OPPT_HINT_SHAPE='{"said":25,"gap":0,"terms":0,"ahead":60}'; npm run voice:replay -- "<folder>" --ms 1800 --hint live --tag old
Remove-Item Env:OPPT_HINT_SHAPE
```
The fields are `said` (words of notes said before the sound), `gap` (words left out just before the
speaker's place, so the hint stops before the 8 seconds sent), `terms` and `lookahead` (how many
unusual words to list, looking how far ahead), and `ahead` (notes still to come, as they are; the
first version of the hint, which sent 60).

The replay uses the app's whisper folder and the model and threads from the recording, unless told
otherwise (`--whisper`, `--model`, `--threads`). Whisper's speed depends on the laptop, so for timing,
replay on the show laptop.

## 4. Score
```
npm run voice:score -- "<session folder>"
```
This scores every run in the folder side by side: the live session (`events.jsonl`) and each replay.
| column | meaning |
|---|---|
| heard right | recognition: the share of the words said in each reading's 8 seconds that Whisper got right |
| made up | recognition: the share of the words Whisper gave that were not said at all |
| on track | share of the time the notes line was within 12 words (a line or two) of the speaker |
| lag | how many seconds ago the speaker said the word the notes line is on. Median and 90% (the slow moments) |
| unsure | share of the time the label said "Voice: unsure" while the speaker was on script |
| wrong jumps | the notes moved well away from where the speaker was |
| longest stall | the longest time the speaker read on 25+ words and the notes did not move |
| Whisper ms | how long each reading took |

**heard right** and **made up** check Whisper alone, every reading against the reference, ad-libs
included. Spelling differences (organising, organizing) and numbers written either way (20, twenty)
count as right. Words near the edges of the window are not required, and a word a second or so
outside it by the reference's times still counts as said, since those times are rough. Expect a
few percent of "made up" even from a perfect recogniser.

The other columns are about following. Only time where the speaker was clearly on script is scored. Ad-libs and paused time are left out.
The operator's nudges are left out too, so the matcher is scored on its own. Add `--nudges` to
include them, which makes it match what happened live.

**Trying matcher settings** (no Whisper needed: seconds, not minutes):
```
npm run voice:score -- "<folder>" --tune accept=0.45 --tune heardWords=10
npm run voice:score -- "<folder>" --run replay-ggml-base.en-hint-off.jsonl --sweep accept=0.4,0.5,0.6 --sweep weakAccept=0.25,0.33
```
The settings are the `Tuning` in `src/lib/follow.ts`. A sweep tries every combination and lists the
best first. When a setting wins across several recordings, change its value in `DEFAULT_TUNING`.

**Finding the bad moments**: `--details` lists each wrong jump and stall with its time (for example
`3:42`), and the five readings Whisper got most wrong, with what was said and what it heard, so
you can listen to that part of `audio.wav`.

## What can be tuned, and how
Voice follow has two halves: **recognition** (Whisper turning sound into words) and **matching**
(lining those words up with the notes). The same table scores both: "heard right" and "made up"
for recognition, the rest for following. "On track" is what matters in the end, but recognition
scores say *why*: a setting that hears worse but follows as well is relying on luck in the matcher.

| what | how to try it | replay needed? |
|---|---|---|
| Matcher settings (`Tuning` in `follow.ts`) | `voice:score --tune` / `--sweep` | no: seconds |
| Model (Light, Base, Large) | `voice:replay --model ggml-small.en.bin` | yes |
| Notes hint on or off, and its shape | `--hint off` / `--hint live`, `OPPT_HINT_SHAPE` | yes |
| Whisper's own settings (fallback, beam size) | `--helper-arg ...` | yes |
| Threads | `--threads 6` | yes, on the show laptop |
| Speech detector, window length, how often it asks | the numbers in `src-tauri/src/voice.rs` (`Listener`), then replay | yes |
| Microphone, gain, room | cannot be replayed: the recording is after the gain. Record again | new recording |

A routine for a new recording:
1. `--reference` (with the Large model if it is installed: a reference made by the same model as
   a replay flatters that model). Then replays with `--ms` (near the real median) for each model
   and for hint off and live. Compare heard right, made up, on track and lag. Then look at Whisper ms: the winner must also be fast
   enough on the show laptop (replay there without `--ms` to check).
2. Take the best recognition run and `--sweep` matcher settings on it.
3. Keep a change only if it wins on several recordings.

Keep to Base or Large for medical talks: Light gets too many medical words wrong.

### What the test recording showed (Nov 2026, one text-to-speech voice, base.en)
- Replays without `--ms` vary by about 10 points of on track from run to run. Compare with `--ms`.
- At 1800 ms:

  | hint | heard right | made up | on track | Whisper 90% within |
  |---|---|---|---|---|
  | none | 96% | 2% | 87% | 2.2 s |
  | first version (25 notes words before the place, 60 after) | 75% | 10% | 88% | 3.6 s |
  | unusual words only | 86% | 4% | 82% | 2.1 s |
  | notes said, up to the place | 53% | 33% | 83% | 2.3 s |
  | notes said, up to 20 words short of the place | 76% | 4% | 73% | 2.0 s |

  No hint heard best. The first hint followed as well, but heard a quarter of the words wrong and
  was slower. In plain replays some of its readings took 8 to 11 s, which is mostly why it looked
  so bad live (38% on track).
- Sending notes said up to the place made Whisper leave out the start of the sound (it took those
  words as already written down), hence a third "made up" from the words it wrote instead.
- The hint is now the unusual words only (`HINT_SHAPE`): the best hint for hearing, and as fast
  as no hint. It stays off by default until real recordings with medical terms show it helps.
- `--no-fallback` changed no words and no clear speed on this recording.
- Whisper sometimes returns far too little: at 0:39, 8 seconds of clear speech came back as
  "everyday tool." `--details` shows these.
- A synthetic voice says names and jargon clearly, which is where a hint should help most, so this
  says little about the hint for real speakers. Real recordings are needed to settle it.

## Things to keep in mind
- The reference is itself made by Whisper, so it is not perfect. It is much better than the live
  readings, but a mumbled name can still be wrong. If a score looks odd, check `--details` against the sound.
- One recording is one speaker in one room. Look for settings that win across several recordings
  (different speakers, accents and microphones), not just one.
- Test recordings made with Windows text-to-speech are fine for checking the tools work. They say
  little about real accents.

## Files
- `src-tauri/src/voice.rs`: recording (`start_recording`, `record_event`) and the `Listener` shared with replays.
- `src-tauri/src/replay.rs`: replay and reference. `src-tauri/examples/replay.rs`: the command.
- `tools/scoring.ts`, `tools/score.ts`: scoring. `tools/follow-worker.ts`: the matcher for `--hint live`.
- Tests: `npm test` (matcher and scoring), `cargo test` in `src-tauri` (recording and replay).
