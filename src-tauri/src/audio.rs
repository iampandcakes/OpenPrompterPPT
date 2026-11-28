// audio.rs
//
// Listens to a microphone (or line input) for the voice follow feature.
//
// This first stage only does the listening side: pick the input, tidy the
// level with automatic gain, and report how loud it is so the operator can
// see the microphone working. Recognising words comes later.
//
// The parts that handle numbers (gain, levels, mixing channels to one) do not
// touch the sound card, so they are tested on their own. The cpal library
// talks to the sound card (on Windows, WASAPI).
//
// Like network.rs, this file does not use Tauri. The rest of the app gives it
// a "hook" for sending events to the windows.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

// ---------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------

// Where speech should sit after the gain, as an average (RMS) level.
const TARGET_DB: f32 = -20.0;
// Quieter than this counts as silence, so the gain is left alone rather than
// turning up background hiss.
const GATE_DB: f32 = -55.0;
const MIN_GAIN_DB: f32 = -20.0;
const MAX_GAIN_DB: f32 = 30.0;
// Never let the result go past this (1.0 is the loudest the format can hold).
const CEILING: f32 = 0.98;
// How quickly things react, in seconds. Turning down for a sudden loud sound
// is quick; turning up after quiet is slow, so pauses do not pump up the noise.
const LEVEL_RISE_SECONDS: f32 = 0.1;
const LEVEL_FALL_SECONDS: f32 = 2.0;
const GAIN_DOWN_SECONDS: f32 = 0.15;
const GAIN_UP_SECONDS: f32 = 3.0;
// How often the meter reports.
const METER_SECONDS: f32 = 0.05;
// The test stops by itself if the settings window stops saying it is watching.
const KEEP_ALIVE: Duration = Duration::from_secs(5);

pub fn to_db(amplitude: f32) -> f32 {
    if amplitude <= 1.0e-7 {
        -140.0
    } else {
        20.0 * amplitude.log10()
    }
}

pub fn from_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

// How far to move towards a goal in `seconds` of time, for a time constant.
fn smoothing(seconds: f32, time_constant: f32) -> f32 {
    1.0 - (-seconds / time_constant).exp()
}

// ---------------------------------------------------------------------
// Level and gain processing
// ---------------------------------------------------------------------

// What the meter shows. All levels are in dB, where 0 is the loudest possible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub input_peak_db: f32,  // before any gain: is the microphone itself too loud?
    pub output_rms_db: f32,  // after gain: what the recogniser will hear
    pub output_peak_db: f32, // after gain
    pub gain_db: f32,
    // The microphone signal itself hit its limit (so it is distorted before we
    // see it), or, with manual gain, the chosen gain pushed it past the limit.
    // In automatic mode, turning the gain down for a loud sound is normal and
    // is not reported here.
    pub clipped: bool,
}

pub struct Processor {
    sample_rate: f32,
    // Automatic gain state.
    gain_db: f32,
    level_db: f32,
    // The report being collected.
    window_frames: usize,
    seen_frames: usize,
    input_peak: f32,
    output_peak: f32,
    output_sum_squares: f64,
    clipped: bool,
}

impl Processor {
    pub fn new(sample_rate: u32) -> Processor {
        let rate = sample_rate.max(1) as f32;
        Processor {
            sample_rate: rate,
            gain_db: 0.0,
            level_db: -140.0,
            window_frames: ((rate * METER_SECONDS) as usize).max(1),
            seen_frames: 0,
            input_peak: 0.0,
            output_peak: 0.0,
            output_sum_squares: 0.0,
            clipped: false,
        }
    }

#[cfg(test)]
    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }

    // Applies gain to one block of mono samples, in place. Returns the levels
    // whenever enough audio has gone by for a new meter reading.
    pub fn process(&mut self, block: &mut [f32], auto_gain: bool, manual_gain_db: f32) -> Option<Levels> {
        if block.is_empty() {
            return None;
        }
        let seconds = block.len() as f32 / self.sample_rate;

        let mut peak = 0.0f32;
        let mut sum_squares = 0.0f64;
        for &s in block.iter() {
            peak = peak.max(s.abs());
            sum_squares += (s as f64) * (s as f64);
        }
        let rms = (sum_squares / block.len() as f64).sqrt() as f32;
        let rms_db = to_db(rms);

        let mut clipped = peak >= 0.99;

        let gain_db = if auto_gain {
            // Follow how loud the speech is (quick to rise, slow to fall),
            // but only while there is actually a sound.
            if rms_db > GATE_DB {
                let coefficient = if rms_db > self.level_db {
                    smoothing(seconds, LEVEL_RISE_SECONDS)
                } else {
                    smoothing(seconds, LEVEL_FALL_SECONDS)
                };
                if self.level_db < -139.0 {
                    self.level_db = rms_db;
                } else {
                    self.level_db += (rms_db - self.level_db) * coefficient;
                }
                let wanted = (TARGET_DB - self.level_db).clamp(MIN_GAIN_DB, MAX_GAIN_DB);
                let coefficient = if wanted < self.gain_db {
                    smoothing(seconds, GAIN_DOWN_SECONDS)
                } else {
                    smoothing(seconds, GAIN_UP_SECONDS)
                };
                self.gain_db += (wanted - self.gain_db) * coefficient;
            }
            // A sudden loud sound must not clip: cut the gain at once. This is
            // the gain doing its job, so it is not reported as clipping.
            if peak > 0.0 {
                let allowed_db = to_db(CEILING / peak);
                if self.gain_db > allowed_db {
                    self.gain_db = allowed_db.max(MIN_GAIN_DB);
                }
            }
            self.gain_db
        } else {
            self.gain_db = manual_gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB);
            // Keep the automatic state sensible if it is switched back on.
            self.level_db = -140.0;
            self.gain_db
        };

        let gain = from_db(gain_db);
        for s in block.iter_mut() {
            let value = *s * gain;
            let limited = value.clamp(-CEILING, CEILING);
            // With manual gain, being pushed past the limit is the person's
            // setting being too high, so say so. (Automatic gain avoids it.)
            if limited != value && !auto_gain {
                clipped = true;
            }
            *s = limited;
            self.output_peak = self.output_peak.max(limited.abs());
            self.output_sum_squares += (limited as f64) * (limited as f64);
        }

        self.input_peak = self.input_peak.max(peak);
        self.clipped |= clipped;
        self.seen_frames += block.len();

        if self.seen_frames < self.window_frames {
            return None;
        }
        let levels = Levels {
            input_peak_db: to_db(self.input_peak),
            output_rms_db: to_db((self.output_sum_squares / self.seen_frames as f64).sqrt() as f32),
            output_peak_db: to_db(self.output_peak),
            gain_db: self.gain_db,
            clipped: self.clipped,
        };
        self.seen_frames = 0;
        self.input_peak = 0.0;
        self.output_peak = 0.0;
        self.output_sum_squares = 0.0;
        self.clipped = false;
        Some(levels)
    }
}

// Mixes interleaved channels down to one by averaging them, converting to
// f32 samples on the way. `out` is cleared first.
pub fn mix_to_mono<T>(input: &[T], channels: usize, out: &mut Vec<f32>)
where
    T: Sample,
    f32: FromSample<T>,
{
    out.clear();
    let channels = channels.max(1);
    out.reserve(input.len() / channels);
    for frame in input.chunks_exact(channels) {
        let mut sum = 0.0f32;
        for &sample in frame {
            sum += f32::from_sample(sample);
        }
        out.push(sum / channels as f32);
    }
}

// ---------------------------------------------------------------------
// Listing the inputs
// ---------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct InputInfo {
    pub id: String,   // what is saved in the settings
    pub name: String, // what the person sees
    pub is_default: bool,
}

pub fn list_inputs() -> Vec<InputInfo> {
    let host = cpal::default_host();
    let default_id = host
        .default_input_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());

    let mut found = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for device in devices {
            let Ok(id) = device.id() else { continue };
            let id = id.to_string();
            let name = device
                .description()
                .map(|description| description.name().to_string())
                .unwrap_or_else(|_| id.clone());
            found.push(InputInfo {
                is_default: default_id.as_deref() == Some(id.as_str()),
                id,
                name,
            });
        }
    }
    found
}

// ---------------------------------------------------------------------
// Running the listener
// ---------------------------------------------------------------------

#[derive(Clone)]
pub struct Hooks {
    // Tells the app something: (event name, JSON text).
    pub event: Arc<dyn Fn(&str, &str) + Send + Sync>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub device: String, // an id from list_inputs, or "" for the system's default
    pub auto_gain: bool,
    pub manual_gain_db: f32,
}

static GENERATION: AtomicU64 = AtomicU64::new(0);
static AUTO_GAIN: AtomicBool = AtomicBool::new(true);
static MANUAL_GAIN: AtomicU32 = AtomicU32::new(0); // an f32, stored as bits
static LAST_KEEP_ALIVE: Mutex<Option<Instant>> = Mutex::new(None);
// Voice follow listens all the time (not only while the settings window is
// watching). While it does, the settings window's test just shares it.
static PERSISTENT: AtomicBool = AtomicBool::new(false);
static LAST_STATUS: Mutex<String> = Mutex::new(String::new());

// Someone who wants the tidied-up audio (mono, after gain) as it arrives:
// the samples and their sample rate. It runs on the audio thread, so it must
// be quick and must not wait for anything.
pub type Sink = Arc<dyn Fn(&[f32], u32) + Send + Sync>;
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

pub fn set_sink(sink: Option<Sink>) {
    *lock(&SINK) = sink;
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

fn status(hooks: &Hooks, state: &str, detail: &str, device: &str, rate: u32, channels: u16) {
    let json = format!(
        "{{\"state\":{},\"detail\":{},\"device\":{},\"rate\":{},\"channels\":{}}}",
        json_string(state),
        json_string(detail),
        json_string(device),
        rate,
        channels
    );
    *lock(&LAST_STATUS) = json.clone();
    (hooks.event)("audio-status", &json);
}

// Changes the gain while listening, without restarting.
pub fn set_gain(auto_gain: bool, manual_gain_db: f32) {
    AUTO_GAIN.store(auto_gain, Ordering::SeqCst);
    MANUAL_GAIN.store(manual_gain_db.to_bits(), Ordering::SeqCst);
}

// The settings window calls this every couple of seconds while it is open
// and watching. If it stops (the window closed), listening stops by itself.
pub fn keep_alive() {
    *lock(&LAST_KEEP_ALIVE) = Some(Instant::now());
}

// Stops the settings window's test. Voice follow, if it is running, carries on.
pub fn stop() {
    if PERSISTENT.load(Ordering::SeqCst) {
        return;
    }
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

// Starts listening for the settings window's level meter.
pub fn start(hooks: Hooks, settings: Settings) {
    keep_alive();
    if PERSISTENT.load(Ordering::SeqCst) {
        // Voice follow is already listening. Share it, and say so again so
        // the window knows what it is hearing.
        let last = lock(&LAST_STATUS).clone();
        if !last.is_empty() {
            (hooks.event)("audio-status", &last);
        }
        return;
    }
    set_gain(settings.auto_gain, settings.manual_gain_db);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    thread::spawn(move || run(hooks, generation, settings));
}

// Starts listening and keeps going until stop_persistent. Used by voice follow.
pub fn start_persistent(hooks: Hooks, settings: Settings) {
    set_gain(settings.auto_gain, settings.manual_gain_db);
    PERSISTENT.store(true, Ordering::SeqCst);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    thread::spawn(move || run(hooks, generation, settings));
}

// Stops listening for voice follow. Does nothing if voice follow was not the
// one listening (so it never cuts off the settings window's test).
pub fn stop_persistent() {
    if PERSISTENT.swap(false, Ordering::SeqCst) {
        GENERATION.fetch_add(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
pub fn is_persistent() -> bool {
    PERSISTENT.load(Ordering::SeqCst)
}

fn find_device(settings: &Settings) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if settings.device.trim().is_empty() {
        return host
            .default_input_device()
            .ok_or_else(|| "No microphone was found. Plug one in and press Refresh.".to_string());
    }
    let id: cpal::DeviceId = settings
        .device
        .parse()
        .map_err(|_| "The saved microphone is not valid. Choose another.".to_string())?;
    host.device_by_id(&id).ok_or_else(|| {
        "The chosen microphone is not available. Plug it in, or choose another.".to_string()
    })
}

fn build_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    sender: Sender<Levels>,
    failed: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let rate = config.sample_rate;
    let mut processor = Processor::new(config.sample_rate);
    let mut mono: Vec<f32> = Vec::new();

    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                mix_to_mono(data, channels, &mut mono);
                let auto = AUTO_GAIN.load(Ordering::Relaxed);
                let manual = f32::from_bits(MANUAL_GAIN.load(Ordering::Relaxed));
                if let Some(levels) = processor.process(&mut mono, auto, manual) {
                    let _ = sender.send(levels);
                }
                // Hand the tidied-up audio on, if anyone wants it. If the lock
                // is busy, skip rather than make the sound card wait.
                if let Ok(guard) = SINK.try_lock() {
                    if let Some(sink) = guard.as_ref() {
                        sink(&mono, rate);
                    }
                }
            },
            move |error| {
                // A glitch (buffer underrun/overrun), a re-route to another
                // default device, or a refused speed-up are not reasons to
                // stop. Anything else means listening cannot carry on.
                match error.kind() {
                    cpal::ErrorKind::Xrun
                    | cpal::ErrorKind::DeviceChanged
                    | cpal::ErrorKind::RealtimeDenied => {}
                    _ => *lock(&failed) = Some(error.to_string()),
                }
            },
            None,
        )
        .map_err(|e| format!("Could not open the microphone: {e}"))
}

fn run(hooks: Hooks, generation: u64, settings: Settings) {
    let alive = || GENERATION.load(Ordering::SeqCst) == generation;

    let device = match find_device(&settings) {
        Ok(device) => device,
        Err(message) => {
            status(&hooks, "error", &message, "", 0, 0);
            return;
        }
    };
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "Microphone".to_string());

    let supported = match device.default_input_config() {
        Ok(config) => config,
        Err(e) => {
            status(&hooks, "error", &format!("Could not read the microphone's settings: {e}"), &name, 0, 0);
            return;
        }
    };
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let (rate, channels) = (config.sample_rate, config.channels);

    let (sender, receiver) = channel::<Levels>();
    let failed: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let stream = match format {
        SampleFormat::F32 => build_stream::<f32>(&device, config, sender, failed.clone()),
        SampleFormat::I16 => build_stream::<i16>(&device, config, sender, failed.clone()),
        SampleFormat::I32 => build_stream::<i32>(&device, config, sender, failed.clone()),
        SampleFormat::U16 => build_stream::<u16>(&device, config, sender, failed.clone()),
        other => Err(format!("This microphone uses a sound format ({other}) that is not supported yet.")),
    };
    let stream = match stream {
        Ok(stream) => stream,
        Err(message) => {
            status(&hooks, "error", &message, &name, rate, channels);
            return;
        }
    };
    if let Err(e) = stream.play() {
        status(&hooks, "error", &format!("Could not start listening: {e}"), &name, rate, channels);
        return;
    }

    status(&hooks, "listening", "", &name, rate, channels);

    while alive() {
        if let Some(message) = lock(&failed).take() {
            status(&hooks, "error", &format!("The microphone stopped: {message}"), &name, rate, channels);
            return;
        }
        let watched = PERSISTENT.load(Ordering::SeqCst)
            || lock(&LAST_KEEP_ALIVE)
                .map(|at| at.elapsed() < KEEP_ALIVE)
                .unwrap_or(false);
        if !watched {
            break;
        }
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(levels) => {
                // Drop the old readings if we fell behind; only the newest matters.
                let mut newest = levels;
                while let Ok(more) = receiver.try_recv() {
                    newest = more;
                }
                (hooks.event)(
                    "audio-level",
                    &format!(
                        "{{\"inputPeak\":{:.1},\"rms\":{:.1},\"peak\":{:.1},\"gain\":{:.1},\"clipped\":{}}}",
                        newest.input_peak_db,
                        newest.output_rms_db,
                        newest.output_peak_db,
                        newest.gain_db,
                        newest.clipped
                    ),
                );
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    drop(stream);
    status(&hooks, "stopped", "", &name, rate, channels);
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    // A steady tone, as blocks of about 10 milliseconds.
    fn tone(amplitude: f32, seconds: f32) -> Vec<Vec<f32>> {
        let total = (RATE as f32 * seconds) as usize;
        let samples: Vec<f32> = (0..total)
            .map(|i| amplitude * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / RATE as f32).sin())
            .collect();
        samples.chunks(480).map(|c| c.to_vec()).collect()
    }

    fn run_blocks(p: &mut Processor, blocks: Vec<Vec<f32>>, auto: bool, manual: f32) -> (Vec<Levels>, Vec<f32>) {
        let mut readings = Vec::new();
        let mut everything = Vec::new();
        for mut block in blocks {
            if let Some(l) = p.process(&mut block, auto, manual) {
                readings.push(l);
            }
            everything.extend(block);
        }
        (readings, everything)
    }

    #[test]
    fn decibel_helpers() {
        assert!((to_db(1.0)).abs() < 1e-4);
        assert!((to_db(0.5) + 6.02).abs() < 0.01);
        assert_eq!(to_db(0.0), -140.0);
        assert!((from_db(-20.0) - 0.1).abs() < 1e-4);
        assert!((from_db(to_db(0.25)) - 0.25).abs() < 1e-5);
    }

    #[test]
    fn quiet_speech_is_brought_up_to_the_target() {
        let mut p = Processor::new(RATE);
        let (readings, _) = run_blocks(&mut p, tone(0.01, 20.0), true, 0.0);
        let last = readings.last().unwrap();
        // A tone's RMS is 3 dB under its peak; the target is -20 dB RMS.
        assert!((last.output_rms_db - TARGET_DB).abs() < 2.0, "got {}", last.output_rms_db);
        assert!(last.gain_db > 10.0);
        assert!(!last.clipped);
    }

    #[test]
    fn loud_input_is_turned_down_and_never_clips() {
        let mut p = Processor::new(RATE);
        let (readings, samples) = run_blocks(&mut p, tone(0.95, 10.0), true, 0.0);
        let last = readings.last().unwrap();
        assert!(last.gain_db < -3.0, "gain was {}", last.gain_db);
        assert!(samples.iter().all(|s| s.abs() <= CEILING + 1e-6));
        assert!((last.output_rms_db - TARGET_DB).abs() < 2.5, "got {}", last.output_rms_db);
    }

    #[test]
    fn a_sudden_shout_after_quiet_does_not_clip() {
        let mut p = Processor::new(RATE);
        let mut blocks = tone(0.01, 10.0);
        blocks.extend(tone(0.9, 1.0));
        let (readings, samples) = run_blocks(&mut p, blocks, true, 0.0);
        assert!(samples.iter().all(|s| s.abs() <= CEILING + 1e-6));
        // Turning the gain down for a shout is normal, not a "too loud" warning.
        assert!(readings.iter().all(|l| !l.clipped), "the microphone itself was not clipping");
    }

    #[test]
    fn only_a_clipping_microphone_is_flagged_in_automatic_mode() {
        let mut p = Processor::new(RATE);
        // Loud but clean, over and over: never flagged.
        let (readings, _) = run_blocks(&mut p, tone(0.9, 5.0), true, 0.0);
        assert!(readings.iter().all(|l| !l.clipped));
        // A signal squashed flat against the limit is flagged.
        let flat: Vec<Vec<f32>> = (0..20).map(|_| vec![1.0f32; 480]).collect();
        let (readings, _) = run_blocks(&mut p, flat, true, 0.0);
        assert!(readings.iter().any(|l| l.clipped));
    }

    #[test]
    fn silence_does_not_turn_the_gain_up() {
        let mut p = Processor::new(RATE);
        let silence = vec![vec![0.000_01f32; 480]; 1000];
        let (readings, _) = run_blocks(&mut p, silence, true, 0.0);
        assert_eq!(readings.last().unwrap().gain_db, 0.0);

        // And a pause after speech does not run the gain away either.
        let mut p = Processor::new(RATE);
        let (_, _) = run_blocks(&mut p, tone(0.05, 10.0), true, 0.0);
        let gain_after_speech = p.gain_db();
        let (_, _) = run_blocks(&mut p, vec![vec![0.0f32; 480]; 2000], true, 0.0);
        assert!((p.gain_db() - gain_after_speech).abs() < 0.01);
    }

    #[test]
    fn gain_never_leaves_its_limits() {
        let mut p = Processor::new(RATE);
        let (readings, _) = run_blocks(&mut p, tone(0.0015, 60.0), true, 0.0); // barely above the gate
        assert!(readings.iter().all(|l| l.gain_db <= MAX_GAIN_DB + 1e-3));
        let mut p = Processor::new(RATE);
        let (readings, _) = run_blocks(&mut p, tone(0.9, 10.0), false, 100.0);
        assert!(readings.iter().all(|l| l.gain_db <= MAX_GAIN_DB + 1e-3));
        let (readings, _) = run_blocks(&mut p, tone(0.5, 1.0), false, -100.0);
        assert!(readings.last().unwrap().gain_db >= MIN_GAIN_DB - 1e-3);
    }

    #[test]
    fn manual_gain_is_exact_and_clipping_is_reported() {
        let mut p = Processor::new(RATE);
        let (readings, samples) = run_blocks(&mut p, tone(0.05, 1.0), false, 12.0);
        let peak = samples.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        assert!((peak - 0.05 * from_db(12.0)).abs() < 0.002, "peak was {peak}");
        assert!((readings.last().unwrap().gain_db - 12.0).abs() < 1e-4);
        assert!(!readings.last().unwrap().clipped);

        let mut p = Processor::new(RATE);
        let (readings, samples) = run_blocks(&mut p, tone(0.5, 1.0), false, 20.0);
        assert!(samples.iter().all(|s| s.abs() <= CEILING + 1e-6));
        assert!(readings.last().unwrap().clipped);
    }

    #[test]
    fn microphone_that_is_too_hot_is_flagged_before_any_gain() {
        let mut p = Processor::new(RATE);
        let mut block = vec![1.0f32; 4800];
        let reading = p.process(&mut block, false, -10.0).unwrap();
        assert!(reading.clipped);
        assert!(reading.input_peak_db > -0.1);
    }

    #[test]
    fn meter_reports_about_twenty_times_a_second() {
        let mut p = Processor::new(RATE);
        let (readings, _) = run_blocks(&mut p, tone(0.1, 2.0), true, 0.0);
        assert!((38..=41).contains(&readings.len()), "got {}", readings.len());
    }

    #[test]
    fn channels_are_mixed_down_and_formats_converted() {
        let mut out = Vec::new();
        mix_to_mono(&[0.5f32, -0.5, 1.0, 0.0], 2, &mut out);
        assert_eq!(out, vec![0.0, 0.5]);

        mix_to_mono(&[i16::MAX, i16::MAX, 0, 0], 2, &mut out);
        assert!((out[0] - 1.0).abs() < 1e-3 && out[1] == 0.0);

        mix_to_mono(&[0u16, 65535], 1, &mut out);
        assert!(out[0] < -0.99 && out[1] > 0.99);

        // A trailing partial frame is ignored rather than guessed.
        mix_to_mono(&[0.2f32, 0.2, 0.9], 2, &mut out);
        assert_eq!(out.len(), 1);

        // Zero channels is treated as one (no divide by zero).
        mix_to_mono(&[0.25f32, 0.5], 0, &mut out);
        assert_eq!(out, vec![0.25, 0.5]);
    }
}
