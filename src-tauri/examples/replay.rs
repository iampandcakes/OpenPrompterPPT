// The replay tool: plays a recorded session back through voice follow with a
// real Whisper helper. See docs/VOICE-TUNING.md. Run from the project folder:
//
//   npm run voice:replay -- "<session folder>" --reference
//   npm run voice:replay -- "<session folder>"
//   npm run voice:replay -- "<session folder>" --model ggml-small.en.bin --hint live
//   npm run voice:replay -- --make-session speech.wav --notes notes.txt
//
// Options:
//   --reference        work out what was really said and when (reference.jsonl),
//                      for tools/score.ts. Uses the best model found unless --model.
//   --model FILE       which model file in the whisper folder (default: the one recorded)
//   --hint MODE        off, recorded (the hints sent live) or live (worked out
//                      afresh by the matcher). Default: live if the hint was on
//                      when recorded, otherwise off.
//   --fast             pretend Whisper answers at once (the matcher at its best)
//   --ms N             pretend every reading takes N ms. Whisper's real time varies a
//                      little, which changes which sound is sent, so two plain
//                      replays never score quite the same. With --ms they do:
//                      use it to compare models, hints and helper settings.
//   --threads N        threads for the helper (default: as the app)
//   --whisper DIR      the folder with whisper-server.exe and the models
//                      (default: the app's own, in %APPDATA%)
//   --helper-arg ARG   pass ARG to whisper-server (repeat for each word), to try
//                      its settings, e.g. --helper-arg --no-fallback
//                      or --helper-arg --beam-size --helper-arg 5
//   --tag NAME         add NAME to the output file name, to keep tries apart
//   --make-session WAV turn any .wav into a session folder next to it
//   --notes FILE       with --make-session: the notes, as plain text
//                      (a line with just --- starts the next slide; the
//                      slides are then shown one after another, evenly spaced)

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use OpenPrompterPPT_lib::replay::{self, HintMode, Options};
use OpenPrompterPPT_lib::voice;
use serde_json::{json, Value};

const APP_ID: &str = "com.sebastiancookwiss.openprompterppt";

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

struct Helper(Child);
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// The matcher, running in Node (tools/follow-worker.ts).
struct Worker {
    _child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Worker {
    fn start() -> Worker {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("tools").join("follow-worker.ts");
        let mut child = Command::new("node")
            .arg("--experimental-strip-types")
            .arg("--no-warnings")
            .arg(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|e| fail(&format!("Could not start Node for --hint live ({e}). Is Node installed?")));
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Worker { _child: child, input, output }
    }

    // A worker that stops answering ends the replay: carrying on would quietly
    // replay with no hint at all.
    fn tell(&mut self, event: &Value) -> Option<String> {
        let broken = |why: String| -> ! { fail(&format!("The matcher (tools/follow-worker.ts) stopped answering: {why}")) };
        writeln!(self.input, "{event}").unwrap_or_else(|e| broken(e.to_string()));
        let mut line = String::new();
        match self.output.read_line(&mut line) {
            Ok(0) => broken("it closed (see its error above)".into()),
            Err(e) => broken(e.to_string()),
            Ok(_) => {}
        }
        let answer: Value = serde_json::from_str(&line).unwrap_or_else(|e| broken(format!("{e} in {line:?}")));
        answer.get("hint").and_then(|h| h.as_str()).map(|h| h.to_string())
    }
}

fn whisper_folder(given: Option<String>) -> PathBuf {
    if let Some(folder) = given {
        return PathBuf::from(folder);
    }
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| fail("APPDATA is not set; say where the whisper folder is with --whisper"));
    Path::new(&appdata).join(APP_ID).join("whisper")
}

fn free_port() -> u16 {
    (8191..8299).find(|p| !voice::port_in_use(*p)).unwrap_or_else(|| fail("No free port between 8191 and 8299"))
}

fn start_helper(folder: &Path, model: &str, threads: u32, extra: &[String]) -> (Helper, u16, String) {
    let files = voice::find_files(folder, model);
    let program = files.program.unwrap_or_else(|| fail(&format!("No whisper-server.exe in {}", folder.display())));
    let model_path = files.model.unwrap_or_else(|| {
        fail(&format!(
            "No model {} in {}",
            if model.is_empty() { "(ggml-....bin)".to_string() } else { model.to_string() },
            folder.display()
        ))
    });
    let name = model_path.file_name().unwrap().to_string_lossy().to_string();
    let port = free_port();
    eprintln!("Starting the speech helper with {name} on port {port}{}...", if extra.is_empty() { String::new() } else { format!(" ({})", extra.join(" ")) });
    let mut child = voice::spawn_helper(&program, &model_path, port, threads, "en", extra).unwrap_or_else(|e| fail(&e));
    if let Err(e) = voice::wait_for_port(port, &mut child) {
        let _ = child.kill();
        fail(&e);
    }
    (Helper(child), port, name)
}

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn make_session(wav: &Path, notes: Option<String>) {
    let (samples, rate) = replay::read_wav(wav).unwrap_or_else(|e| fail(&e));
    let samples = replay::to_whisper_rate(&samples, rate);
    let stem = wav.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "session".into());
    let folder = wav.with_file_name(format!("{stem} session"));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| fail(&format!("Could not make {}: {e}", folder.display())));
    let mut writer = voice::WavWriter::create(&folder.join("audio.wav")).unwrap_or_else(|e| fail(&e.to_string()));
    writer.write(&samples).unwrap_or_else(|e| fail(&e.to_string()));
    writer.finish().unwrap_or_else(|e| fail(&e.to_string()));

    let seconds = samples.len() as f64 / voice::WHISPER_RATE as f64;
    let text = match notes {
        Some(path) => std::fs::read_to_string(&path).unwrap_or_else(|e| fail(&format!("Could not read {path}: {e}"))),
        None => {
            eprintln!("No --notes given: the session has one slide with no notes. Add notes with --notes notes.txt.");
            String::new()
        }
    };
    let slides: Vec<String> = text.replace("\r\n", "\n").split("\n---\n").map(|s| s.trim().to_string()).collect();
    let mut events = vec![json!({ "t": 0.0, "kind": "start", "format": 1, "madeFrom": wav.display().to_string(), "hint": false })];
    for (i, notes) in slides.iter().enumerate() {
        let t = (seconds * i as f64 / slides.len() as f64 * 1000.0).round() / 1000.0;
        events.push(json!({ "t": t, "kind": "slide", "slide": i + 1, "notes": notes }));
    }
    replay::write_events(&folder.join("events.jsonl"), &events).unwrap_or_else(|e| fail(&e));
    println!("Made {} ({}, {} slide{}).", folder.display(), mmss(seconds), slides.len(), if slides.len() == 1 { "" } else { "s" });
    if slides.len() > 1 {
        println!("The slides are spread evenly over the sound. To set real times, edit the \"t\" of each slide line in events.jsonl.");
    }
    println!("Next: npm run voice:replay -- \"{}\" --reference", folder.display());
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut session: Option<PathBuf> = None;
    let (mut reference, mut fast) = (false, false);
    let mut fixed_ms: Option<f64> = None;
    let (mut model, mut hint, mut threads, mut whisper, mut make, mut notes, mut tag) = (None, None, None, None, None, None, None::<String>);
    let mut extra: Vec<String> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--reference" => reference = true,
            "--fast" => fast = true,
            "--ms" => fixed_ms = Some(args.next().and_then(|n| n.parse::<f64>().ok()).filter(|n| *n >= 0.0).unwrap_or_else(|| fail("--ms needs a number of milliseconds"))),
            "--model" => model = args.next(),
            "--hint" => hint = args.next(),
            "--threads" => threads = args.next().and_then(|n| n.parse::<u32>().ok()),
            "--whisper" => whisper = args.next(),
            "--make-session" => make = args.next(),
            "--notes" => notes = args.next(),
            "--helper-arg" => extra.push(args.next().unwrap_or_else(|| fail("--helper-arg needs a value"))),
            "--tag" => tag = args.next(),
            other if other.starts_with("--") => fail(&format!("Unknown option {other}. See the top of src-tauri/examples/replay.rs.")),
            other => session = Some(PathBuf::from(other)),
        }
    }
    if let Some(wav) = make {
        make_session(Path::new(&wav), notes);
        return;
    }
    let session = session.unwrap_or_else(|| fail("Say which session folder to replay. See docs/VOICE-TUNING.md."));
    let audio_path = session.join("audio.wav");
    let (samples, rate) = replay::read_wav(&audio_path).unwrap_or_else(|e| fail(&e));
    let original = replay::read_events(&session.join("events.jsonl")).unwrap_or_else(|e| fail(&e));
    let start = original.iter().find(|e| e["kind"] == "start").cloned().unwrap_or(json!({}));
    let seconds = samples.len() as f64 / rate as f64;
    let threads = threads.unwrap_or_else(|| {
        let cores = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(4);
        start["threads"].as_u64().map(|t| t as u32).unwrap_or((cores / 2).clamp(2, 8))
    });
    let folder = whisper_folder(whisper);

    if reference {
        let (_helper, port, name) = start_helper(&folder, model.as_deref().unwrap_or(""), threads, &extra);
        println!("Working out what was said in {} of sound with {name}. This takes a while.", mmss(seconds));
        let samples16k = replay::to_whisper_rate(&samples, rate);
        let mut n = 0;
        let mut ask = |wav: &[u8], prompt: &str| {
            n += 1;
            voice::transcribe_timed(port, wav, &format!("----oppt-ref{n}"), prompt)
        };
        let words = replay::reference(&samples16k, &mut ask, |done, text| {
            if !text.is_empty() {
                let short: String = text.chars().take(90).collect();
                println!("  {:>3}%  {short}", (done * 100.0).round());
            }
        })
        .unwrap_or_else(|e| fail(&e));
        let info = json!({ "t": 0.0, "kind": "reference", "model": name, "words": words.len() });
        replay::write_events(&session.join("reference.jsonl"), &replay::reference_events(&words, info)).unwrap_or_else(|e| fail(&e));
        println!("Wrote reference.jsonl ({} words).", words.len());
        println!("Next: npm run voice:score -- \"{}\"", session.display());
        return;
    }

    let recorded_model = start["model"].as_str().unwrap_or("").to_string();
    let model = model.unwrap_or(recorded_model);
    let hint = match hint.as_deref() {
        Some("off") => HintMode::Off,
        Some("recorded") => HintMode::AsRecorded,
        Some("live") => HintMode::Live,
        Some(other) => fail(&format!("--hint is off, recorded or live, not {other}")),
        None if start["hint"].as_bool() == Some(true) => HintMode::Live,
        None => HintMode::Off,
    };
    let (_helper, port, name) = start_helper(&folder, &model, threads, &extra);
    let mut worker = if hint == HintMode::Live { Some(Worker::start()) } else { None };
    let mut tell = |event: &Value| worker.as_mut().and_then(|w| w.tell(event));
    if fast {
        fixed_ms = Some(0.0);
    }
    let options = Options { fixed_ms, hint, ..Options::default() };
    let hint_word = match hint {
        HintMode::Off => "off",
        HintMode::AsRecorded => "recorded",
        HintMode::Live => "live",
    };
    let timing = match fixed_ms {
        Some(ms) if ms == 0.0 => ", as if Whisper answered at once".to_string(),
        Some(ms) => format!(", as if every reading took {ms} ms"),
        None => String::new(),
    };
    println!("Replaying {} with {name}, hint {hint_word}{timing}.", mmss(seconds));
    let mut n = 0;
    let mut ask = |wav: &[u8], hint: &str| {
        n += 1;
        voice::transcribe(port, wav, &format!("----oppt-replay{n}"), hint)
    };
    let mut events = replay::replay(
        &samples,
        rate,
        &original,
        &options,
        &mut ask,
        if hint == HintMode::Live { Some(&mut tell as &mut replay::FollowLink) } else { None },
        |_, event| {
            let text: String = event["text"].as_str().unwrap_or("").chars().take(70).collect();
            println!("  {:>6}  {:>5} ms  {text}", mmss(event["end"].as_f64().unwrap_or(0.0)), event["ms"].as_u64().map(|m| m.to_string()).unwrap_or_default());
        },
    );
    let stem = name.trim_end_matches(".bin");
    let tag = tag.map(|t| format!("-{}", t.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect::<String>())).unwrap_or_default();
    let out_name = format!(
        "replay-{stem}-hint-{hint_word}{}{tag}.jsonl",
        match fixed_ms {
            Some(ms) if ms == 0.0 => "-fast".to_string(),
            Some(ms) => format!("-{ms}ms"),
            None => String::new(),
        }
    );
    let info = json!({ "t": 0.0, "kind": "start", "format": 1, "replayOf": "events.jsonl", "model": name, "hint": hint_word, "fast": fast, "fixedMs": fixed_ms, "threads": threads, "helperArgs": extra });
    events.insert(0, info);
    replay::write_events(&session.join(&out_name), &events).unwrap_or_else(|e| fail(&e));
    let readings = events.iter().filter(|e| e["kind"] == "reading").count();
    println!("Wrote {out_name} ({readings} readings).");
    println!("Next: npm run voice:score -- \"{}\"", session.display());
}
