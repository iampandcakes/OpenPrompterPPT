// replay.rs
//
// Plays a recorded session (see "Recording a session" in voice.rs) back
// through voice follow, away from the live app, so changes can be tried on
// the same speech again and again and compared fairly.
//
// Two jobs, both used by the replay tool (examples/replay.rs):
//
//   1. replay: feeds audio.wav through the same listener as the app (the same
//      noise detector and the same choices about what to send), asks a real
//      Whisper helper, and writes the readings out with their times, as if it
//      had happened live. The time Whisper takes is counted as passing, as it
//      does live, so a slow model is seen to fall behind. Slides, nudges and
//      pauses are taken from the original recording.
//
//   2. reference: works out what was really said, and when, by giving Whisper
//      the whole recording in long pieces (much more accurate than the live
//      8-second windows). The scoring tool (tools/score.ts) lines this up with
//      the notes to know where the speaker really was at each moment.
//
// Neither needs Tauri, the microphone or the screen.

use std::path::Path;
use std::time::Instant;

use serde_json::{json, Value};

use crate::voice::{self, Decision, Listener, TimedWord, WHISPER_RATE};

// ---------------------------------------------------------------------
// Sound files
// ---------------------------------------------------------------------

// Reads a .wav file into one channel of samples (-1 to 1) and its rate.
// Handles 8, 16, 24 and 32-bit PCM and 32-bit float, any number of channels.
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let data = std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    parse_wav(&data).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse_wav(data: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("not a .wav file (convert it to .wav first, for example with Audacity)".to_string());
    }
    let u16_at = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None; // kind, channels, rate, bits
    while at + 8 <= data.len() {
        let id = &data[at..at + 4];
        let size = u32_at(at + 4) as usize;
        let body = at + 8;
        if id == b"fmt " && body + 16 <= data.len() {
            let mut kind = u16_at(body);
            if kind == 0xFFFE && body + 26 <= data.len() {
                // "Extensible": the real kind is the start of the sub-format.
                kind = u16_at(body + 24);
            }
            format = Some((kind, u16_at(body + 2), u32_at(body + 4), u16_at(body + 14)));
        } else if id == b"data" {
            let (kind, channels, rate, bits) = format.ok_or("the sound comes before its format")?;
            // A file still being written (or cut short) may say 0 or too much.
            let end = if size == 0 || body + size > data.len() { data.len() } else { body + size };
            let bytes = &data[body..end];
            let channels = channels.max(1) as usize;
            let width = (bits as usize + 7) / 8;
            let sample = |chunk: &[u8]| -> f32 {
                match (kind, bits) {
                    (1, 8) => (chunk[0] as f32 - 128.0) / 128.0,
                    (1, 16) => i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0,
                    (1, 24) => (i32::from_le_bytes([0, chunk[0], chunk[1], chunk[2]]) >> 8) as f32 / 8_388_608.0,
                    (1, 32) => i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f32 / 2_147_483_648.0,
                    (3, 32) => f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]),
                    _ => 0.0,
                }
            };
            if !matches!((kind, bits), (1, 8) | (1, 16) | (1, 24) | (1, 32) | (3, 32)) {
                return Err(format!("this kind of .wav is not supported (format {kind}, {bits}-bit); save it as 16-bit PCM"));
            }
            let frame = width * channels;
            let mut out = Vec::with_capacity(bytes.len() / frame.max(1));
            for chunk in bytes.chunks_exact(frame) {
                let mut sum = 0.0;
                for c in 0..channels {
                    sum += sample(&chunk[c * width..(c + 1) * width]);
                }
                out.push(sum / channels as f32);
            }
            return Ok((out, rate.max(1)));
        }
        at = body + size + (size & 1);
    }
    Err("no sound found in the file".to_string())
}

// The sound at 16 kHz, the rate Whisper wants.
pub fn to_whisper_rate(samples: &[f32], rate: u32) -> Vec<f32> {
    if rate == WHISPER_RATE {
        return samples.to_vec();
    }
    let mut out = Vec::new();
    voice::Resampler::new(rate, WHISPER_RATE).process(samples, &mut out);
    out
}

// Reads events.jsonl (one JSON object per line). Bad lines are skipped.
pub fn read_events(path: &Path) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .filter(|v| v.is_object())
        .collect())
}

pub fn write_events(path: &Path, events: &[Value]) -> Result<(), String> {
    let mut text = String::new();
    for event in events {
        text.push_str(&event.to_string());
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

fn time_of(event: &Value) -> f64 {
    event.get("t").and_then(|t| t.as_f64()).unwrap_or(0.0)
}

fn kind_of(event: &Value) -> &str {
    event.get("kind").and_then(|k| k.as_str()).unwrap_or("")
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

// ---------------------------------------------------------------------
// 1. Replay
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HintMode {
    Off,
    // The hints the app sent during the recording, at the same times.
    AsRecorded,
    // Worked out afresh from where the matcher is (needs the follow worker).
    Live,
}

pub struct Options {
    pub interval: f64, // seconds between looks at the sound (1.0 in the app)
    // If set, pretend every reading took this long, instead of the real time.
    // 0 means "Whisper answers at once", to see the matcher at its best.
    pub fixed_ms: Option<f64>,
    pub hint: HintMode,
}

impl Default for Options {
    fn default() -> Options {
        Options { interval: 1.0, fixed_ms: None, hint: HintMode::Off }
    }
}

// Asks Whisper: (wav bytes, hint) -> words heard.
pub type Transcriber<'a> = dyn FnMut(&[u8], &str) -> Result<String, String> + 'a;
// Tells the matcher something (a slide, a nudge, a reading, a pause) and gets
// back the new hint, if it changed (Some("") turns the hint off).
pub type FollowLink<'a> = dyn FnMut(&Value) -> Option<String> + 'a;

// Replays `samples` (at `rate`) with the slides, nudges and pauses in
// `original`. Returns the new events, in time order, in the same form as a
// recording's events.jsonl, so the scoring tool reads both the same way.
pub fn replay(
    samples: &[f32],
    rate: u32,
    original: &[Value],
    options: &Options,
    transcribe: &mut Transcriber,
    mut follow: Option<&mut FollowLink>,
    mut progress: impl FnMut(f64, &Value),
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    // The things to carry over from the original, in time order.
    let mut carried: Vec<Value> = original
        .iter()
        .filter(|e| match kind_of(e) {
            "slide" | "move" | "pause" | "resume" => true,
            "hint" => options.hint == HintMode::AsRecorded,
            _ => false,
        })
        .cloned()
        .collect();
    carried.sort_by(|a, b| time_of(a).partial_cmp(&time_of(b)).unwrap_or(std::cmp::Ordering::Equal));
    let mut carried = carried.into_iter().peekable();

    let mut listener = Listener::new();
    let mut hint = String::new();
    let mut paused = false;
    let mut seq: u64 = 0;
    let mut last_send = 0.0f64;
    let mut busy_until = 0.0f64;
    // A reading that has been asked for but whose answer "arrives" later.
    let mut pending: Option<Value> = None;

    let step = (rate as usize / 100).max(1); // 10 ms at a time
    let total = samples.len();
    let mut at = 0usize;

    // Hands over everything that has happened by `clock`, in time order.
    let deliver = |clock: f64,
                       pending: &mut Option<Value>,
                       carried: &mut std::iter::Peekable<std::vec::IntoIter<Value>>,
                       out: &mut Vec<Value>,
                       hint: &mut String,
                       paused: &mut bool,
                       follow: &mut Option<&mut FollowLink>| loop {
        let next_carried = carried.peek().map(time_of).filter(|t| *t <= clock);
        let next_pending = pending.as_ref().map(time_of).filter(|t| *t <= clock);
        let event = match (next_carried, next_pending) {
            (Some(a), Some(b)) if a <= b => carried.next(),
            (Some(_), None) => carried.next(),
            (_, Some(_)) => pending.take(),
            (None, None) => None,
        };
        let Some(event) = event else { break };
        match kind_of(&event) {
            "pause" => *paused = true,
            "resume" => *paused = false,
            "hint" => *hint = event.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string(),
            _ => {}
        }
        // The matcher hears about everything except recorded hints.
        if kind_of(&event) != "hint" {
            if let Some(link) = follow.as_mut() {
                if let Some(new_hint) = link(&event) {
                    if options.hint == HintMode::Live {
                        *hint = new_hint;
                    }
                }
            }
        }
        out.push(event);
    };

    while at < total {
        let end = (at + step).min(total);
        listener.take_in(&samples[at..end], rate);
        at = end;
        let clock = at as f64 / rate as f64;
        deliver(clock, &mut pending, &mut carried, &mut out, &mut hint, &mut paused, &mut follow);

        if paused {
            listener.clear();
            last_send = clock;
            continue;
        }
        if clock < busy_until || clock - last_send < options.interval {
            continue;
        }
        last_send = clock;
        let check = listener.check();
        if check.decision != Decision::Send {
            continue;
        }
        seq += 1;
        let wav = voice::wav_bytes(&check.snapshot);
        let started = Instant::now();
        let result = transcribe(&wav, &hint);
        let real_ms = started.elapsed().as_secs_f64() * 1000.0;
        let ms = options.fixed_ms.unwrap_or(real_ms);
        busy_until = clock + ms / 1000.0;
        match result {
            Ok(text) if !text.is_empty() => {
                let echo = !hint.is_empty() && voice::looks_like_hint(&text, &hint, check.seen.speech);
                let mut reading = listener.reading_json(&check, seq, &text, ms.round() as u64, !hint.is_empty(), echo);
                if let Some(map) = reading.as_object_mut() {
                    map.insert("kind".to_string(), json!("reading"));
                    map.insert("end".to_string(), json!(round3(clock)));
                    map.insert("t".to_string(), json!(round3(busy_until)));
                    // With a fixed time, how long Whisper really took (to compare speeds).
                    if options.fixed_ms.is_some() {
                        map.insert("realMs".to_string(), json!(real_ms.round() as u64));
                    }
                }
                progress(clock / (total as f64 / rate as f64), &reading);
                pending = Some(reading);
            }
            Ok(_) => {}
            Err(e) => {
                let note = json!({ "t": round3(busy_until), "kind": "error", "text": e });
                progress(clock / (total as f64 / rate as f64), &note);
                out.push(note);
            }
        }
    }
    // Whatever is left (a last answer, events after the sound ended).
    deliver(f64::INFINITY, &mut pending, &mut carried, &mut out, &mut hint, &mut paused, &mut follow);
    out
}

// ---------------------------------------------------------------------
// 2. Reference: what was really said, and when
// ---------------------------------------------------------------------

// Pieces are cut at the quietest moment between these lengths (Whisper works
// on 30 seconds at a time).
const PIECE_MIN: f64 = 18.0;
const PIECE_MAX: f64 = 28.0;

// Where to cut the sound into pieces for Whisper: at the quietest 0.3 s
// between PIECE_MIN and PIECE_MAX into each piece. Returns (start, end) in samples.
pub fn pieces(samples: &[f32]) -> Vec<(usize, usize)> {
    let rate = WHISPER_RATE as usize;
    let quiet = (0.3 * rate as f64) as usize;
    let mut out = Vec::new();
    let mut start = 0;
    while start < samples.len() {
        let longest = start + (PIECE_MAX * rate as f64) as usize;
        if longest >= samples.len() {
            out.push((start, samples.len()));
            break;
        }
        let shortest = start + (PIECE_MIN * rate as f64) as usize;
        let mut best = (f32::INFINITY, longest);
        let mut at = shortest;
        while at + quiet <= longest {
            let energy: f32 = samples[at..at + quiet].iter().map(|s| s * s).sum();
            if energy < best.0 {
                best = (energy, at + quiet / 2);
            }
            at += quiet / 3;
        }
        out.push((start, best.1));
        start = best.1;
    }
    out
}

// Asks Whisper: (wav bytes, prompt) -> words with times within the piece.
pub type TimedTranscriber<'a> = dyn FnMut(&[u8], &str) -> Result<Vec<TimedWord>, String> + 'a;

// The words of the whole recording with their times (in seconds from the
// start). Pieces with almost no speech are skipped: Whisper tends to invent
// words ("thank you") for silence.
pub fn reference(
    samples16k: &[f32],
    transcribe: &mut TimedTranscriber,
    mut progress: impl FnMut(f64, &str),
) -> Result<Vec<TimedWord>, String> {
    let rate = WHISPER_RATE as f64;
    // Learn the room's background level over the whole recording first.
    let mut floor = voice::NoiseFloor::new();
    let frame = (WHISPER_RATE / 50) as usize;
    for chunk in samples16k.chunks_exact(frame) {
        floor.update(voice::frame_db(chunk));
    }
    let limit = floor.threshold_db();

    let mut words: Vec<TimedWord> = Vec::new();
    let all = pieces(samples16k);
    for (i, (start, end)) in all.iter().enumerate() {
        let piece = &samples16k[*start..*end];
        let speech = voice::speech_frames(piece, limit) as f64 / 50.0;
        if speech < 0.5 {
            progress((i + 1) as f64 / all.len() as f64, "");
            continue;
        }
        // What was said just before, so Whisper carries on smoothly.
        let before: Vec<&str> = words.iter().rev().take(40).map(|w| w.word.as_str()).collect();
        let prompt = before.into_iter().rev().collect::<Vec<_>>().join(" ");
        let heard = transcribe(&voice::wav_bytes(piece), &prompt)?;
        let offset = *start as f64 / rate;
        let text: Vec<&str> = heard.iter().map(|w| w.word.as_str()).collect();
        progress((i + 1) as f64 / all.len() as f64, &text.join(" "));
        for w in heard {
            words.push(TimedWord { word: w.word, start: round3(w.start + offset), end: round3(w.end + offset) });
        }
    }
    Ok(words)
}

pub fn reference_events(words: &[TimedWord], info: Value) -> Vec<Value> {
    let mut out = vec![info];
    for w in words {
        out.push(json!({ "t": w.end, "kind": "word", "word": w.word, "start": w.start, "end": w.end }));
    }
    out
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f64, amplitude: f32) -> Vec<f32> {
        (0..(seconds * WHISPER_RATE as f64) as usize)
            .map(|i| amplitude * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / WHISPER_RATE as f32).sin())
            .collect()
    }

    fn silence(seconds: f64) -> Vec<f32> {
        vec![0.0; (seconds * WHISPER_RATE as f64) as usize]
    }

    #[test]
    fn reads_back_what_the_app_writes() {
        let samples: Vec<f32> = (0..1000).map(|i| ((i % 50) as f32 - 25.0) / 30.0).collect();
        let (read, rate) = parse_wav(&voice::wav_bytes(&samples)).unwrap();
        assert_eq!(rate, WHISPER_RATE);
        assert_eq!(read.len(), samples.len());
        for (a, b) in read.iter().zip(&samples) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    #[test]
    fn reads_stereo_and_float_files() {
        // Stereo 16-bit at 44.1 kHz: left 0.5, right -0.25 -> mono 0.125.
        let mut wav = Vec::new();
        let frames = 100u32;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + frames * 4).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&44_100u32.to_le_bytes());
        wav.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        // An extra chunk the reader must step over.
        wav.extend_from_slice(b"LIST");
        wav.extend_from_slice(&3u32.to_le_bytes());
        wav.extend_from_slice(&[1, 2, 3, 0]); // odd size, padded
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(frames * 4).to_le_bytes());
        for _ in 0..frames {
            wav.extend_from_slice(&16384i16.to_le_bytes());
            wav.extend_from_slice(&(-8192i16).to_le_bytes());
        }
        let (read, rate) = parse_wav(&wav).unwrap();
        assert_eq!(rate, 44_100);
        assert_eq!(read.len(), 100);
        assert!((read[0] - 0.125).abs() < 1e-3);

        let mut float = voice::wav_bytes(&[]);
        float[20] = 3; // float
        float[34] = 32; // bits
        float.truncate(44);
        for v in [0.25f32, -0.5] {
            float.extend_from_slice(&v.to_le_bytes());
        }
        let (read, _) = parse_wav(&float).unwrap();
        assert_eq!(read, vec![0.25, -0.5]);
        assert!(parse_wav(b"not a wav file at all").is_err());
    }

    #[test]
    fn pieces_are_cut_in_the_quiet() {
        // 20 s of sound, 1 s gap, 20 s of sound: the cut lands in the gap.
        let mut samples = tone(20.0, 0.2);
        samples.extend(silence(1.0));
        samples.extend(tone(20.0, 0.2));
        let cuts = pieces(&samples);
        assert_eq!(cuts.len(), 2);
        let cut = cuts[0].1 as f64 / WHISPER_RATE as f64;
        assert!(cut > 20.0 && cut < 21.0, "cut at {cut}");
        assert_eq!(cuts[1].1, samples.len());
        // Every piece is short enough for Whisper.
        let long = tone(100.0, 0.2);
        for (a, b) in pieces(&long) {
            assert!((b - a) as f64 / WHISPER_RATE as f64 <= PIECE_MAX + 0.01);
        }
    }

    #[test]
    fn replay_sends_speech_and_counts_whisper_time() {
        // 3 s quiet, 6 s "speech", 3 s quiet.
        let mut samples = silence(3.0);
        samples.extend(tone(6.0, 0.1));
        samples.extend(silence(3.0));
        let original = vec![
            json!({"t": 0.0, "kind": "start"}),
            json!({"t": 0.5, "kind": "slide", "slide": 1, "notes": "hello there"}),
            json!({"t": 7.0, "kind": "move", "word": 1}),
            json!({"t": 2.0, "kind": "reading", "text": "old reading, not carried over"}),
        ];
        let mut asked = 0;
        let mut transcribe = |_wav: &[u8], _hint: &str| -> Result<String, String> {
            asked += 1;
            Ok(format!("words {asked}"))
        };
        let options = Options { fixed_ms: Some(1500.0), ..Options::default() };
        let events = replay(&samples, WHISPER_RATE, &original, &options, &mut transcribe, None, |_, _| {});

        let readings: Vec<&Value> = events.iter().filter(|e| kind_of(e) == "reading").collect();
        assert!(!readings.is_empty());
        assert!(readings.iter().all(|r| r["text"] != "old reading, not carried over"));
        // Answers arrive 1.5 s after the sound they are about.
        for r in &readings {
            let lag = r["t"].as_f64().unwrap() - r["end"].as_f64().unwrap();
            assert!((lag - 1.5).abs() < 1e-6);
        }
        // With 1.5 s per answer, looks are at least 1.5 s apart.
        for pair in readings.windows(2) {
            assert!(pair[1]["end"].as_f64().unwrap() - pair[0]["end"].as_f64().unwrap() >= 1.5 - 1e-6);
        }
        // Nothing is sent before the speech starts.
        assert!(readings[0]["end"].as_f64().unwrap() > 3.0);
        // Everything is in time order, and the slide and nudge were carried over.
        let times: Vec<f64> = events.iter().map(time_of).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
        assert_eq!(events.iter().filter(|e| kind_of(e) == "slide").count(), 1);
        assert_eq!(events.iter().filter(|e| kind_of(e) == "move").count(), 1);
    }

    #[test]
    fn replay_stays_quiet_while_paused_and_uses_hints() {
        let samples = tone(10.0, 0.1);
        let original = vec![
            json!({"t": 0.0, "kind": "slide", "slide": 1, "notes": "a b c"}),
            json!({"t": 0.1, "kind": "hint", "text": "recorded hint"}),
            json!({"t": 4.0, "kind": "pause"}),
            json!({"t": 8.0, "kind": "resume"}),
        ];
        let mut hints: Vec<(String, f64)> = Vec::new();
        let mut transcribe = |_wav: &[u8], hint: &str| -> Result<String, String> {
            hints.push((hint.to_string(), 0.0));
            Ok("something".to_string())
        };
        let options = Options { fixed_ms: Some(0.0), hint: HintMode::AsRecorded, ..Options::default() };
        let events = replay(&samples, WHISPER_RATE, &original, &options, &mut transcribe, None, |_, _| {});
        let ends: Vec<f64> = events.iter().filter(|e| kind_of(e) == "reading").map(|r| r["end"].as_f64().unwrap()).collect();
        assert!(ends.iter().all(|e| *e < 4.0 || *e >= 8.9), "{ends:?}");
        assert!(ends.iter().any(|e| *e >= 8.9), "listens again after resuming");
        assert!(hints.iter().all(|(h, _)| h == "recorded hint"));

        // Live hints come from the matcher (here a stand-in), after each reading.
        let mut told = Vec::new();
        let mut link = |event: &Value| -> Option<String> {
            told.push(kind_of(event).to_string());
            if kind_of(event) == "reading" { Some(format!("hint after {}", event["seq"])) } else { None }
        };
        let mut seen_hints = Vec::new();
        let mut transcribe = |_wav: &[u8], hint: &str| -> Result<String, String> {
            seen_hints.push(hint.to_string());
            Ok("something".to_string())
        };
        let options = Options { fixed_ms: Some(0.0), hint: HintMode::Live, ..Options::default() };
        replay(&samples, WHISPER_RATE, &original, &options, &mut transcribe, Some(&mut link as &mut FollowLink), |_, _| {});
        assert_eq!(seen_hints[0], "");
        assert_eq!(seen_hints[1], "hint after 1");
        assert!(told.contains(&"slide".to_string()) && told.contains(&"pause".to_string()));
        assert!(!told.contains(&"hint".to_string()));
    }

    #[test]
    fn reference_offsets_times_and_skips_silence() {
        let mut samples = tone(25.0, 0.2);
        samples.extend(silence(25.0));
        samples.extend(tone(10.0, 0.2));
        let mut prompts = Vec::new();
        let mut transcribe = |_wav: &[u8], prompt: &str| -> Result<Vec<TimedWord>, String> {
            prompts.push(prompt.to_string());
            Ok(vec![TimedWord { word: format!("w{}", prompts.len()), start: 1.0, end: 1.5 }])
        };
        let words = reference(&samples, &mut transcribe, |_, _| {}).unwrap();
        // The silent middle piece is not sent.
        assert_eq!(prompts.len(), 2, "{words:?}");
        assert_eq!(words[0].start, 1.0);
        assert!(words[1].start > 40.0, "{words:?}");
        assert_eq!(prompts[1], "w1");
    }

    #[test]
    fn timed_words_are_read_from_whisper_answers() {
        let answer = json!({"segments": [
            {"text": " Good morning", "start": 0.0, "end": 1.0, "words": [
                {"word": " Good", "start": 0.1, "end": 0.3}, {"word": ",", "start": 0.3, "end": 0.3},
                {"word": " morning", "start": 0.3, "end": 0.8}]},
            {"text": " [BLANK_AUDIO] two words", "start": 2.0, "end": 3.0},
            // Pieces of one word: only a piece starting with a space starts a new word.
            {"text": "house keeping, Dr. Priya", "start": 4.0, "end": 6.0, "words": [
                {"word": "house", "start": 4.0, "end": 4.4}, {"word": "keeping", "start": 4.4, "end": 4.9},
                {"word": ",", "start": 4.9, "end": 4.9}, {"word": " Dr", "start": 5.0, "end": 5.2},
                {"word": ".", "start": 5.2, "end": 5.2}, {"word": " Pri", "start": 5.3, "end": 5.6},
                {"word": "ya", "start": 5.6, "end": 5.9}]}
        ]});
        let words = voice::timed_words(&answer);
        let text: Vec<&str> = words.iter().map(|w| w.word.as_str()).collect();
        assert_eq!(text, vec!["Good", "morning", "two", "words", "housekeeping", "Dr", "Priya"]);
        assert_eq!(words[2].start, 2.0);
        assert_eq!(words[3].end, 3.0);
        assert_eq!((words[4].start, words[4].end), (4.0, 4.9));
        assert_eq!((words[6].start, words[6].end), (5.3, 5.9));
    }
}
