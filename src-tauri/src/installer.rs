// installer.rs
//
// Sets up voice follow's two downloads for the person, so they do not have to
// find them on GitHub and Hugging Face:
//
//   1. the speech helper (whisper-server and its .dll files), a zip from the
//      whisper.cpp project's releases, and
//   2. a speech model (light, base or large), a single file.
//
// Every download is checked against a size and a SHA-256 fingerprint that were
// recorded when the release was chosen, so a damaged, cut-off or swapped file
// is refused. Files are downloaded under a temporary name and only given their
// real name once they pass the check, so an interrupted download can never be
// mistaken for a good one.
//
// The downloading itself is done by curl.exe and unpacking by tar.exe. Both
// come with Windows 10 and 11, which keeps this program free of extra
// networking libraries.
//
// Progress is sent as "voice-install" events:
//   {"stage":"helper"|"model"|"unpack"|"done"|"error"|"cancelled",
//    "percent":0-100, "detail":"words for the person", "model":"file name (done only)"}

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::voice;

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub file: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug)]
pub struct Catalog {
    pub helper: Item,
    pub models: Vec<Item>,
}

fn item(id: &str, label: &str, file: &str, url: &str, size: u64, sha256: &str) -> Item {
    Item {
        id: id.into(),
        label: label.into(),
        file: file.into(),
        url: url.into(),
        size,
        sha256: sha256.into(),
    }
}

impl Catalog {
    // The files the app installs. The helper is pinned to one release (b5454),
    // not "the latest", so it keeps working however the project changes.
    pub fn official() -> Catalog {
        Catalog {
            helper: item(
                "helper",
                "Speech helper (whisper.cpp b5454, Windows 64-bit)",
                "whisper-bin-x64.zip",
                "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-x64.zip",
                8_928_640,
                "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb",
            ),
            models: vec![
                item(
                    "light",
                    "Light",
                    "ggml-tiny.en.bin",
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin",
                    77_704_715,
                    "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f",
                ),
                item(
                    "base",
                    "Base",
                    "ggml-base.en.bin",
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin",
                    147_964_211,
                    "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
                ),
                item(
                    "large",
                    "Large",
                    "ggml-small.en.bin",
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en.bin",
                    487_614_201,
                    "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
                ),
            ],
        }
    }
}

pub type Emit = Arc<dyn Fn(&str, &str) + Send + Sync>;

static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
static CHILD: Mutex<Option<Child>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

// What the settings window needs to draw the install choices.
pub fn options_json(catalog: &Catalog) -> serde_json::Value {
    let supported = cfg!(all(windows, target_arch = "x86_64"));
    let reason = if supported {
        ""
    } else if cfg!(windows) {
        "Automatic set-up is only available for 64-bit Intel/AMD Windows for now. Copy the helper and a model into the folder by hand instead."
    } else {
        "Automatic set-up is only available on Windows."
    };
    serde_json::json!({
        "supported": supported,
        "reason": reason,
        "busy": BUSY.load(Ordering::SeqCst),
        "models": catalog.models.iter().map(|m| serde_json::json!({
            "id": m.id, "label": m.label, "file": m.file, "sizeMb": m.size / (1024 * 1024),
        })).collect::<Vec<_>>(),
        "helperMb": catalog.helper.size / (1024 * 1024),
    })
}

fn send(emit: &Emit, stage: &str, percent: u32, detail: &str, model: &str) {
    let json = serde_json::json!({
        "stage": stage, "percent": percent, "detail": detail, "model": model,
    });
    emit("voice-install", &json.to_string());
}

// Starts installing in the background. Progress arrives as events.
pub fn start(folder: PathBuf, model_id: String, catalog: Catalog, emit: Emit) -> Result<(), String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("An install is already running.".to_string());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let Some(model) = catalog.models.iter().find(|m| m.id == model_id).cloned() else {
        BUSY.store(false, Ordering::SeqCst);
        return Err("Unknown model choice.".to_string());
    };
    std::thread::spawn(move || {
        let result = run(&folder, &catalog.helper, &model, &emit);
        match result {
            Ok(()) => send(&emit, "done", 100, "Installed.", &model.file),
            Err(message) if message == CANCELLED => send(&emit, "cancelled", 0, "Cancelled.", ""),
            Err(message) => send(&emit, "error", 0, &message, ""),
        }
        BUSY.store(false, Ordering::SeqCst);
    });
    Ok(())
}

pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
    if let Some(child) = lock(&CHILD).as_mut() {
        let _ = child.kill();
    }
}

const CANCELLED: &str = "cancelled";

fn run(folder: &Path, helper: &Item, model: &Item, emit: &Emit) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("Could not create the folder {}: {e}", folder.display()))?;

    // 1. The helper, unless one is already there (the person's own is respected).
    if voice::find_files(folder, "").program.is_none() {
        let zip = download(folder, helper, "helper", "Downloading the speech helper", emit)?;
        send(emit, "unpack", 0, "Unpacking the speech helper...", "");
        let unpacked = unpack(&zip, folder);
        let _ = fs::remove_file(&zip);
        unpacked?;
        if voice::find_files(folder, "").program.is_none() {
            return Err("The helper was unpacked but whisper-server.exe was not inside it.".to_string());
        }
    }

    // 2. The model, unless that file is already there.
    if !folder.join(&model.file).is_file() {
        let part = download(folder, model, "model", &format!("Downloading the {} model", model.label.to_lowercase()), emit)?;
        fs::rename(&part, folder.join(&model.file)).map_err(|e| format!("Could not save the model: {e}"))?;
    }
    Ok(())
}

// Downloads one file, checks it, and returns the path of the checked file
// (still under its temporary name; the caller gives it its real name or unpacks it).
fn download(folder: &Path, what: &Item, stage: &str, words: &str, emit: &Emit) -> Result<PathBuf, String> {
    let part = folder.join(format!("{}.part", what.file));
    let _ = fs::remove_file(&part);

    let curl = if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        PathBuf::from(root).join("System32").join("curl.exe")
    } else {
        PathBuf::from("curl")
    };
    let mut command = Command::new(&curl);
    command
        .args(["--location", "--fail", "--silent", "--show-error", "--retry", "3", "--connect-timeout", "20", "--output"])
        .arg(&part)
        .arg(&what.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let child = command.spawn().map_err(|e| {
        format!("Could not start the download program ({}): {e}. Copy the files into the folder by hand instead.", curl.display())
    })?;
    *lock(&CHILD) = Some(child);

    send(emit, stage, 0, words, "");
    let mut last = 101;
    let outcome = loop {
        if CANCEL.load(Ordering::SeqCst) {
            if let Some(child) = lock(&CHILD).as_mut() {
                let _ = child.kill();
            }
        }
        let status = lock(&CHILD).as_mut().and_then(|c| c.try_wait().ok().flatten());
        if let Some(status) = status {
            break status;
        }
        let have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let percent = ((have as f64 / what.size.max(1) as f64) * 100.0).min(99.0) as u32;
        if percent != last {
            last = percent;
            send(emit, stage, percent, &format!("{words}... {percent}%"), "");
        }
        std::thread::sleep(Duration::from_millis(200));
    };

    let mut message = String::new();
    if let Some(mut child) = lock(&CHILD).take() {
        if let Some(mut err) = child.stderr.take() {
            let _ = err.read_to_string(&mut message);
        }
    }

    if CANCEL.load(Ordering::SeqCst) {
        let _ = fs::remove_file(&part);
        return Err(CANCELLED.to_string());
    }
    if !outcome.success() {
        let _ = fs::remove_file(&part);
        let message = message.trim();
        return Err(format!(
            "The download failed{}. Check the internet connection and try again.",
            if message.is_empty() { String::new() } else { format!(" ({message})") }
        ));
    }

    // Check it is exactly the file that was expected.
    send(emit, stage, 99, "Checking the download...", "");
    let size = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if size != what.size {
        let _ = fs::remove_file(&part);
        return Err(format!("The download is the wrong size ({size} bytes, expected {}). Try again.", what.size));
    }
    let hash = sha256_file(&part).map_err(|e| format!("Could not check the download: {e}"))?;
    if !hash.eq_ignore_ascii_case(&what.sha256) {
        let _ = fs::remove_file(&part);
        return Err("The download did not match what was expected (damaged or changed), so it was thrown away. Try again.".to_string());
    }
    Ok(part)
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

// Unpacks the zip into the folder. It is unpacked to a temporary folder first
// and then moved into place, so a failure half way leaves nothing broken.
fn unpack(zip: &Path, folder: &Path) -> Result<(), String> {
    let temp = folder.join(".unpacking");
    let _ = fs::remove_dir_all(&temp);
    fs::create_dir_all(&temp).map_err(|e| format!("Could not unpack: {e}"))?;

    let mut command = if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        let mut c = Command::new(PathBuf::from(root).join("System32").join("tar.exe"));
        c.arg("-xf").arg(zip).arg("-C").arg(&temp);
        c
    } else {
        let mut c = Command::new("unzip");
        c.arg("-qo").arg(zip).arg("-d").arg(&temp);
        c
    };
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().map_err(|e| format!("Could not start the unpacking program: {e}"))?;
    if !output.status.success() {
        let _ = fs::remove_dir_all(&temp);
        return Err(format!("Could not unpack the helper: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }

    let entries = fs::read_dir(&temp).map_err(|e| format!("Could not unpack: {e}"))?;
    for entry in entries.flatten() {
        let target = folder.join(entry.file_name());
        if target.is_dir() {
            let _ = fs::remove_dir_all(&target);
        } else if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(entry.path(), &target).map_err(|e| format!("Could not move the unpacked files: {e}"))?;
    }
    let _ = fs::remove_dir_all(&temp);
    Ok(())
}

// ---------------------------------------------------------------------
// Tests (a local stand-in web server and fake files; nothing real is downloaded)
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    // The installer uses globals, so the tests take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("oppt-install-{}-{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    // Serves the given files by path. `slow` sends the body in small pieces.
    fn serve(files: Vec<(&'static str, Vec<u8>)>, slow: bool) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let files = files.clone();
                std::thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut byte = [0u8; 1];
                    while !request.ends_with(b"\r\n\r\n") {
                        if stream.read(&mut byte).unwrap_or(0) == 0 {
                            return;
                        }
                        request.push(byte[0]);
                    }
                    let text = String::from_utf8_lossy(&request).to_string();
                    let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                    match files.iter().find(|(p, _)| *p == path) {
                        Some((_, body)) => {
                            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                            if slow {
                                for piece in body.chunks(2000) {
                                    if stream.write_all(piece).is_err() {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(40));
                                }
                            } else {
                                let _ = stream.write_all(body);
                            }
                        }
                        None => {
                            let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        }
                    }
                });
            }
        });
        port
    }

    fn sha(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn collect() -> (Emit, Arc<Mutex<Vec<serde_json::Value>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let inner = log.clone();
        let emit: Emit = Arc::new(move |name, payload| {
            assert_eq!(name, "voice-install");
            lock(&inner).push(serde_json::from_str(payload).unwrap());
        });
        (emit, log)
    }

    fn wait_for_end(log: &Arc<Mutex<Vec<serde_json::Value>>>) -> serde_json::Value {
        for _ in 0..400 {
            if let Some(last) = lock(log).last() {
                let stage = last["stage"].as_str().unwrap_or("");
                if ["done", "error", "cancelled"].contains(&stage) {
                    // let the busy flag clear
                    std::thread::sleep(Duration::from_millis(100));
                    return last.clone();
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the install never finished");
    }

    fn catalog(port: u16, model: &[u8], zip: &[u8]) -> Catalog {
        Catalog {
            helper: item("helper", "Helper", "whisper-bin-x64.zip", &format!("http://127.0.0.1:{port}/helper.zip"), zip.len() as u64, &sha(zip)),
            models: vec![item("base", "Base", "ggml-base.en.bin", &format!("http://127.0.0.1:{port}/base.bin"), model.len() as u64, &sha(model))],
        }
    }

    // A helper that is already installed, so only the model is tested.
    fn pretend_helper(folder: &Path) {
        fs::create_dir_all(folder.join("Release")).unwrap();
        fs::write(folder.join("Release").join("whisper-server.exe"), b"x").unwrap();
    }

    #[test]
    fn model_downloads_is_checked_and_renamed() {
        let _turn = lock(&SERIAL);
        let model: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let port = serve(vec![("/base.bin", model.clone())], false);
        let folder = temp_folder("ok");
        pretend_helper(&folder);
        let (emit, log) = collect();
        start(folder.clone(), "base".into(), catalog(port, &model, b"zip"), emit).unwrap();
        let end = wait_for_end(&log);
        assert_eq!(end["stage"], "done", "{end}");
        assert_eq!(end["model"], "ggml-base.en.bin");
        assert_eq!(fs::read(folder.join("ggml-base.en.bin")).unwrap(), model);
        assert!(!folder.join("ggml-base.en.bin.part").exists());
    }

    #[test]
    fn a_changed_file_is_refused_and_removed() {
        let _turn = lock(&SERIAL);
        let expected: Vec<u8> = vec![7u8; 50_000];
        let mut served = expected.clone();
        served[100] = 8; // same size, one byte different
        let port = serve(vec![("/base.bin", served)], false);
        let folder = temp_folder("bad");
        pretend_helper(&folder);
        let (emit, log) = collect();
        start(folder.clone(), "base".into(), catalog(port, &expected, b"zip"), emit).unwrap();
        let end = wait_for_end(&log);
        assert_eq!(end["stage"], "error");
        assert!(end["detail"].as_str().unwrap().contains("did not match"));
        assert!(!folder.join("ggml-base.en.bin").exists());
        assert!(!folder.join("ggml-base.en.bin.part").exists());
    }

    #[test]
    fn a_wrong_size_is_refused() {
        let _turn = lock(&SERIAL);
        let expected: Vec<u8> = vec![7u8; 50_000];
        let port = serve(vec![("/base.bin", vec![7u8; 49_000])], false);
        let folder = temp_folder("size");
        pretend_helper(&folder);
        let (emit, log) = collect();
        start(folder.clone(), "base".into(), catalog(port, &expected, b"zip"), emit).unwrap();
        let end = wait_for_end(&log);
        assert_eq!(end["stage"], "error");
        assert!(end["detail"].as_str().unwrap().contains("wrong size"));
        assert!(!folder.join("ggml-base.en.bin").exists());
    }

    #[test]
    fn a_missing_file_is_an_error_message_not_a_crash() {
        let _turn = lock(&SERIAL);
        let port = serve(vec![], false);
        let folder = temp_folder("404");
        pretend_helper(&folder);
        let (emit, log) = collect();
        start(folder.clone(), "base".into(), catalog(port, b"abc", b"zip"), emit).unwrap();
        let end = wait_for_end(&log);
        assert_eq!(end["stage"], "error");
        assert!(end["detail"].as_str().unwrap().contains("download failed"));
    }

    #[test]
    fn cancelling_stops_and_cleans_up() {
        let _turn = lock(&SERIAL);
        let model: Vec<u8> = vec![1u8; 400_000]; // about 8 seconds at the slow rate
        let port = serve(vec![("/base.bin", model.clone())], true);
        let folder = temp_folder("cancel");
        pretend_helper(&folder);
        let (emit, log) = collect();
        start(folder.clone(), "base".into(), catalog(port, &model, b"zip"), emit).unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        assert!(lock(&log).iter().any(|e| e["stage"] == "model" && e["percent"].as_u64().unwrap_or(0) > 0), "progress was reported");
        cancel();
        let end = wait_for_end(&log);
        assert_eq!(end["stage"], "cancelled");
        assert!(!folder.join("ggml-base.en.bin").exists());
        assert!(!folder.join("ggml-base.en.bin.part").exists());
        // and a new install can start afterwards
        let (emit2, log2) = collect();
        let port2 = serve(vec![("/base.bin", model.clone())], false);
        start(folder.clone(), "base".into(), catalog(port2, &model, b"zip"), emit2).unwrap();
        assert_eq!(wait_for_end(&log2)["stage"], "done");
    }

    #[test]
    fn only_one_install_at_a_time() {
        let _turn = lock(&SERIAL);
        let model: Vec<u8> = vec![1u8; 200_000];
        let port = serve(vec![("/base.bin", model.clone())], true);
        let folder = temp_folder("busy");
        pretend_helper(&folder);
        let (emit, log) = collect();
        start(folder.clone(), "base".into(), catalog(port, &model, b"zip"), emit.clone()).unwrap();
        assert!(start(folder.clone(), "base".into(), catalog(port, &model, b"zip"), emit).is_err());
        cancel();
        wait_for_end(&log);
    }

    #[test]
    fn unknown_model_is_refused_without_getting_stuck() {
        let _turn = lock(&SERIAL);
        let (emit, _log) = collect();
        assert!(start(temp_folder("unk"), "huge".into(), catalog(1, b"a", b"b"), emit.clone()).is_err());
        // not left "busy"
        let (emit2, log2) = collect();
        let port = serve(vec![("/base.bin", b"abc".to_vec())], false);
        let folder = temp_folder("unk2");
        pretend_helper(&folder);
        start(folder, "base".into(), catalog(port, b"abc", b"zip"), emit2).unwrap();
        assert_eq!(wait_for_end(&log2)["stage"], "done");
    }

    // Needs the "zip" program to build the test zip, so it only runs on Linux/Mac.
    #[cfg(unix)]
    #[test]
    fn helper_zip_is_unpacked_with_its_folder_and_server_is_found() {
        let _turn = lock(&SERIAL);
        let work = temp_folder("zipsrc");
        fs::create_dir_all(work.join("Release")).unwrap();
        fs::write(work.join("Release").join("whisper-server.exe"), b"fake server").unwrap();
        fs::write(work.join("Release").join("ggml.dll"), b"fake dll").unwrap();
        let zip_path = work.join("h.zip");
        let status = Command::new("zip").current_dir(&work).args(["-qr", "h.zip", "Release"]).status().unwrap();
        assert!(status.success());
        let zip = fs::read(&zip_path).unwrap();
        let model = b"model bytes".to_vec();
        let port = serve(vec![("/helper.zip", zip.clone()), ("/base.bin", model.clone())], false);

        let folder = temp_folder("zipdst");
        let (emit, log) = collect();
        start(folder.clone(), "base".into(), catalog(port, &model, &zip), emit).unwrap();
        let end = wait_for_end(&log);
        assert_eq!(end["stage"], "done", "{end}");
        assert!(folder.join("Release").join("whisper-server.exe").is_file());
        assert!(folder.join("Release").join("ggml.dll").is_file());
        assert!(!folder.join("whisper-bin-x64.zip").exists());
        assert!(!folder.join("whisper-bin-x64.zip.part").exists());
        assert!(!folder.join(".unpacking").exists());
        let files = voice::find_files(&folder, "");
        assert!(files.program.is_some());
        assert_eq!(files.model.unwrap().file_name().unwrap(), "ggml-base.en.bin");
        let stages: Vec<String> = lock(&log).iter().map(|e| e["stage"].as_str().unwrap().to_string()).collect();
        assert!(stages.contains(&"helper".to_string()) && stages.contains(&"unpack".to_string()) && stages.contains(&"model".to_string()));
    }

    #[test]
    fn official_catalog_is_complete() {
        let catalog = Catalog::official();
        assert_eq!(catalog.models.len(), 3);
        for entry in std::iter::once(&catalog.helper).chain(catalog.models.iter()) {
            assert!(entry.url.starts_with("https://"));
            assert_eq!(entry.sha256.len(), 64);
            assert!(entry.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(entry.size > 1_000_000);
        }
        let options = options_json(&catalog);
        assert_eq!(options["models"].as_array().unwrap().len(), 3);
    }
}
