// A Word or PDF document as the prompter's script, in place of PowerPoint.
//
// While a document is open:
// - Its text is sent as one "slide" (mode "document"), the same kind of line
//   the PowerPoint bridge prints. So the prompter, the look-ahead, voice
//   follow, display laptops and Companion all work with it unchanged.
// - The PowerPoint bridge keeps running, but its lines are held back (the
//   latest ones are kept, and shown again when the document is closed).
//   Slide commands (next, previous, go to) are ignored.
// - The line is sent again every 2 seconds, like the bridge does, so the
//   link light stays green on this laptop and on display laptops.
// - The file is checked every second. When it is saved again, it is read
//   again and the prompter keeps its place.
//
// Documents are opened on the host (or a laptop on its own). A display laptop
// shows what its host sends, so it cannot open one itself.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{config_folder, document, lock, network, read_json_file, write_json_file};

struct OpenDocument {
    path: PathBuf,
    line: String,
    modified: Option<SystemTime>,
}

static OPEN: Mutex<Option<OpenDocument>> = Mutex::new(None);

/// The bridge's latest line of each kind, to show again when the document closes.
static BRIDGE_LINES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

const RECENT_LIMIT: usize = 8;

/// Clears builds and video, which a document does not have.
const NO_BUILDS: &str = r#"{"type":"clicks","slide":1,"index":0,"count":0}"#;
const NO_VIDEO: &str =
    r#"{"type":"video","present":false,"playing":false,"position":0,"length":0,"error":"","lengthNote":""}"#;

pub fn is_open() -> bool {
    lock(&OPEN).is_some()
}

/// Called for each line the PowerPoint bridge prints. Remembers it, and says
/// whether to pass it on now (not while a document is open).
pub fn bridge_line(line: &str) -> bool {
    let kind = serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_default();
    if !kind.is_empty() {
        let mut lines = lock(&BRIDGE_LINES);
        // A slide or a status replaces the other, and a status (no deck)
        // means no builds or video either.
        let key = if kind == "slide" || kind == "status" { "main" } else { kind.as_str() };
        if kind == "status" {
            lines.retain(|(k, _)| k != "clicks" && k != "video");
        }
        lines.retain(|(k, _)| k != key);
        lines.push((key.to_string(), line.to_string()));
    }
    !is_open()
}

/// Shows a line on this laptop and passes it on to display laptops.
fn send(app: &AppHandle, line: &str) {
    network::broadcast(line);
    let _ = app.emit("bridge-event", line.to_string());
}

fn line_for(doc: &document::Document) -> String {
    serde_json::json!({
        "type": "slide",
        "mode": "document",
        "slide": 1,
        "total": 1,
        "notes": doc.plain(),
        "paragraphs": doc.paragraphs,
        "next": null,
        "document": doc.name,
    })
    .to_string()
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Opens a Word or PDF file as the script. Returns its name.
#[tauri::command]
pub fn open_document(app: AppHandle, path: String) -> Result<String, String> {
    if network::is_display() {
        return Err("This laptop is a display. Open the document on the host laptop, and it will show here.".into());
    }
    let path = PathBuf::from(path);
    let doc = document::load(&path)?;
    let line = line_for(&doc);
    *lock(&OPEN) = Some(OpenDocument { path: path.clone(), line: line.clone(), modified: modified(&path) });
    send(&app, &line);
    send(&app, NO_BUILDS);
    send(&app, NO_VIDEO);
    add_recent(&app, &path);
    Ok(doc.name)
}

/// Asks for a Word or PDF file with the Windows file picker, then opens it.
/// Returns its name, or nothing if the picker was cancelled.
#[tauri::command]
pub async fn pick_document(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    if network::is_display() {
        return open_document(app, String::new()).map(Some);
    }
    let mut dialog = app.dialog().file().set_title("Open a script");
    // Tied to the teleprompter window, so it opens in front of it even when
    // the teleprompter is kept on top.
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let picked = dialog
        .add_filter("Word or PDF", &["docx", "pdf"])
        .blocking_pick_file();
    let path = match picked {
        Some(chosen) => chosen.into_path().map_err(|e| e.to_string())?,
        None => return Ok(None),
    };
    open_document(app, path.to_string_lossy().to_string()).map(Some)
}

/// Closes the document and goes back to following PowerPoint.
#[tauri::command]
pub fn close_document(app: AppHandle) {
    if lock(&OPEN).take().is_none() {
        return;
    }
    let lines = lock(&BRIDGE_LINES).clone();
    if lines.is_empty() {
        // Nothing from PowerPoint yet; the bridge will say soon.
        send(&app, r#"{"type":"status","state":"no_presentation"}"#);
    }
    for (_, line) in lines {
        send(&app, &line);
    }
}

/// A Companion / OSC command: "document:close", "document:toggle" (close
/// the script, or open the newest recent one) or "document:recent:N" (1 is
/// the newest). Only recent files, never a path, so a button cannot open
/// any file on the computer. The result is shown on the teleprompter.
pub fn run_command(app: &AppHandle, command: &str) {
    let result = match command {
        "document:close" => Ok(close_with_message(app)),
        "document:toggle" if is_open() => Ok(close_with_message(app)),
        "document:toggle" => open_recent(app, 1),
        _ => match command.strip_prefix("document:recent:").and_then(|n| n.parse().ok()) {
            Some(number) => open_recent(app, number),
            None => return,
        },
    };
    let (text, error) = match result {
        Ok(text) => (text, false),
        Err(text) => (text, true),
    };
    let _ = app.emit("document-message", serde_json::json!({ "text": text, "error": error }));
}

fn close_with_message(app: &AppHandle) -> String {
    if !is_open() {
        return "No document is open".into();
    }
    close_document(app.clone());
    "Back to PowerPoint".into()
}

fn open_recent(app: &AppHandle, number: usize) -> Result<String, String> {
    let path = read_recent(app)
        .into_iter()
        .nth(number.saturating_sub(1))
        .ok_or_else(|| format!("There is no recent document {number}"))?;
    open_document(app.clone(), path).map(|name| format!("Opened {name}"))
}

#[derive(Serialize)]
pub struct RecentDocument {
    path: String,
    name: String,
    exists: bool,
}

fn recent_path(app: &AppHandle) -> Option<PathBuf> {
    Some(config_folder(app)?.join("recent-documents.json"))
}

fn read_recent(app: &AppHandle) -> Vec<String> {
    recent_path(app)
        .and_then(|p| read_json_file(&p))
        .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
        .unwrap_or_default()
}

fn add_recent(app: &AppHandle, path: &Path) {
    let text = path.to_string_lossy().to_string();
    let mut list = read_recent(app);
    list.retain(|p| !p.eq_ignore_ascii_case(&text));
    list.insert(0, text);
    list.truncate(RECENT_LIMIT);
    if let Some(file) = recent_path(app) {
        let _ = write_json_file(&file, &serde_json::json!(list));
    }
}

/// Recently opened documents, newest first.
#[tauri::command]
pub fn recent_documents(app: AppHandle) -> Vec<RecentDocument> {
    read_recent(&app)
        .into_iter()
        .map(|p| {
            let path = PathBuf::from(&p);
            RecentDocument {
                name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                exists: path.exists(),
                path: p,
            }
        })
        .collect()
}

/// The open document's name, or nothing (for a page that has just loaded).
#[tauri::command]
pub fn current_document() -> Option<String> {
    lock(&OPEN)
        .as_ref()
        .map(|d| d.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
}

/// Re-reads the document when it is saved, and repeats its line.
pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let mut tick = 0u64;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            tick += 1;
            let (path, was) = match lock(&OPEN).as_ref() {
                Some(d) => (d.path.clone(), d.modified),
                None => continue,
            };
            let now = modified(&path);
            if now.is_some() && now != was {
                // Saved again. Word may still be writing it: if it cannot
                // be read yet, the next check tries again.
                match document::load(&path) {
                    Ok(doc) => {
                        let line = line_for(&doc);
                        let mut open = lock(&OPEN);
                        if let Some(d) = open.as_mut().filter(|d| d.path == path) {
                            d.line = line.clone();
                            d.modified = now;
                            drop(open);
                            send(&app, &line);
                        }
                    }
                    Err(e) => eprintln!("document: could not re-read: {e}"),
                }
                continue;
            }
            if tick % 2 == 0 {
                let line = lock(&OPEN).as_ref().map(|d| d.line.clone());
                if let Some(line) = line {
                    send(&app, &line);
                }
            }
        }
    });
}
