// voice.rs
//
// Turns the microphone into text for voice follow.
//
// How it works:
//   1. audio.rs gives us the tidied-up microphone sound as it arrives.
//   2. We shrink it to 16,000 samples a second (what Whisper wants) and keep
//      the last few seconds.
//   3. About once a second, if someone has been speaking, we send those last
//      seconds to the Whisper "helper" (whisper-server, from whisper.cpp)
//      running on this laptop, and it sends back the words.
//   4. The words go to the teleprompter page ("voice-text"), which works out
//      where they are in the notes (follow.ts).
//
// The helper is a separate program. We start it ourselves if it is not
// already running, and stop it when we are done. The files it needs go in a
// folder called "whisper" inside the app's settings folder: the helper
// program itself and a Whisper model file (ggml-....bin).
//
// Like network.rs and audio.rs, this file does not use Tauri. The rest of the
// app gives it "hooks", which also lets it be tested on its own.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::audio;

// What Whisper wants.
pub const WHISPER_RATE: u32 = 16_000;
// How much of the most recent speech is sent each time.
const WINDOW_SECONDS: f32 = 8.0;
// Do not send less than this much sound.
const MIN_SECONDS: f32 = 1.0;
// A 20 millisecond slice counts as speech if it is this much louder than the
// room's background level (which is learned as the app listens), but never
// quieter than MIN_SPEECH_DB or needing to be louder than MAX_SPEECH_DB.
const NOISE_MARGIN_DB: f32 = 10.0;
const MIN_SPEECH_DB: f32 = -50.0;
const MAX_SPEECH_DB: f32 = -30.0;
// The level used before anything has been learned, and by the tests.
pub const SPEECH_DB: f32 = -42.0;
// How many characters of notes are sent as a hint, at most.
const HINT_CHARS: usize = 1200;
const FRAME: usize = (WHISPER_RATE as usize) / 50;
// Need at least this much speech in the window, and some in the newest part.
const MIN_SPEECH_SECONDS: f32 = 0.5;
const NEWEST_SECONDS: f32 = 1.5;
// How long to wait for the helper to answer one request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
// How long to wait for the helper to start (loading a model takes a while).
const START_TIMEOUT: Duration = Duration::from_secs(180);

// ---------------------------------------------------------------------
// What the rest of the app gives us, and what we are told to do
// ---------------------------------------------------------------------

#[derive(Clone)]
pub struct Hooks {
    // Tells the app something: (event name, JSON text).
    pub event: Arc<dyn Fn(&str, &str) + Send + Sync>,
    // Starts listening to the microphone: (device id, automatic gain, manual gain in dB).
    pub start_audio: Arc<dyn Fn(String, bool, f32) + Send + Sync>,
    pub stop_audio: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub enabled: bool,
    pub device: String,
    pub auto_gain: bool,
    pub gain_db: f32,
    pub folder: PathBuf, // where the helper and the model are
    pub model: String,   // the model's file name, or "" to choose one
    pub port: u16,
    pub threads: u32,
    pub language: String,
    // How often to send (milliseconds). Only changed by tests.
    pub interval_ms: u64,
}

static GENERATION: AtomicU64 = AtomicU64::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);
static STATUS: Mutex<String> = Mutex::new(String::new());
static FEED: Mutex<Option<Sender<(Vec<f32>, u32)>>> = Mutex::new(None);
static HELPER: Mutex<Option<Child>> = Mutex::new(None);
// The words around the speaker's place in the notes, offered to Whisper as a
// hint about what is likely to be said. Empty means no hint.
static HINT: Mutex<String> = Mutex::new(String::new());

pub fn set_hint(text: &str) {
    let tidy = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = tidy.chars().take(HINT_CHARS).collect();
    *lock(&HINT) = cut.clone();
    let changed = match lock(&RECORDING).as_mut() {
        Some(r) if r.last_hint != cut => {
            r.last_hint = cut.clone();
            true
        }
        _ => false,
    };
    if changed {
        record_event(serde_json::json!({ "kind": "hint", "text": cut }));
    }
}

fn current_hint() -> String {
    lock(&HINT).clone()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn json_string(text: &str) -> String {
    serde_json::Value::String(text.to_string()).to_string()
}

fn round1(value: f32) -> f64 {
    ((value as f64) * 10.0).round() / 10.0
}

pub fn set_paused(paused: bool) {
    PAUSED.store(paused, Ordering::SeqCst);
}

pub fn is_paused() -> bool {
    PAUSED.load(Ordering::SeqCst)
}

pub fn status_json() -> String {
    let status = lock(&STATUS).clone();
    if status.is_empty() {
        "{\"state\":\"off\",\"detail\":\"\"}".to_string()
    } else {
        status
    }
}

fn set_status(hooks: &Hooks, state: &str, detail: &str) {
    let json = format!(
        "{{\"state\":{},\"detail\":{}}}",
        json_string(state),
        json_string(detail)
    );
    *lock(&STATUS) = json.clone();
    (hooks.event)("voice-status", &json);
}

// Gives the pipeline some sound. audio.rs calls this on the audio thread.
pub fn feed(samples: &[f32], rate: u32) {
    {
        let mut fed = lock(&FED);
        *fed += samples.len() as f64 / rate.max(1) as f64;
    }
    if let Some(sender) = lock(&FEED).as_ref() {
        let _ = sender.send((samples.to_vec(), rate));
    }
    if let Some(recording) = lock(&RECORDING).as_ref() {
        let _ = recording.audio.send((samples.to_vec(), rate));
    }
}

// ---------------------------------------------------------------------
// Recording a session, to replay and tune with later (see replay.rs)
// ---------------------------------------------------------------------
//
// A recording is a folder holding:
//   audio.wav     what Whisper hears: 16 kHz, one channel, after the gain.
//   events.jsonl  one line per thing that happened, each with "t", the
//                 time in seconds into audio.wav: the slides and their notes,
//                 every reading and what the matcher made of it, the
//                 operator's nudges, pauses, and the hints sent to Whisper.
//
// Times come from counting the sound itself, not the clock, so they line up
// with audio.wav exactly, even while Whisper is busy and sound is queuing.

// Seconds of sound given to feed() since the app started.
static FED: Mutex<f64> = Mutex::new(0.0);
static RECORDING: Mutex<Option<Recording>> = Mutex::new(None);
// Stop by itself after this long (about 330 MB of sound).
pub const MAX_RECORDING_SECONDS: f64 = 3.0 * 3600.0;

struct Recording {
    folder: PathBuf,
    base: f64, // FED when the recording started
    audio: Sender<(Vec<f32>, u32)>,
    events: std::io::BufWriter<std::fs::File>,
    last_hint: String,
    written: Arc<Mutex<f64>>, // seconds of sound written so far
}

fn fed_seconds() -> f64 {
    *lock(&FED)
}

// Writes 16 kHz 16-bit sound to a .wav file as it arrives. The sizes in the
// header are filled in every few seconds, so even if the app is closed
// suddenly the file plays up to about that point.
pub struct WavWriter {
    file: std::io::BufWriter<std::fs::File>,
    samples: u64,
    since_patch: u64,
}

impl WavWriter {
    pub fn create(path: &Path) -> std::io::Result<WavWriter> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        file.write_all(&wav_bytes(&[]))?;
        Ok(WavWriter { file, samples: 0, since_patch: 0 })
    }

    pub fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            bytes.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
        self.file.write_all(&bytes)?;
        self.samples += samples.len() as u64;
        self.since_patch += samples.len() as u64;
        if self.since_patch >= 5 * WHISPER_RATE as u64 {
            self.patch()?;
        }
        Ok(())
    }

    pub fn seconds(&self) -> f64 {
        self.samples as f64 / WHISPER_RATE as f64
    }

    fn patch(&mut self) -> std::io::Result<()> {
        use std::io::{Seek, SeekFrom};
        self.since_patch = 0;
        let data = (self.samples * 2).min(u32::MAX as u64 - 36) as u32;
        self.file.flush()?;
        let file = self.file.get_mut();
        file.seek(SeekFrom::Start(4))?;
        file.write_all(&(36 + data).to_le_bytes())?;
        file.seek(SeekFrom::Start(40))?;
        file.write_all(&data.to_le_bytes())?;
        file.seek(SeekFrom::End(0))?;
        Ok(())
    }

    pub fn finish(mut self) -> std::io::Result<()> {
        self.patch()?;
        self.file.flush()
    }
}

pub fn is_recording() -> bool {
    lock(&RECORDING).is_some()
}

// What the settings window shows: whether it is recording, where, and for how long.
pub fn recording_json() -> serde_json::Value {
    match lock(&RECORDING).as_ref() {
        Some(r) => serde_json::json!({
            "on": true,
            "folder": r.folder.display().to_string(),
            "seconds": round1(*lock(&r.written) as f32),
            "full": *lock(&r.written) >= MAX_RECORDING_SECONDS,
        }),
        None => serde_json::json!({ "on": false }),
    }
}

// Starts recording into a new folder `name` inside `root`. `info` goes in
// the first line of events.jsonl (the model, the settings, the app version).
pub fn start_recording(root: &Path, name: &str, info: serde_json::Value) -> Result<PathBuf, String> {
    let mut slot = lock(&RECORDING);
    if let Some(r) = slot.as_ref() {
        return Err(format!("Already recording into {}", r.folder.display()));
    }
    let state = serde_json::from_str::<serde_json::Value>(&status_json())
        .ok()
        .and_then(|v| v.get("state").and_then(|s| s.as_str()).map(|s| s.to_string()))
        .unwrap_or_default();
    if state != "listening" && state != "paused" {
        return Err("Voice follow needs to be on and listening first. The recording is what voice follow hears.".to_string());
    }
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '-' })
        .take(60)
        .collect();
    let safe = if safe.trim().is_empty() { "session".to_string() } else { safe.trim().to_string() };
    let mut folder = root.join(&safe);
    let mut n = 2;
    while folder.exists() {
        folder = root.join(format!("{safe} ({n})"));
        n += 1;
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not make {}: {e}", folder.display()))?;
    let mut wav = WavWriter::create(&folder.join("audio.wav")).map_err(|e| format!("Could not make audio.wav: {e}"))?;
    let events_file = std::fs::File::create(folder.join("events.jsonl")).map_err(|e| format!("Could not make events.jsonl: {e}"))?;

    let (sender, receiver) = channel::<(Vec<f32>, u32)>();
    let written = Arc::new(Mutex::new(0.0f64));
    let written_by_writer = written.clone();
    thread::spawn(move || {
        let mut resampler: Option<(u32, Resampler)> = None;
        let mut out = Vec::new();
        // Ends when the recording is stopped (the sender is dropped).
        while let Ok((samples, rate)) = receiver.recv() {
            if wav.seconds() >= MAX_RECORDING_SECONDS {
                continue;
            }
            if resampler.as_ref().map(|(r, _)| *r) != Some(rate) {
                resampler = Some((rate, Resampler::new(rate, WHISPER_RATE)));
            }
            if let Some((_, resampler)) = resampler.as_mut() {
                out.clear();
                resampler.process(&samples, &mut out);
                if wav.write(&out).is_err() {
                    break;
                }
                *lock(&written_by_writer) = wav.seconds();
            }
        }
        let _ = wav.finish();
    });

    let mut recording = Recording {
        folder: folder.clone(),
        base: fed_seconds(),
        audio: sender,
        events: std::io::BufWriter::new(events_file),
        last_hint: String::new(),
        written,
    };
    let mut first = serde_json::json!({ "t": 0.0, "kind": "start", "format": 1 });
    if let (Some(first), serde_json::Value::Object(extra)) = (first.as_object_mut(), info) {
        for (key, value) in extra {
            first.entry(key).or_insert(value);
        }
    }
    write_event(&mut recording, first);
    let hint = current_hint();
    if !hint.is_empty() {
        recording.last_hint = hint.clone();
        let t = fed_seconds() - recording.base;
        write_event(&mut recording, serde_json::json!({ "t": t, "kind": "hint", "text": hint }));
    }
    *slot = Some(recording);
    Ok(folder)
}

// Stops recording. Returns the folder it went into.
pub fn stop_recording() -> Option<PathBuf> {
    let recording = lock(&RECORDING).take()?;
    let Recording { folder, mut events, .. } = recording;
    let _ = events.flush();
    // Dropping the sound sender ends the writer thread, which finishes the file.
    Some(folder)
}

fn write_event(recording: &mut Recording, value: serde_json::Value) {
    let _ = writeln!(recording.events, "{value}");
    let _ = recording.events.flush();
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

// Adds a line to events.jsonl, stamped with the time into the recording.
// `event` must be a JSON object; anything else is ignored.
pub fn record_event(event: serde_json::Value) {
    let now = fed_seconds();
    if let Some(recording) = lock(&RECORDING).as_mut() {
        if let serde_json::Value::Object(mut map) = event {
            map.insert("t".to_string(), serde_json::json!(round3((now - recording.base).max(0.0))));
            write_event(recording, serde_json::Value::Object(map));
        }
    }
}

// A reading: "end" is when the sound sent to Whisper ended, "t" is when the
// answer came back (later, by however long Whisper took).
fn record_reading(reading: &serde_json::Value, window_end: f64) {
    let base = match lock(&RECORDING).as_ref() {
        Some(r) => r.base,
        None => return,
    };
    let mut event = reading.clone();
    if let Some(map) = event.as_object_mut() {
        map.insert("kind".to_string(), serde_json::json!("reading"));
        map.insert("end".to_string(), serde_json::json!(round3((window_end - base).max(0.0))));
    }
    record_event(event);
}

// Stops the helper program, if we started it. Called when the app closes.
pub fn shutdown() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    stop_recording();
    kill_helper();
}

fn kill_helper() {
    if let Some(mut child) = lock(&HELPER).take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

// ---------------------------------------------------------------------
// Sound: shrinking to 16 kHz, and what counts as speech
// ---------------------------------------------------------------------

// Changes the sample rate as the sound arrives, by averaging each stretch of
// input that makes up one output sample (which also stops high sounds from
// folding down into the speech range).
pub struct Resampler {
    ratio: f64, // input samples for every output sample
    base: u64,  // how many input samples have been dropped from `pending`
    next: u64,  // the next output sample to make
    pending: Vec<f32>,
}

impl Resampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Resampler {
        Resampler {
            ratio: in_rate.max(1) as f64 / out_rate.max(1) as f64,
            base: 0,
            next: 0,
            pending: Vec::new(),
        }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.pending.extend_from_slice(input);
        loop {
            let start = self.next as f64 * self.ratio;
            let end = (self.next + 1) as f64 * self.ratio;
            if end.ceil() as u64 > self.base + self.pending.len() as u64 {
                break;
            }
            // Add up the samples between start and end, the ends only partly.
            let first = start.floor() as u64;
            let last = end.ceil() as u64; // exclusive
            let mut sum = 0.0f64;
            for index in first..last {
                let left = (index as f64).max(start);
                let right = ((index + 1) as f64).min(end);
                let weight = (right - left).max(0.0);
                sum += self.pending[(index - self.base) as usize] as f64 * weight;
            }
            out.push((sum / self.ratio) as f32);
            self.next += 1;
        }
        // Forget input that is no longer needed.
        let needed_from = (self.next as f64 * self.ratio).floor() as u64;
        if needed_from > self.base {
            let drop = ((needed_from - self.base) as usize).min(self.pending.len());
            self.pending.drain(..drop);
            self.base += drop as u64;
        }
    }
}

// The last few seconds of sound.
pub struct Window {
    samples: VecDeque<f32>,
    capacity: usize,
}

impl Window {
    pub fn new(seconds: f32) -> Window {
        Window {
            samples: VecDeque::new(),
            capacity: (seconds * WHISPER_RATE as f32) as usize,
        }
    }

    pub fn push(&mut self, new: &[f32]) {
        self.samples.extend(new.iter().copied());
        while self.samples.len() > self.capacity {
            self.samples.pop_front();
        }
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.samples.iter().copied().collect()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }
}

// How loud one 20 ms slice of sound is, in dB.
pub fn frame_db(frame: &[f32]) -> f32 {
    let energy: f32 = frame.iter().map(|s| s * s).sum::<f32>() / frame.len().max(1) as f32;
    audio::to_db(energy.sqrt())
}

// Learns how loud the room is when nobody is speaking (air conditioning, a
// fan, voices through a wall), so that only sound clearly above that counts
// as speech. It follows the quietest recent sound: it drops quickly when
// things go quiet and creeps up slowly (about a minute) when they get louder,
// so a long speech does not teach it that the speaker is "background".
pub struct NoiseFloor {
    db: f32,
    primed: bool,
}

impl NoiseFloor {
    pub fn new() -> NoiseFloor {
        NoiseFloor { db: -60.0, primed: false }
    }

    pub fn update(&mut self, level_db: f32) {
        if !self.primed {
            self.db = level_db;
            self.primed = true;
            return;
        }
        let step = if level_db < self.db { 0.1 } else { 0.0004 };
        self.db += (level_db - self.db) * step;
    }

    // The background level, in dB.
    pub fn db(&self) -> f32 {
        if self.primed { self.db.clamp(-80.0, -35.0) } else { SPEECH_DB - NOISE_MARGIN_DB }
    }

    // Sound louder than this counts as speech.
    pub fn threshold_db(&self) -> f32 {
        (self.db() + NOISE_MARGIN_DB).clamp(MIN_SPEECH_DB, MAX_SPEECH_DB)
    }
}

// How many 20 ms slices of this sound are louder than the limit (in dB).
pub fn speech_frames(samples: &[f32], limit_db: f32) -> usize {
    samples.chunks_exact(FRAME).filter(|frame| frame_db(frame) > limit_db).count()
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Send,
    TooShort, // not enough sound collected yet
    Silent,   // nobody has been speaking
    Nothing,  // there was speech, but not recently, so nothing new to hear
}

impl Decision {
    pub fn word(&self) -> &'static str {
        match self {
            Decision::Send => "send",
            Decision::TooShort => "short",
            Decision::Silent => "silent",
            Decision::Nothing => "stale",
        }
    }
}

// How much of a window is speech, in seconds (for the diagnostics log).
pub struct Stats {
    pub window: f32,
    pub speech: f32,
    pub newest: f32,
}

pub fn stats(window: &[f32], limit_db: f32) -> Stats {
    let per_second = 1000.0 / 20.0;
    let newest_len = ((NEWEST_SECONDS * WHISPER_RATE as f32) as usize).min(window.len());
    Stats {
        window: window.len() as f32 / WHISPER_RATE as f32,
        speech: speech_frames(window, limit_db) as f32 / per_second,
        newest: speech_frames(&window[window.len() - newest_len..], limit_db) as f32 / per_second,
    }
}

// Is it worth asking Whisper about this sound?
pub fn decide(window: &[f32], limit_db: f32) -> Decision {
    if (window.len() as f32) < MIN_SECONDS * WHISPER_RATE as f32 {
        return Decision::TooShort;
    }
    let per_second = 1000.0 / 20.0;
    if (speech_frames(window, limit_db) as f32) < MIN_SPEECH_SECONDS * per_second {
        return Decision::Silent;
    }
    let newest = ((NEWEST_SECONDS * WHISPER_RATE as f32) as usize).min(window.len());
    if speech_frames(&window[window.len() - newest..], limit_db) == 0 {
        return Decision::Nothing;
    }
    Decision::Send
}

// ---------------------------------------------------------------------
// The listener: everything between the sound arriving and asking Whisper.
// The live loop and the replay tool (replay.rs) both use this, so a replay
// makes exactly the same choices about what to send as the app does.
// ---------------------------------------------------------------------

pub struct Listener {
    resampler: Option<(u32, Resampler)>,
    window: Window,
    floor: NoiseFloor,
    scratch: Vec<f32>,
    // Readings not sent since the last one that was, and why (for the log).
    pub skipped_silent: u32,
    pub skipped_stale: u32,
    // How much sound has been taken in, in seconds.
    pub taken_seconds: f64,
}

// What the listener makes of the sound so far, once a second.
pub struct Check {
    pub decision: Decision,
    pub snapshot: Vec<f32>,
    pub seen: Stats,
    pub floor_db: f32,
    pub threshold_db: f32,
}

impl Listener {
    pub fn new() -> Listener {
        Listener {
            resampler: None,
            window: Window::new(WINDOW_SECONDS),
            floor: NoiseFloor::new(),
            scratch: Vec::new(),
            skipped_silent: 0,
            skipped_stale: 0,
            taken_seconds: 0.0,
        }
    }

    pub fn take_in(&mut self, samples: &[f32], rate: u32) {
        if self.resampler.as_ref().map(|(r, _)| *r) != Some(rate) {
            self.resampler = Some((rate, Resampler::new(rate, WHISPER_RATE)));
        }
        self.taken_seconds += samples.len() as f64 / rate.max(1) as f64;
        if let Some((_, resampler)) = self.resampler.as_mut() {
            self.scratch.clear();
            resampler.process(samples, &mut self.scratch);
            for frame in self.scratch.chunks_exact(FRAME) {
                self.floor.update(frame_db(frame));
            }
            self.window.push(&self.scratch);
        }
    }

    // Paused: forget what was heard, so nothing old is sent on resuming.
    pub fn clear(&mut self) {
        self.window.clear();
    }

    pub fn check(&mut self) -> Check {
        let snapshot = self.window.snapshot();
        let threshold_db = self.floor.threshold_db();
        let decision = decide(&snapshot, threshold_db);
        let seen = stats(&snapshot, threshold_db);
        match decision {
            Decision::Silent => self.skipped_silent += 1,
            Decision::Nothing => self.skipped_stale += 1,
            _ => {}
        }
        Check { decision, snapshot, seen, floor_db: self.floor.db(), threshold_db }
    }

    // The detector's view, sent to the log once a second.
    pub fn detector_json(check: &Check) -> String {
        serde_json::json!({
            "decision": check.decision.word(),
            "floor": round1(check.floor_db),
            "threshold": round1(check.threshold_db),
            "window": round1(check.seen.window),
            "speech": round1(check.seen.speech),
            "newest": round1(check.seen.newest),
        })
        .to_string()
    }

    // One reading, the way the page and the recordings expect it. Resets the
    // skipped counts, which were only about the time since the last reading.
    pub fn reading_json(&mut self, check: &Check, seq: u64, text: &str, ms: u64, hinted: bool, echo: bool) -> serde_json::Value {
        let value = serde_json::json!({
            "seq": seq,
            "text": text,
            "ms": ms,
            "window": round1(check.seen.window),
            "speech": round1(check.seen.speech),
            "newest": round1(check.seen.newest),
            "floor": round1(check.floor_db),
            "threshold": round1(check.threshold_db),
            "hinted": hinted,
            "skippedSilent": self.skipped_silent,
            "skippedStale": self.skipped_stale,
            "ignored": if echo { "looks like the hint read back, not speech" } else { "" },
        });
        self.skipped_silent = 0;
        self.skipped_stale = 0;
        value
    }
}

pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // size of the format part
    wav.extend_from_slice(&1u16.to_le_bytes()); // plain PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // one channel
    wav.extend_from_slice(&WHISPER_RATE.to_le_bytes());
    wav.extend_from_slice(&(WHISPER_RATE * 2).to_le_bytes()); // bytes per second
    wav.extend_from_slice(&2u16.to_le_bytes()); // bytes per sample
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        wav.extend_from_slice(&value.to_le_bytes());
    }
    wav
}

// ---------------------------------------------------------------------
// Talking to the helper (a small web server on this laptop)
// ---------------------------------------------------------------------

fn build_request(port: u16, wav: &[u8], boundary: &str, prompt: &str) -> Vec<u8> {
    build_request_as(port, wav, boundary, prompt, "json")
}

fn build_request_as(port: u16, wav: &[u8], boundary: &str, prompt: &str, format: &str) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::with_capacity(wav.len() + 512);
    let mut field = |name: &str, value: &str| {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
        );
    };
    field("temperature", "0.0");
    field("response_format", format);
    if !prompt.trim().is_empty() {
        // Whisper treats this as what was said just before, which makes it
        // more likely to spell names and jargon the way the notes do.
        field("prompt", prompt.trim());
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let mut request = format!(
        "POST /inference HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    request.extend_from_slice(&body);
    request
}

// Undoes "chunked" transfer encoding (a way of sending a reply in pieces).
fn unchunk(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let line_end = data[at..].windows(2).position(|w| w == b"\r\n")? + at;
        let size_text = std::str::from_utf8(&data[at..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        at = line_end + 2;
        if size == 0 {
            return Some(out);
        }
        if at + size > data.len() {
            return None;
        }
        out.extend_from_slice(&data[at..at + size]);
        at += size + 2;
    }
}

// Reads a whole reply and returns the status number and the body.
fn read_reply(stream: &mut TcpStream) -> Result<(u16, Vec<u8>), String> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&chunk[..n]);
                if data.len() > 4 * 1024 * 1024 {
                    return Err("The speech helper sent too much".to_string());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                return Err("The speech helper took too long to answer".to_string());
            }
            Err(e) => return Err(format!("Lost the speech helper: {e}")),
        }
    }
    let split = data
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("The speech helper sent something unexpected")?;
    let head = String::from_utf8_lossy(&data[..split]).to_string();
    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("The speech helper sent something unexpected")?;
    let raw = &data[split + 4..];
    let chunked = head
        .lines()
        .any(|line| line.to_ascii_lowercase().starts_with("transfer-encoding:") && line.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        unchunk(raw).ok_or("The speech helper sent something unexpected")?
    } else {
        raw.to_vec()
    };
    Ok((status, body))
}

fn ask_helper(port: u16, request: &[u8], timeout: Duration) -> Result<serde_json::Value, String> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
        .map_err(|e| format!("Could not reach the speech helper: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream
        .write_all(request)
        .map_err(|e| format!("Could not send sound to the speech helper: {e}"))?;
    let (status, body) = read_reply(&mut stream)?;
    if status != 200 {
        return Err(format!("The speech helper answered with an error ({status})"));
    }
    serde_json::from_slice(&body).map_err(|_| "The speech helper's answer was not understood".to_string())
}

// Sends the sound and returns the words the helper heard.
pub fn transcribe(port: u16, wav: &[u8], boundary: &str, prompt: &str) -> Result<String, String> {
    let value = ask_helper(port, &build_request(port, wav, boundary, prompt), REQUEST_TIMEOUT)?;
    Ok(clean_text(value.get("text").and_then(|t| t.as_str()).unwrap_or("")))
}

// One word and when it was said, in seconds from the start of the sound sent.
#[derive(Clone, Debug, PartialEq)]
pub struct TimedWord {
    pub word: String,
    pub start: f64,
    pub end: f64,
}

// Like transcribe, but also says when each word was said. Used to make the
// reference for a recording (what was really said, and when), so it can take
// longer: it is given a long stretch of sound at once, not a live window.
pub fn transcribe_timed(port: u16, wav: &[u8], boundary: &str, prompt: &str) -> Result<Vec<TimedWord>, String> {
    let request = build_request_as(port, wav, boundary, prompt, "verbose_json");
    let value = ask_helper(port, &request, Duration::from_secs(300))?;
    Ok(timed_words(&value))
}

// Reads the words and their times out of a "verbose_json" answer. Segments
// without word times share out their time between their words.
pub fn timed_words(value: &serde_json::Value) -> Vec<TimedWord> {
    let number = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_f64());
    let mut out: Vec<TimedWord> = Vec::new();
    for segment in value.get("segments").and_then(|s| s.as_array()).into_iter().flatten() {
        let words: Vec<&serde_json::Value> = segment
            .get("words")
            .and_then(|w| w.as_array())
            .map(|w| w.iter().collect())
            .unwrap_or_default();
        if !words.is_empty() {
            // Whisper's "words" are really pieces: a new word starts with a
            // space, and a piece without one ("keeping" after " house", or
            // "." after "notes") belongs to the word before.
            let mut first_in_segment = true;
            for w in words {
                let raw = w.get("word").and_then(|x| x.as_str()).unwrap_or("");
                let text = clean_text(raw);
                if text.is_empty() {
                    continue;
                }
                let start = number(w.get("start")).unwrap_or(0.0);
                let end = number(w.get("end")).unwrap_or(start).max(start);
                let joins = !first_in_segment && !raw.starts_with(char::is_whitespace);
                first_in_segment = false;
                match out.last_mut() {
                    Some(last) if joins => {
                        last.word.push_str(&text);
                        last.end = last.end.max(end);
                    }
                    _ => out.push(TimedWord { word: text, start, end }),
                }
            }
        } else {
            let text = clean_text(segment.get("text").and_then(|x| x.as_str()).unwrap_or(""));
            let parts: Vec<&str> = text.split_whitespace().collect();
            let start = number(segment.get("start")).unwrap_or(0.0);
            let end = number(segment.get("end")).unwrap_or(start).max(start);
            let step = (end - start) / parts.len().max(1) as f64;
            for (i, part) in parts.iter().enumerate() {
                out.push(TimedWord {
                    word: part.to_string(),
                    start: start + step * i as f64,
                    end: start + step * (i + 1) as f64,
                });
            }
        }
    }
    out
}

fn plain_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '\u{2019}')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('\u{2019}', "'"))
        .collect()
}

// When Whisper is given the notes as a hint and hears only noise, it can read
// the hint back as if it had been said. That is spotted by two things at once:
// the reading is a long unbroken run of the hint's own words, and there was
// far too little speech in the sound for that many words to have been spoken.
pub fn looks_like_hint(text: &str, hint: &str, speech_seconds: f32) -> bool {
    let heard = plain_words(text);
    let prompt = plain_words(hint);
    if heard.len() < 6 || prompt.is_empty() {
        return false;
    }
    // People speak at 2 to 3 words a second; allow plenty of room.
    if (heard.len() as f32) <= speech_seconds * 4.5 + 2.0 {
        return false;
    }
    // The longest unbroken run of the heard words found in the hint.
    let mut best = 0;
    let mut row = vec![0usize; prompt.len() + 1];
    for h in &heard {
        let mut next = vec![0usize; prompt.len() + 1];
        for (j, p) in prompt.iter().enumerate() {
            if p == h {
                next[j + 1] = row[j] + 1;
                best = best.max(next[j + 1]);
            }
        }
        row = next;
    }
    best >= 6 && best + 2 >= heard.len()
}

// Whisper puts things like [BLANK_AUDIO] or (music) in its answers for sounds
// that are not words. Take those out, and tidy the spaces.
pub fn clean_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            '♪' | '♫' => {}
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let tidy = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if tidy.chars().any(|c| c.is_alphanumeric()) {
        tidy
    } else {
        String::new()
    }
}

// ---------------------------------------------------------------------
// The helper program
// ---------------------------------------------------------------------

pub struct Files {
    pub program: Option<PathBuf>,
    pub model: Option<PathBuf>,
}

fn look_in(folder: &Path, test: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    // The folder itself, and the folders directly inside it (a downloaded
    // zip often unpacks into one more folder).
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
            }
        }
    }
    for dir in folders {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && test(&path) {
                    found.push(path);
                }
            }
        }
    }
    found.sort();
    found
}

// Which model to prefer when there are several: good accuracy at a speed
// that keeps up. "small" first, then "base", then the rest.
fn model_rank(name: &str) -> u32 {
    let lower = name.to_lowercase();
    for (rank, word) in ["small", "base", "medium", "tiny", "large"].iter().enumerate() {
        if lower.contains(word) {
            return rank as u32;
        }
    }
    10
}

pub fn find_files(folder: &Path, wanted_model: &str) -> Files {
    let program = look_in(folder, &|path| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
        name == "whisper-server.exe" || name == "whisper-server" || name == "server.exe"
    })
    .into_iter()
    .next();

    let mut models = look_in(folder, &|path| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
        name.starts_with("ggml") && name.ends_with(".bin")
    });
    if !wanted_model.trim().is_empty() {
        let wanted = wanted_model.trim().to_lowercase();
        models.retain(|path| path.file_name().and_then(|n| n.to_str()).map(|n| n.to_lowercase()) == Some(wanted.clone()));
    }
    models.sort_by_key(|path| model_rank(path.file_name().and_then(|n| n.to_str()).unwrap_or("")));
    Files {
        program,
        model: models.into_iter().next(),
    }
}

fn port_is_open(port: u16) -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

fn start_helper(program: &Path, model: &Path, config: &Config) -> Result<(), String> {
    let child = spawn_helper(program, model, config.port, config.threads, &config.language, &[])?;
    *lock(&HELPER) = Some(child);
    Ok(())
}

// Starts a helper program. The replay tool uses this to run its own.
// `extra` is passed on to whisper-server as it is (the replay tool uses it to try settings).
pub fn spawn_helper(program: &Path, model: &Path, port: u16, threads: u32, language: &str, extra: &[String]) -> Result<Child, String> {
    let mut command = Command::new(program);
    command
        .arg("-m")
        .arg(model)
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .arg("-t")
        .arg(threads.to_string())
        .arg("-l")
        .arg(language)
        .args(extra)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = program.parent() {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        // Do not flash up a black console window.
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .spawn()
        .map_err(|e| format!("Could not start the speech helper: {e}"))
}

// Waits for a helper the replay tool started to answer on this port.
pub fn wait_for_port(port: u16, child: &mut Child) -> Result<(), String> {
    let started = Instant::now();
    loop {
        if port_is_open(port) {
            return Ok(());
        }
        if let Ok(Some(_)) = child.try_wait() {
            return Err("The speech helper stopped as soon as it started. Check that the model file is a Whisper ggml model.".to_string());
        }
        if started.elapsed() > START_TIMEOUT {
            return Err("The speech helper took too long to start.".to_string());
        }
        thread::sleep(Duration::from_millis(300));
    }
}

pub fn port_in_use(port: u16) -> bool {
    port_is_open(port)
}

// Waits for the helper to be ready for sound. It stops waiting if the helper
// quits, or if we are told to stop.
fn wait_until_ready(port: u16, alive: &dyn Fn() -> bool) -> Result<(), String> {
    let started = Instant::now();
    while alive() {
        if port_is_open(port) {
            return Ok(());
        }
        if let Some(child) = lock(&HELPER).as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                return Err("The speech helper stopped as soon as it started. Check that the model file is a Whisper ggml model.".to_string());
            }
        }
        if started.elapsed() > START_TIMEOUT {
            return Err("The speech helper took too long to start.".to_string());
        }
        thread::sleep(Duration::from_millis(300));
    }
    Err("stopped".to_string())
}

fn helper_has_quit() -> bool {
    match lock(&HELPER).as_mut() {
        Some(child) => matches!(child.try_wait(), Ok(Some(_))),
        None => false,
    }
}

// ---------------------------------------------------------------------
// The loop
// ---------------------------------------------------------------------

fn sleep_while_alive(alive: &dyn Fn() -> bool, milliseconds: u64) {
    let mut waited = 0;
    while waited < milliseconds && alive() {
        thread::sleep(Duration::from_millis(100));
        waited += 100;
    }
}

fn run(hooks: Hooks, generation: u64, config: Config) {
    let alive = || GENERATION.load(Ordering::SeqCst) == generation;

    // 1. The helper program and a model.
    let (program, model) = loop {
        if !alive() {
            return;
        }
        let files = find_files(&config.folder, &config.model);
        match (files.program, files.model) {
            (Some(program), Some(model)) => break (program, model),
            (program, model) => {
                // An already-running helper (started by hand) is fine too.
                if port_is_open(config.port) {
                    break (PathBuf::new(), PathBuf::new());
                }
                let mut missing = Vec::new();
                if program.is_none() {
                    missing.push("the helper program (whisper-server.exe)");
                }
                if model.is_none() {
                    missing.push("a model file (ggml-....bin)");
                }
                set_status(
                    &hooks,
                    "needsFiles",
                    &format!("Put {} in {}", missing.join(" and "), config.folder.display()),
                );
                sleep_while_alive(&alive, 2000);
            }
        }
    };

    // 2. Start the helper, unless one is already answering.
    if !program.as_os_str().is_empty() && !port_is_open(config.port) {
        set_status(&hooks, "loading", "Starting the speech helper and loading the model. This can take up to a minute.");
        if let Err(e) = start_helper(&program, &model, &config) {
            set_status(&hooks, "error", &e);
            return;
        }
    }
    if let Err(e) = wait_until_ready(config.port, &alive) {
        // Only tidy up if this is still the current pipeline. If settings
        // changed, whoever replaced it looks after the helper.
        if alive() {
            set_status(&hooks, "error", &e);
            kill_helper();
        }
        return;
    }

    // 3. Listen.
    let (sender, receiver) = channel::<(Vec<f32>, u32)>();
    *lock(&FEED) = Some(sender);
    audio::set_sink(Some(Arc::new(|samples, rate| feed(samples, rate))));
    (hooks.start_audio)(config.device.clone(), config.auto_gain, config.gain_db);
    set_status(&hooks, "listening", "");

    let mut listener = Listener::new();
    // The sound in this new channel starts now, so the listener's clock
    // starts at the recording clock (see Recording below).
    listener.taken_seconds = fed_seconds();
    let interval = Duration::from_millis(config.interval_ms.max(10));
    let mut last_send = Instant::now();
    let mut sequence: u64 = 0;
    let mut failures = 0;
    let mut was_paused = false;

    while alive() {
        // Wait briefly for sound, then take in everything else already
        // waiting. Asking Whisper takes a second or two and the microphone
        // keeps sending meanwhile: taking only one piece per pass would leave
        // the window stuck on old sound while the queue grows without end.
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok((samples, rate)) => listener.take_in(&samples, rate),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let mut disconnected = false;
        loop {
            match receiver.try_recv() {
                Ok((samples, rate)) => listener.take_in(&samples, rate),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if disconnected {
            break;
        }

        if is_paused() {
            if !was_paused {
                was_paused = true;
                set_status(&hooks, "paused", "");
            }
            listener.clear();
            last_send = Instant::now();
            continue;
        }
        if was_paused {
            was_paused = false;
            set_status(&hooks, "listening", "");
        }

        if last_send.elapsed() < interval {
            continue;
        }
        last_send = Instant::now();

        let check = listener.check();
        // A once-a-second view of what the detector is doing, for the log.
        (hooks.event)("voice-detector", &Listener::detector_json(&check));
        if check.decision != Decision::Send {
            continue;
        }
        sequence += 1;
        let window_end = listener.taken_seconds;
        let wav = wav_bytes(&check.snapshot);
        let hint = current_hint();
        let started = Instant::now();
        match transcribe(config.port, &wav, &format!("----oppt{sequence}"), &hint) {
            Ok(text) => {
                if failures > 0 {
                    failures = 0;
                    set_status(&hooks, "listening", "");
                }
                if !text.is_empty() {
                    let echo = !hint.is_empty() && looks_like_hint(&text, &hint, check.seen.speech);
                    let ms = started.elapsed().as_millis() as u64;
                    let reading = listener.reading_json(&check, sequence, &text, ms, !hint.is_empty(), echo);
                    record_reading(&reading, window_end);
                    (hooks.event)("voice-text", &reading.to_string());
                }
            }
            Err(e) => {
                failures += 1;
                if helper_has_quit() {
                    set_status(&hooks, "error", "The speech helper stopped. Turn voice follow off and on to restart it.");
                    break;
                }
                if failures >= 3 {
                    set_status(&hooks, "error", &e);
                }
            }
        }
    }

    // 4. Tidy up, but only if this is still the current pipeline (it ended by
    // itself, because of an error). If the settings changed, a newer pipeline
    // may already be using the microphone and the helper.
    if alive() {
        stop_listening(&hooks);
    }
}

fn stop_listening(hooks: &Hooks) {
    audio::set_sink(None);
    *lock(&FEED) = None;
    (hooks.stop_audio)();
}

// ---------------------------------------------------------------------
// Starting and stopping, as the settings change
// ---------------------------------------------------------------------

// Watches the settings. When voice follow is switched on or off, or anything
// it depends on changes, the old pipeline ends and the right new one starts.
pub fn start(hooks: Hooks, read_config: Arc<dyn Fn() -> Config + Send + Sync>) {
    thread::spawn(move || {
        let mut current: Option<Config> = None;
        loop {
            let config = read_config();
            if current.as_ref() != Some(&config) {
                let previous = current.replace(config.clone());

                // A change of gain is applied to the microphone at once and
                // needs no restart.
                let only_gain = previous.as_ref().map_or(false, |p| {
                    Config { auto_gain: config.auto_gain, gain_db: config.gain_db, ..p.clone() } == config
                });
                if only_gain {
                    audio::set_gain(config.auto_gain, config.gain_db);
                } else {
                    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
                    // The old pipeline notices and stops itself.
                    thread::sleep(Duration::from_millis(300));
                    // The helper takes a while to load its model, so it is only
                    // stopped if something about it changed (or voice follow is off).
                    let helper_changed = previous.as_ref().map_or(true, |p| {
                        p.folder != config.folder
                            || p.model != config.model
                            || p.port != config.port
                            || p.threads != config.threads
                            || p.language != config.language
                    });
                    if !config.enabled || helper_changed {
                        kill_helper();
                    }
                    if config.enabled {
                        let hooks = hooks.clone();
                        thread::spawn(move || run(hooks, generation, config));
                    } else {
                        stop_listening(&hooks);
                        set_status(&hooks, "off", "");
                    }
                }
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}

// What the settings window shows about the files the helper needs.
pub fn files_report(folder: &Path, wanted_model: &str) -> serde_json::Value {
    let files = find_files(folder, wanted_model);
    serde_json::json!({
        "folder": folder.display().to_string(),
        "program": files.program.map(|p| p.display().to_string()),
        "model": files.model.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()),
        "modelSizeMb": files.model.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len() / (1024 * 1024)),
    })
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    // The pipeline keeps its state in globals, so tests that use them take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn tone(rate: u32, seconds: f32, amplitude: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize)
            .map(|i| amplitude * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / rate as f32).sin())
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("oppt-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    // ----- sound -----

    #[test]
    fn resampling_keeps_length_and_loudness() {
        for (rate, expected_ratio) in [(48_000u32, 3.0f64), (44_100, 44_100.0 / 16_000.0), (16_000, 1.0), (8_000, 0.5)] {
            let input = tone(rate, 2.0, 0.5);
            let mut resampler = Resampler::new(rate, WHISPER_RATE);
            let mut out = Vec::new();
            resampler.process(&input, &mut out);
            let expected = input.len() as f64 / expected_ratio;
            assert!((out.len() as f64 - expected).abs() <= 2.0, "{rate}: {} vs {expected}", out.len());
            let level = rms(&out[100..out.len() - 100]);
            assert!((level - 0.3535).abs() < 0.03, "{rate}: loudness {level}");
        }
    }

    #[test]
    fn resampling_in_pieces_gives_the_same_sound() {
        let input = tone(48_000, 1.0, 0.4);
        let mut whole = Vec::new();
        Resampler::new(48_000, WHISPER_RATE).process(&input, &mut whole);

        let mut pieces = Vec::new();
        let mut resampler = Resampler::new(48_000, WHISPER_RATE);
        let mut at = 0;
        for size in [1usize, 7, 480, 1000, 333, 5, 9999].iter().cycle() {
            if at >= input.len() {
                break;
            }
            let end = (at + size).min(input.len());
            resampler.process(&input[at..end], &mut pieces);
            at = end;
        }
        assert_eq!(whole.len(), pieces.len());
        for (a, b) in whole.iter().zip(&pieces) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn high_sounds_do_not_fold_into_the_speech_range() {
        // A 20 kHz whistle is far above what Whisper needs. It should be mostly removed.
        let input: Vec<f32> = (0..48_000).map(|i| 0.5 * (2.0 * std::f32::consts::PI * 20_000.0 * i as f32 / 48_000.0).sin()).collect();
        let mut out = Vec::new();
        Resampler::new(48_000, WHISPER_RATE).process(&input, &mut out);
        assert!(rms(&out) < 0.12, "leaked through at {}", rms(&out));
    }

    #[test]
    fn the_window_keeps_only_the_latest_sound() {
        let mut window = Window::new(2.0);
        window.push(&vec![0.1; 16_000]);
        window.push(&vec![0.2; 32_000]);
        let snapshot = window.snapshot();
        assert_eq!(snapshot.len(), 32_000);
        assert!(snapshot.iter().all(|s| *s == 0.2));
        window.clear();
        assert!(window.snapshot().is_empty());
    }

    #[test]
    fn wav_file_is_well_formed() {
        let wav = wav_bytes(&[0.0, 0.5, -0.5, 1.5, -1.5]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1); // mono
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16); // bits
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 10);
        let samples: Vec<i16> = wav[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        assert_eq!(samples, vec![0, 16384, -16384, 32767, -32767]);
    }

    #[test]
    fn only_worthwhile_sound_is_sent() {
        let quiet = vec![0.0f32; 16_000 * 8];
        let speech = tone(16_000, 8.0, 0.1);
        assert_eq!(decide(&speech[..8_000], SPEECH_DB), Decision::TooShort);
        assert_eq!(decide(&quiet, SPEECH_DB), Decision::Silent);
        assert_eq!(decide(&speech, SPEECH_DB), Decision::Send);

        // Speech that ended a few seconds ago: nothing new to hear.
        let mut old = tone(16_000, 5.0, 0.1);
        old.extend(vec![0.0f32; 16_000 * 3]);
        assert_eq!(decide(&old, SPEECH_DB), Decision::Nothing);

        // Speech that has only just stopped still gets one last look.
        let mut just_stopped = tone(16_000, 7.0, 0.1);
        just_stopped.extend(vec![0.0f32; 16_000]);
        assert_eq!(decide(&just_stopped, SPEECH_DB), Decision::Send);

        // A tiny blip is not speech.
        let mut blip = vec![0.0f32; 16_000 * 8];
        for s in blip[100_000..100_000 + 1_600].iter_mut() {
            *s = 0.2;
        }
        assert_eq!(decide(&blip, SPEECH_DB), Decision::Silent);
    }

    // Feeds sound to the noise floor 20 ms at a time, like the real pipeline.
    fn learn(floor: &mut NoiseFloor, samples: &[f32]) {
        for frame in samples.chunks_exact(FRAME) {
            floor.update(frame_db(frame));
        }
    }

    // Steady hum: a quiet tone mixed with a little pseudo-random hiss.
    fn hum(seconds: f32, amplitude: f32) -> Vec<f32> {
        let mut seed = 12345u32;
        tone(16_000, seconds, amplitude)
            .into_iter()
            .map(|s| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                s + amplitude * 0.3 * ((seed >> 16) as f32 / 32768.0 - 1.0)
            })
            .collect()
    }

    #[test]
    fn the_noise_floor_learns_the_room_and_sets_the_speech_limit() {
        let mut floor = NoiseFloor::new();
        // Before anything is learned the old fixed limit is used.
        assert!((floor.threshold_db() - SPEECH_DB).abs() < 0.01);
        // A very quiet room: the limit does not go below its minimum.
        learn(&mut floor, &vec![0.0f32; 16_000 * 5]);
        assert!((floor.threshold_db() - MIN_SPEECH_DB).abs() < 0.01);
        // Air conditioning at about -48 dB: the limit moves up to sit above it.
        let mut floor = NoiseFloor::new();
        learn(&mut floor, &hum(10.0, 0.0057)); // about -48 dB RMS (a sine is 3 dB under its peak)
        assert!(floor.db() < -45.0 && floor.db() > -55.0, "floor {}", floor.db());
        assert!(floor.threshold_db() > -42.0 && floor.threshold_db() < -34.0, "limit {}", floor.threshold_db());
    }

    #[test]
    fn speech_does_not_teach_the_floor_that_speech_is_noise() {
        let mut floor = NoiseFloor::new();
        learn(&mut floor, &hum(5.0, 0.0057));
        let quiet = floor.db();
        // Two minutes of someone talking: loud bursts with short gaps of hum.
        for _ in 0..60 {
            learn(&mut floor, &tone(16_000, 1.6, 0.1));
            learn(&mut floor, &hum(0.4, 0.0057));
        }
        assert!(floor.db() < quiet + 6.0, "floor rose from {} to {}", quiet, floor.db());
        // Even with no gaps at all for 30 seconds it stays well below the speech.
        let mut floor = NoiseFloor::new();
        learn(&mut floor, &hum(5.0, 0.0057));
        learn(&mut floor, &tone(16_000, 30.0, 0.1));
        assert!(floor.threshold_db() <= MAX_SPEECH_DB + 0.01);
    }

    #[test]
    fn a_noisy_room_is_silent_but_speech_in_it_is_heard() {
        // Hum at about -38 dB: louder than the old fixed limit of -42 dB.
        let noise = hum(8.0, 0.0225);
        assert_eq!(decide(&noise, SPEECH_DB), Decision::Send, "the old fixed limit is fooled by it");
        let mut floor = NoiseFloor::new();
        learn(&mut floor, &noise);
        assert_eq!(decide(&noise, floor.threshold_db()), Decision::Silent, "limit {}", floor.threshold_db());
        // Someone speaks over it at about -20 dB.
        let mut talking = noise[..16_000 * 5].to_vec();
        talking.extend(tone(16_000, 3.0, 0.14));
        assert_eq!(decide(&talking, floor.threshold_db()), Decision::Send);
        let seen = stats(&talking, floor.threshold_db());
        assert!(seen.speech > 2.5 && seen.speech < 3.5, "speech seconds {}", seen.speech);
        assert!(seen.newest > 1.3, "newest {}", seen.newest);
        assert!((seen.window - 8.0).abs() < 0.01);
    }

    #[test]
    fn the_hint_is_sent_only_when_there_is_one() {
        let without = String::from_utf8_lossy(&build_request(1, b"wav", "B", "")).to_string();
        assert!(!without.contains("name=\"prompt\""));
        let with = String::from_utf8_lossy(&build_request(1, b"wav", "B", "  Welcome to Hobart  ")).to_string();
        assert!(with.contains("name=\"prompt\"\r\n\r\nWelcome to Hobart\r\n"));
    }

    #[test]
    fn the_hint_is_trimmed_and_capped() {
        let _turn = lock(&SERIAL);
        set_hint(&format!("  one \n two   {} ", "x".repeat(5000)));
        let hint = current_hint();
        assert!(hint.starts_with("one two xxx"));
        assert_eq!(hint.chars().count(), HINT_CHARS);
        set_hint("");
        assert_eq!(current_hint(), "");
    }

    #[test]
    fn a_hint_read_back_on_noise_is_spotted_but_real_reading_is_not() {
        let hint = "Good morning everyone and welcome to the annual conference. Today we will cover three things: safety, growth, and the year ahead.";
        let echo = "Good morning everyone and welcome to the annual conference";
        // Nobody spoke (0.4 s of sound) yet ten words came back, straight from the hint.
        assert!(looks_like_hint(echo, hint, 0.4));
        // The speaker really read it aloud: ten words in four seconds of speech.
        assert!(!looks_like_hint(echo, hint, 4.0));
        // Something that is not in the hint at all.
        assert!(!looks_like_hint("we had a really long drive to get here this morning", hint, 0.4));
        // Too short to judge.
        assert!(!looks_like_hint("good morning everyone", hint, 0.1));
        // Different punctuation and capital letters do not matter.
        assert!(looks_like_hint("GOOD morning, everyone -- and welcome to the annual conference!", hint, 0.4));
        // No hint, no echo.
        assert!(!looks_like_hint(echo, "", 0.4));
    }

    #[test]
    fn non_words_are_removed_from_the_text() {
        assert_eq!(clean_text(" Hello there, world. "), "Hello there, world.");
        assert_eq!(clean_text("[BLANK_AUDIO]"), "");
        assert_eq!(clean_text(" (music) "), "");
        assert_eq!(clean_text("♪ ♪"), "");
        assert_eq!(clean_text("and then [Music] we left (laughs) early"), "and then we left early");
        assert_eq!(clean_text("..."), "");
        assert_eq!(clean_text("Line one\nline   two"), "Line one line two");
        assert_eq!(clean_text("unclosed [bracket still words"), "unclosed");
    }

    // ----- talking to the helper -----

    enum Mode {
        Json(&'static str),
        Chunked(&'static str),
        Status(u16),
        Garbage,
        // Like Json, but takes this many milliseconds to answer (like a real,
        // busy Whisper).
        Slow(&'static str, u64),
    }

    // A stand-in for the helper: answers every request the same way, and
    // remembers what it was sent.
    fn stub_helper(mode: Mode) -> (u16, Arc<Mutex<Vec<Vec<u8>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut data = Vec::new();
                let mut chunk = [0u8; 8192];
                let mut needed: Option<usize> = None;
                loop {
                    let Ok(n) = stream.read(&mut chunk) else { break };
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&chunk[..n]);
                    if needed.is_none() {
                        if let Some(split) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&data[..split]).to_lowercase();
                            let length: usize = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
                                .unwrap_or(0);
                            needed = Some(split + 4 + length);
                        }
                    }
                    if let Some(total) = needed {
                        if data.len() >= total {
                            break;
                        }
                    }
                }
                let had_sound = !data.is_empty();
                record.lock().unwrap().push(data);
                let reply = match &mode {
                    Mode::Json(text) => {
                        let body = format!("{{\"text\":{}}}", json_string(text));
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    }
                    Mode::Chunked(text) => {
                        let body = format!("{{\"text\":{}}}", json_string(text));
                        let (a, b) = body.split_at(body.len() / 2);
                        format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len())
                    }
                    Mode::Status(code) => format!("HTTP/1.1 {code} Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                    Mode::Garbage => "this is not http".to_string(),
                    Mode::Slow(text, ms) => {
                        if had_sound {
                            thread::sleep(Duration::from_millis(*ms));
                        }
                        let body = format!("{{\"text\":{}}}", json_string(text));
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    }
                };
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (port, seen)
    }

    #[test]
    fn the_request_looks_like_what_the_helper_expects() {
        let (port, seen) = stub_helper(Mode::Json(" Hello there. "));
        let wav = wav_bytes(&tone(16_000, 1.0, 0.1));
        let text = transcribe(port, &wav, "----testboundary", "").unwrap();
        assert_eq!(text, "Hello there.");

        let request = seen.lock().unwrap()[0].clone();
        let split = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&request[..split]).to_string();
        let body = &request[split + 4..];
        assert!(head.starts_with("POST /inference HTTP/1.1\r\n"));
        assert!(head.contains("Content-Type: multipart/form-data; boundary=----testboundary"));
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        let text_body = String::from_utf8_lossy(body);
        assert!(text_body.contains("name=\"response_format\"\r\n\r\njson"));
        assert!(text_body.contains("name=\"temperature\"\r\n\r\n0.0"));
        assert!(text_body.contains("name=\"file\"; filename=\"speech.wav\""));
        assert!(text_body.trim_end().ends_with("------testboundary--"));
        // The sound itself is in there, byte for byte.
        assert!(body.windows(wav.len()).any(|w| w == &wav[..]));
    }

    #[test]
    fn chunked_errors_and_nonsense_replies_are_handled() {
        let wav = wav_bytes(&tone(16_000, 1.0, 0.1));
        let (port, _) = stub_helper(Mode::Chunked("[BLANK_AUDIO] and the quick brown fox"));
        assert_eq!(transcribe(port, &wav, "b", "").unwrap(), "and the quick brown fox");

        let (port, _) = stub_helper(Mode::Status(500));
        assert!(transcribe(port, &wav, "b", "").unwrap_err().contains("500"));

        let (port, _) = stub_helper(Mode::Garbage);
        assert!(transcribe(port, &wav, "b", "").is_err());

        let (port, _) = stub_helper(Mode::Json("fine"));
        let unused = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        assert!(transcribe(unused, &wav, "b", "").unwrap_err().contains("Could not reach"));
        assert_eq!(transcribe(port, &wav, "b", "").unwrap(), "fine");
    }

    #[test]
    fn chunked_decoding_rejects_damaged_data() {
        assert_eq!(unchunk(b"5\r\nhello\r\n0\r\n\r\n").unwrap(), b"hello");
        assert!(unchunk(b"zz\r\nhello\r\n0\r\n\r\n").is_none());
        assert!(unchunk(b"50\r\nshort\r\n").is_none());
        assert!(unchunk(b"").is_none());
    }

    // ----- finding the helper's files -----

    #[test]
    fn finds_the_helper_and_chooses_a_sensible_model() {
        let folder = temp_folder("files");
        let nested = folder.join("Release");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("whisper-server.exe"), b"x").unwrap();
        for name in ["ggml-large-v3.bin", "ggml-small.en.bin", "ggml-tiny.en.bin", "notes.txt", "ggml-base.en.txt"] {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
        let files = find_files(&folder, "");
        assert!(files.program.unwrap().ends_with("whisper-server.exe"));
        assert!(files.model.unwrap().ends_with("ggml-small.en.bin"));

        // A model can be chosen by name (any capitals).
        let files = find_files(&folder, "GGML-TINY.EN.BIN");
        assert!(files.model.unwrap().ends_with("ggml-tiny.en.bin"));
        // A name that is not there finds nothing, rather than something else.
        assert!(find_files(&folder, "ggml-nothing.bin").model.is_none());

        let empty = temp_folder("empty");
        let files = find_files(&empty, "");
        assert!(files.program.is_none() && files.model.is_none());
        let missing = empty.join("does-not-exist");
        let files = find_files(&missing, "");
        assert!(files.program.is_none() && files.model.is_none());
        let report = files_report(&folder, "");
        assert_eq!(report["model"], "ggml-small.en.bin");
        let _ = std::fs::remove_dir_all(&folder);
        let _ = std::fs::remove_dir_all(&empty);
    }

    // ----- the whole pipeline -----

    struct Recorder {
        hooks: Hooks,
        events: Arc<Mutex<Vec<(String, String)>>>,
        audio_started: Arc<Mutex<Vec<(String, bool, f32)>>>,
        audio_stopped: Arc<Mutex<u32>>,
    }

    fn recorder() -> Recorder {
        let events: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let audio_started = Arc::new(Mutex::new(Vec::new()));
        let audio_stopped = Arc::new(Mutex::new(0u32));
        let (e, s, t) = (events.clone(), audio_started.clone(), audio_stopped.clone());
        Recorder {
            hooks: Hooks {
                event: Arc::new(move |name, text| e.lock().unwrap().push((name.to_string(), text.to_string()))),
                start_audio: Arc::new(move |device, auto, gain| s.lock().unwrap().push((device, auto, gain))),
                stop_audio: Arc::new(move || *t.lock().unwrap() += 1),
            },
            events,
            audio_started,
            audio_stopped,
        }
    }

    fn wait_for<F: Fn() -> bool>(what: &str, test: F) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if test() {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("timed out waiting for: {what}");
    }

    // The requests that carried sound. (The pipeline also opens a bare
    // connection now and then just to see if the helper is up.)
    fn requests(seen: &Arc<Mutex<Vec<Vec<u8>>>>) -> Vec<Vec<u8>> {
        seen.lock().unwrap().iter().filter(|d| !d.is_empty()).cloned().collect()
    }

    fn texts(events: &Arc<Mutex<Vec<(String, String)>>>) -> Vec<String> {
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == "voice-text")
            .map(|(_, payload)| serde_json::from_str::<serde_json::Value>(payload).unwrap()["text"].as_str().unwrap().to_string())
            .collect()
    }

    fn last_state(events: &Arc<Mutex<Vec<(String, String)>>>) -> String {
        events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(name, _)| name == "voice-status")
            .map(|(_, p)| serde_json::from_str::<serde_json::Value>(p).unwrap()["state"].as_str().unwrap().to_string())
            .unwrap_or_default()
    }

    fn config_for(port: u16, folder: PathBuf) -> Config {
        Config {
            enabled: true,
            device: "wasapi:test".into(),
            auto_gain: true,
            gain_db: 0.0,
            folder,
            model: String::new(),
            port,
            threads: 2,
            language: "en".into(),
            interval_ms: 100,
        }
    }

    // Plays sound into the pipeline at roughly real speed.
    fn play(samples: &[f32], rate: u32, speed: f32) {
        let step = (rate as usize) / 10;
        for chunk in samples.chunks(step) {
            feed(chunk, rate);
            thread::sleep(Duration::from_millis((100.0 / speed) as u64));
        }
    }

    #[test]
    fn pipeline_sends_speech_and_reports_the_words() {
        let _turn = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        set_paused(false);
        let (port, seen) = stub_helper(Mode::Json(" So welcome everyone to the session."));
        let r = recorder();
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let empty = temp_folder("pipeline");
        let config = config_for(port, empty.clone());
        {
            let hooks = r.hooks.clone();
            thread::spawn(move || run(hooks, generation, config));
        }
        wait_for("listening", || last_state(&r.events) == "listening");
        assert_eq!(r.audio_started.lock().unwrap()[0], ("wasapi:test".to_string(), true, 0.0));

        // Silence goes nowhere.
        play(&vec![0.0f32; 48_000 * 2], 48_000, 8.0);
        thread::sleep(Duration::from_millis(400));
        assert_eq!(requests(&seen).len(), 0, "silence must not be sent");
        assert!(texts(&r.events).is_empty());

        // Speech is sent, and the words come back.
        play(&tone(48_000, 3.0, 0.1), 48_000, 6.0);
        wait_for("words", || !texts(&r.events).is_empty());
        assert_eq!(texts(&r.events)[0], "So welcome everyone to the session.");
        // The reading carries what the log needs, and the detector reports once a second.
        {
            let events = r.events.lock().unwrap();
            let reading = events.iter().find(|(n, _)| n == "voice-text").unwrap();
            let value: serde_json::Value = serde_json::from_str(&reading.1).unwrap();
            for key in ["seq", "ms", "window", "speech", "newest", "floor", "threshold", "hinted", "skippedSilent", "skippedStale", "ignored"] {
                assert!(value.get(key).is_some(), "missing {key} in {value}");
            }
            assert_eq!(value["hinted"], false);
            assert!(value["speech"].as_f64().unwrap() >= 0.4);
            let detector = events.iter().find(|(n, _)| n == "voice-detector").expect("detector event");
            let d: serde_json::Value = serde_json::from_str(&detector.1).unwrap();
            assert!(d["threshold"].as_f64().unwrap() >= -50.0 && d["threshold"].as_f64().unwrap() <= -30.0);
        }
        let first_request = requests(&seen)[0].clone();
        assert!(first_request.windows(4).any(|w| w == b"RIFF"));
        // What was sent is 16 kHz sound: about 3 seconds at most 8 seconds, 2 bytes each.
        let payload_len = first_request.len();
        assert!(payload_len > 20_000 && payload_len < 16_000 * 2 * 9, "size {payload_len}");

        // Pausing stops the sending, resuming starts it again.
        set_paused(true);
        wait_for("paused", || last_state(&r.events) == "paused");
        let count_when_paused = requests(&seen).len();
        play(&tone(48_000, 1.5, 0.1), 48_000, 6.0);
        thread::sleep(Duration::from_millis(400));
        assert_eq!(requests(&seen).len(), count_when_paused, "nothing is sent while paused");
        set_paused(false);
        wait_for("listening again", || last_state(&r.events) == "listening");
        play(&tone(48_000, 3.0, 0.1), 48_000, 6.0);
        wait_for("sending again", || requests(&seen).len() > count_when_paused);

        // A new generation (settings changed) ends this pipeline without it
        // touching the microphone that a newer one would be using.
        let stops_before = *r.audio_stopped.lock().unwrap();
        GENERATION.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(400));
        assert_eq!(*r.audio_stopped.lock().unwrap(), stops_before);
        let _ = std::fs::remove_dir_all(&empty);
        *lock(&FEED) = None;
    }

    // Whisper is slow, and the microphone keeps sending while it works. The
    // window must keep up with the sound rather than stick on the first few
    // seconds while the rest piles up unheard.
    #[test]
    fn the_window_keeps_up_while_whisper_is_slow() {
        let _turn = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        set_paused(false);
        let (port, seen) = stub_helper(Mode::Slow("And so it goes.", 700));
        let r = recorder();
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let empty = temp_folder("slow");
        let config = config_for(port, empty.clone());
        {
            let hooks = r.hooks.clone();
            thread::spawn(move || run(hooks, generation, config));
        }
        wait_for("listening", || last_state(&r.events) == "listening");

        // 10 seconds of speech in small (10 ms) pieces, as a sound card sends
        // it, at real speed.
        let speech = tone(48_000, 10.0, 0.1);
        for chunk in speech.chunks(480) {
            feed(chunk, 48_000);
            thread::sleep(Duration::from_millis(10));
        }
        let before = requests(&seen).len();
        wait_for("a reading after the speech", || requests(&seen).len() > before + 1);

        // The latest readings hold a full window, not a sliver of it.
        let windows: Vec<f64> = r
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n == "voice-text")
            .map(|(_, p)| serde_json::from_str::<serde_json::Value>(p).unwrap()["window"].as_f64().unwrap())
            .collect();
        let latest = *windows.last().expect("readings");
        assert!(latest >= WINDOW_SECONDS as f64 - 0.5, "window stuck at {latest} s (all: {windows:?})");

        GENERATION.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(200));
        let _ = std::fs::remove_dir_all(&empty);
        *lock(&FEED) = None;
    }

    #[test]
    fn missing_files_are_explained_and_found_when_added() {
        let _turn = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        set_paused(false);
        let folder = temp_folder("missing");
        let free_port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let r = recorder();
        let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let config = config_for(free_port, folder.clone());
        {
            let hooks = r.hooks.clone();
            thread::spawn(move || run(hooks, generation, config));
        }
        wait_for("a message about missing files", || last_state(&r.events) == "needsFiles");
        let message = r
            .events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(n, _)| n == "voice-status")
            .map(|(_, p)| p.clone())
            .unwrap();
        assert!(message.contains("whisper-server.exe") && message.contains("model file"), "{message}");
        assert!(message.contains("oppt-test"), "should say which folder: {message}");
        GENERATION.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[cfg(unix)]
    #[test]
    fn starts_the_helper_program_and_stops_it_again() {
        use std::os::unix::fs::PermissionsExt;
        if Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let _turn = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        set_paused(false);
        let folder = temp_folder("spawn");
        let nested = folder.join("bin");
        std::fs::create_dir_all(&nested).unwrap();
        let script = r#"#!/usr/bin/env python3
import sys, json, time
from http.server import BaseHTTPRequestHandler, HTTPServer
port = int(sys.argv[sys.argv.index('--port') + 1])
assert '-m' in sys.argv and '-l' in sys.argv and '-t' in sys.argv
time.sleep(0.5)
class H(BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers.get('Content-Length', 0)))
        body = json.dumps({'text': ' from the fake helper'}).encode()
        self.send_response(200)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
HTTPServer(('127.0.0.1', port), H).serve_forever()
"#;
        let program = nested.join("whisper-server");
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(folder.join("ggml-tiny.en.bin"), b"fake model").unwrap();

        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let r = recorder();
        let config = config_for(port, folder.clone());
        // Run it the way the app does: through start(), so switching it off is tested too.
        let enabled = Arc::new(AtomicBool::new(true));
        let reading = enabled.clone();
        let template = config.clone();
        start(
            r.hooks.clone(),
            Arc::new(move || Config { enabled: reading.load(Ordering::SeqCst), ..template.clone() }),
        );
        wait_for("the helper to load", || last_state(&r.events) == "loading" || last_state(&r.events) == "listening");
        wait_for("listening", || last_state(&r.events) == "listening");
        assert!(port_is_open(port), "the helper should be running");

        play(&tone(48_000, 3.0, 0.1), 48_000, 6.0);
        wait_for("words from the fake helper", || !texts(&r.events).is_empty());
        assert_eq!(texts(&r.events)[0], "from the fake helper");

        // Switch voice follow off: the helper program is stopped.
        enabled.store(false, Ordering::SeqCst);
        wait_for("off", || last_state(&r.events) == "off");
        wait_for("the helper to stop", || !port_is_open(port));
        assert!(*r.audio_stopped.lock().unwrap() >= 1, "the microphone should be released");
        GENERATION.fetch_add(1, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&folder);
    }
    // ----- recording a session -----

    #[test]
    fn a_recording_keeps_the_sound_and_events_in_step() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let root = temp_folder("recording");
        // Not listening: refused, with a reason.
        *lock(&STATUS) = String::new();
        assert!(start_recording(&root, "x", serde_json::json!({})).unwrap_err().contains("listening"));

        *lock(&STATUS) = "{\"state\":\"listening\",\"detail\":\"\"}".to_string();
        set_hint("");
        let folder = start_recording(&root, "2026-11-28 20:15:03 <test>", serde_json::json!({ "hint": true })).unwrap();
        assert_eq!(folder.file_name().unwrap().to_string_lossy(), "2026-11-28 20-15-03 -test-");
        assert!(start_recording(&root, "again", serde_json::json!({})).is_err(), "one recording at a time");
        assert!(is_recording());

        // 2 s of 48 kHz sound in pieces, with an event after the first second.
        let sound = tone(48_000, 2.0, 0.2);
        for (i, piece) in sound.chunks(480).enumerate() {
            feed(piece, 48_000);
            if i == 99 {
                record_event(serde_json::json!({ "kind": "slide", "slide": 3, "notes": "hello", "t": 99 }));
            }
        }
        set_hint("some words of the notes");
        set_hint("some words of the notes"); // the same again: not repeated
        record_event(serde_json::json!("not an object"));
        wait_for("the sound to be written", || recording_json()["seconds"].as_f64().unwrap_or(0.0) >= 1.99);
        let stopped = stop_recording().unwrap();
        assert_eq!(stopped, folder);
        assert!(!is_recording());
        assert_eq!(recording_json()["on"], false);

        // The writer thread finishes the file when it notices the stop.
        wait_for("audio.wav to be finished", || {
            std::fs::read(folder.join("audio.wav")).map(|d| u32::from_le_bytes(d[40..44].try_into().unwrap()) >= 63_000).unwrap_or(false)
        });
        let wav = std::fs::read(folder.join("audio.wav")).unwrap();
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), WHISPER_RATE);
        let samples = (wav.len() - 44) / 2;
        assert!((samples as i64 - 32_000).abs() <= 2, "{samples} samples");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, samples * 2);

        let lines: Vec<serde_json::Value> = std::fs::read_to_string(folder.join("events.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(lines[0]["kind"], "start");
        assert_eq!(lines[0]["hint"], true);
        assert_eq!(lines[1]["kind"], "slide");
        // Stamped by the sound fed so far (1 s), not by what the page said.
        assert!((lines[1]["t"].as_f64().unwrap() - 1.0).abs() < 0.001, "{}", lines[1]["t"]);
        assert_eq!(lines[2]["kind"], "hint");
        assert!((lines[2]["t"].as_f64().unwrap() - 2.0).abs() < 0.001);

        // Nothing is recorded once stopped.
        record_event(serde_json::json!({ "kind": "slide" }));
        assert_eq!(std::fs::read_to_string(folder.join("events.jsonl")).unwrap().lines().count(), 3);
        set_hint("");
        *lock(&STATUS) = String::new();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_listener_reports_readings_like_the_app() {
        let mut listener = Listener::new();
        listener.take_in(&vec![0.0; 48_000 * 2], 48_000);
        assert!((listener.taken_seconds - 2.0).abs() < 1e-9);
        assert_eq!(listener.check().decision, Decision::Silent);
        listener.take_in(&tone(48_000, 3.0, 0.1), 48_000);
        let check = listener.check();
        assert_eq!(check.decision, Decision::Send);
        let reading = listener.reading_json(&check, 7, "hello", 1234, true, false);
        assert_eq!(reading["seq"], 7);
        assert_eq!(reading["skippedSilent"], 1);
        assert_eq!(reading["ignored"], "");
        // The counts start again after each reading.
        assert_eq!(listener.reading_json(&check, 8, "x", 1, false, true)["skippedSilent"], 0);
        listener.clear();
        assert_eq!(listener.check().decision, Decision::TooShort);
    }
}
