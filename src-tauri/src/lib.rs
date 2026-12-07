// The project's crate name has capital letters (OpenPrompterPPT_lib), which
// Rust warns about. This switches that warning off.
#![allow(non_snake_case)]

pub mod audio;
mod docsource;
mod document;
mod network;
mod secure;
mod installer;
pub mod voice;
pub mod replay;

use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rosc::{OscMessage, OscPacket, OscType};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{
    GlobalShortcutExt, Shortcut, ShortcutState,
};
use tauri_plugin_shell::{
    process::{CommandChild, CommandEvent},
    ShellExt,
};

// ---------------------------------------------------------------------
// Settings
//
// The settings are stored as a JSON file in the app's config folder
// (on Windows, under AppData\Roaming). This code does not need to know
// what the settings are: the page decides that (see src/lib/settings.ts).
// It only saves and loads them, and tells the teleprompter window when
// they change.
// ---------------------------------------------------------------------

// The folder for settings and presets. Normally one per user. To run a
// second copy of the app on the same computer for testing, start it with the
// environment variable OPPPT_PROFILE set to a name (for example "display").
// That copy then keeps its own settings and presets.
fn config_folder(app: &AppHandle) -> Option<PathBuf> {
    let folder = app.path().app_config_dir().ok()?;
    let profile: String = std::env::var("OPPPT_PROFILE")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
    if profile.is_empty() {
        Some(folder)
    } else {
        Some(folder.join("profiles").join(profile))
    }
}

fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    Some(config_folder(app)?.join("settings.json"))
}

// Locks a mutex, carrying on even if another thread panicked while holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn read_json_file(path: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_file(path: &Path, value: &serde_json::Value) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

// The saved settings as JSON, or an empty object if there are none yet.
fn read_settings(app: &AppHandle) -> serde_json::Value {
    settings_path(app)
        .and_then(|path| read_json_file(&path))
        .unwrap_or_else(|| serde_json::json!({}))
}

#[tauri::command]
fn get_settings(app: AppHandle) -> serde_json::Value {
    let empty = serde_json::json!({});
    let path = match settings_path(&app) {
        Some(path) => path,
        None => return empty,
    };
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or(empty),
        Err(_) => empty,
    }
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: serde_json::Value) -> Result<(), String> {
    let path = settings_path(&app).ok_or("could not find the config folder")?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    let _ = app.emit("settings-changed", settings);
    // Some settings change how the window or the hotkeys behave.
    apply_settings_effects(&app);
    Ok(())
}

// Settings window size, and the gap left between it and the teleprompter.
// The extra 16 allows for the window's frame.
const SETTINGS_WIDTH: f64 = 780.0;
const SETTINGS_HEIGHT: f64 = 780.0;
const SETTINGS_FRAME: f64 = 16.0;
const WINDOW_GAP: f64 = 16.0;

// Works out where to open the settings window so it does not land behind
// the teleprompter window (which stays on top of everything). It goes to
// the left of the teleprompter if there is room on that screen, otherwise
// to the right, otherwise the top-left corner of the screen.
// Returns the left edge, top edge and height, in logical pixels.
fn settings_placement(app: &AppHandle) -> Option<(f64, f64, f64)> {
    let main = app.get_webview_window("main")?;
    let scale = main.scale_factor().ok()?;
    let position = main.outer_position().ok()?;
    let size = main.outer_size().ok()?;
    let monitor = main.current_monitor().ok()??;

    // Window sizes are in logical pixels, but positions come back in
    // physical pixels, so convert everything to logical pixels first.
    let main_x = position.x as f64 / scale;
    let main_y = position.y as f64 / scale;
    let main_width = size.width as f64 / scale;
    let screen_x = monitor.position().x as f64 / scale;
    let screen_y = monitor.position().y as f64 / scale;
    let screen_width = monitor.size().width as f64 / scale;
    let screen_height = monitor.size().height as f64 / scale;

    // Shrink the window on small screens, leaving room for the taskbar.
    let height = SETTINGS_HEIGHT.min(screen_height - 120.0).max(400.0);
    let full_width = SETTINGS_WIDTH + SETTINGS_FRAME;

    let left_x = main_x - full_width - WINDOW_GAP;
    let right_x = main_x + main_width + WINDOW_GAP;
    let x = if left_x >= screen_x {
        left_x
    } else if right_x + full_width <= screen_x + screen_width {
        right_x
    } else {
        screen_x + 20.0
    };

    // Line up with the top of the teleprompter, but stay on the screen.
    let y = main_y
        .max(screen_y + 20.0)
        .min(screen_y + screen_height - height - 60.0);

    Some((x, y, height))
}

// Opens the settings window, or brings it forward if it is already open.
// The window is made on a separate thread, because creating windows
// directly inside a command can freeze the app on Windows.
fn open_settings(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(window) = app.get_webview_window("settings") {
            let _ = window.show();
            let _ = window.set_focus();
            return;
        }
        let mut builder = tauri::WebviewWindowBuilder::new(
            &app,
            "settings",
            tauri::WebviewUrl::App("settings".into()),
        )
        .title("Teleprompter settings")
        .always_on_top(false)
        .content_protected(!allow_capture(&read_settings(&app)));

        builder = match settings_placement(&app) {
            Some((x, y, height)) => builder.inner_size(SETTINGS_WIDTH, height).position(x, y),
            None => builder.inner_size(SETTINGS_WIDTH, SETTINGS_HEIGHT),
        };

        match builder.build() {
            Ok(window) => {
                // Give the settings window the app's icon.
                if let Some(icon) = app.default_window_icon() {
                    let _ = window.set_icon(icon.clone());
                }
            }
            Err(e) => eprintln!("settings: could not open the window: {e}"),
        }
    });
}

#[tauri::command]
fn open_settings_window(app: AppHandle) {
    open_settings(&app);
}

// Turns "keep on top" on or off for the settings window. The settings
// page calls this when you change that option.
#[tauri::command]
fn set_settings_on_top(app: AppHandle, on: bool) {
    if let Some(window) = app.get_webview_window("settings") {
        let _ = window.set_always_on_top(on);
    }
}

// ---------------------------------------------------------------------
// Fonts
//
// Fonts are loaded from "fonts" folders, so you can add one by dropping
// its file in. The page asks for the list (list_fonts) and then reads
// each file (read_font). The folders are:
//   - while developing: the "fonts" folder in the project folder
//   - next to the program: a "fonts" folder beside the .exe
//   - for your user: a "fonts" folder in the app's config folder
// ---------------------------------------------------------------------

const FONT_EXTENSIONS: [&str; 4] = ["woff2", "woff", "otf", "ttf"];

fn font_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();

    // Only in development builds: the project's own "fonts" folder.
    #[cfg(debug_assertions)]
    {
        if let Some(project) = Path::new(env!("CARGO_MANIFEST_DIR")).parent() {
            folders.push(project.join("fonts"));
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(beside_exe) = exe.parent() {
            folders.push(beside_exe.join("fonts"));
        }
    }
    if let Some(config) = config_folder(app) {
        folders.push(config.join("fonts"));
    }
    folders
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| FONT_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}

// Adds every font file inside a folder, including subfolders.
fn collect_fonts(folder: &Path, depth: u32, found: &mut Vec<PathBuf>) {
    if depth > 5 {
        return;
    }
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_fonts(&path, depth + 1, found);
        } else if is_font_file(&path) {
            found.push(path);
        }
    }
}

#[tauri::command]
fn list_fonts(app: AppHandle) -> serde_json::Value {
    let folders = font_dirs(&app);
    let mut files: Vec<PathBuf> = Vec::new();
    for folder in &folders {
        collect_fonts(folder, 0, &mut files);
    }
    let folder_names: Vec<String> = folders
        .iter()
        .map(|f| f.to_string_lossy().to_string())
        .collect();
    let file_names: Vec<String> = files
        .iter()
        .map(|f| f.to_string_lossy().to_string())
        .collect();
    serde_json::json!({ "folders": folder_names, "files": file_names })
}

// Sends one font file to the page. It only reads font files that are
// inside one of the fonts folders.
#[tauri::command]
fn read_font(app: AppHandle, path: String) -> Result<tauri::ipc::Response, String> {
    let requested = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
    if !is_font_file(&requested) {
        return Err("that is not a font file".to_string());
    }
    let inside_fonts_folder = font_dirs(&app)
        .iter()
        .filter_map(|folder| std::fs::canonicalize(folder).ok())
        .any(|folder| requested.starts_with(&folder));
    if !inside_fonts_folder {
        return Err("that file is not in a fonts folder".to_string());
    }
    let bytes = std::fs::read(&requested).map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

// ---------------------------------------------------------------------
// Presets
//
// A preset is a named copy of the settings. Loading one puts its settings
// in place of the current ones. Presets are kept in presets.json, next to
// settings.json. Each preset can have:
//   - a hotkey (for example Ctrl+Alt+1)
//   - its own OSC address (for example /show/speaker-one)
// and every preset can also be loaded with /prompter/preset N, where N is
// its position in the list.
// ---------------------------------------------------------------------

// The settings that every preset leaves alone (they are the same in every
// preset), unless the settings file has its own list. This matches
// DEFAULTS.globalKeys in src/lib/settings.ts.
const DEFAULT_GLOBAL_KEYS: [&str; 6] = [
    "mirrorX",
    "mirrorY",
    "keepOnTop",
    "showPresetName",
    "settingsOnTop",
    "mirrorSettingsWindow",
];

// Settings that belong to this laptop, not to a preset: which microphone it
// uses, what job it does in a two-laptop setup, and how to reach the other
// laptop. Presets never change these.
const MACHINE_KEYS: [&str; 14] = [
    "micDevice",
    "micAutoGain",
    "micGainDb",
    "voiceModel",
    "voiceThreads",
    "voicePort",
    "role",
    "networkPort",
    "hostAddress",
    "pairingCode",
    "deviceName",
    "keybinds",
    "hotkeysEnabled",
    "oscPort",
];

// The settings a preset must not change: the ones in the settings file's
// "globalKeys" list, or the default list if there is none yet. A preset
// never changes that list itself.
fn preset_skip_keys(settings: &serde_json::Value) -> Vec<String> {
    let mut keys: Vec<String> = match settings.get("globalKeys").and_then(|v| v.as_array()) {
        Some(list) => list
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.to_string())
            .collect(),
        None => DEFAULT_GLOBAL_KEYS.iter().map(|s| s.to_string()).collect(),
    };
    keys.push("globalKeys".to_string());
    for key in MACHINE_KEYS {
        keys.push(key.to_string());
    }
    keys
}

// The current settings with a preset's settings put in place of them,
// except for the settings that every preset leaves alone.
fn merge_preset_settings(
    current: &serde_json::Value,
    preset_settings: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Value {
    let skip = preset_skip_keys(current);
    let mut merged = if current.is_object() {
        current.clone()
    } else {
        serde_json::json!({})
    };
    if let Some(target) = merged.as_object_mut() {
        for (key, value) in preset_settings {
            if skip.iter().any(|s| s == key) {
                continue;
            }
            target.insert(key.clone(), value.clone());
        }
    }
    merged
}

fn presets_path(app: &AppHandle) -> Option<PathBuf> {
    let folder = config_folder(app)?;
    Some(folder.join("presets.json"))
}

fn read_presets(app: &AppHandle) -> serde_json::Value {
    presets_path(app)
        .and_then(|path| read_json_file(&path))
        .unwrap_or_else(|| serde_json::json!({}))
}

// The first time the app runs, start with three presets that each hold the
// current settings, so the hotkeys do something sensible straight away.
fn ensure_presets_file(app: &AppHandle) {
    let path = match presets_path(app) {
        Some(path) => path,
        None => return,
    };
    if path.exists() {
        return;
    }
    let snapshot = read_settings(app);
    let mut presets: Vec<serde_json::Value> = Vec::new();
    for n in 1..=3 {
        presets.push(serde_json::json!({
            "id": format!("p{n}"),
            "name": format!("Preset {n}"),
            "hotkey": format!("Ctrl+Alt+{n}"),
            "osc": "",
            "settings": snapshot.clone(),
        }));
    }
    let file = serde_json::json!({ "version": 1, "activeId": "", "presets": presets });
    let _ = write_json_file(&path, &file);
}

// Puts a preset's settings in place of the current ones.
fn apply_preset(app: &AppHandle, preset: &serde_json::Value) {
    let current = read_settings(app);
    let settings = match preset.get("settings").and_then(|v| v.as_object()) {
        Some(source) => merge_preset_settings(&current, source),
        None => current,
    };
    if let Some(path) = settings_path(app) {
        let _ = write_json_file(&path, &settings);
    }

    // "settings-changed" updates the teleprompter. "settings-replaced"
    // updates the settings window, if it is open.
    let _ = app.emit("settings-changed", settings.clone());
    let _ = app.emit("settings-replaced", settings);

    let name = preset
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Preset")
        .to_string();
    let _ = app.emit("preset-applied", name);

    // Remember which preset was loaded last.
    if let Some(id) = preset.get("id").and_then(|v| v.as_str()) {
        let mut file = read_presets(app);
        if let Some(object) = file.as_object_mut() {
            object.insert("activeId".to_string(), serde_json::json!(id));
        }
        if let Some(path) = presets_path(app) {
            let _ = write_json_file(&path, &file);
        }
        let _ = app.emit("presets-active", id.to_string());
    }

    // A preset can change how the window or the hotkeys behave.
    apply_settings_effects(app);
}

// Finds the first preset (and its position, counting from 0) that passes a test.
fn find_preset<F>(app: &AppHandle, test: F) -> Option<serde_json::Value>
where
    F: Fn(usize, &serde_json::Value) -> bool,
{
    let file = read_presets(app);
    let list = file.get("presets")?.as_array()?;
    for (index, preset) in list.iter().enumerate() {
        if test(index, preset) {
            return Some(preset.clone());
        }
    }
    None
}

fn apply_preset_by_id(app: &AppHandle, id: &str) {
    let found = find_preset(app, |_, preset| {
        preset.get("id").and_then(|v| v.as_str()) == Some(id)
    });
    match found {
        Some(preset) => apply_preset(app, &preset),
        None => eprintln!("presets: no preset with id {id}"),
    }
}

// Loads preset number N, counting from 1 (as in /prompter/preset 3).
fn apply_preset_by_number(app: &AppHandle, number: i64) {
    if number < 1 {
        return;
    }
    let wanted = (number - 1) as usize;
    match find_preset(app, |index, _| index == wanted) {
        Some(preset) => apply_preset(app, &preset),
        None => eprintln!("presets: there is no preset number {number}"),
    }
}

// Loads the preset that has this OSC address. Returns false if none does.
fn apply_preset_by_osc(app: &AppHandle, address: &str) -> bool {
    let found = find_preset(app, |_, preset| {
        preset.get("osc").and_then(|v| v.as_str()) == Some(address)
    });
    match found {
        Some(preset) => {
            apply_preset(app, &preset);
            true
        }
        None => false,
    }
}

#[tauri::command]
fn get_presets(app: AppHandle) -> serde_json::Value {
    ensure_presets_file(&app);
    read_presets(&app)
}

// Saves the whole preset list. Returns a list of problems with the
// hotkeys, such as a key combination another program already uses.
#[tauri::command]
fn save_presets(app: AppHandle, presets: serde_json::Value) -> Result<Vec<String>, String> {
    let path = presets_path(&app).ok_or("could not find the config folder")?;
    write_json_file(&path, &presets)?;
    // Tells the teleprompter window to re-read the preset names.
    let _ = app.emit("presets-changed", ());
    sync_hotkeys(&app);
    Ok(lock(&HOTKEY_WARNINGS).clone())
}

#[tauri::command]
fn load_preset(app: AppHandle, id: String) {
    apply_preset_by_id(&app, &id);
}

// ---------------------------------------------------------------------
// Hotkeys that can change while the app runs
//
// The clicker button and the preset hotkeys come from the settings and
// the preset list, so they are registered again whenever those change.
// ---------------------------------------------------------------------

// BEGIN KEYBIND HELPERS
// Every keyboard shortcut that can be changed in the settings:
// (action, standard key, name shown in the settings).
// The action is a command that send_control understands.
const KEYBINDS: [(&str, &str, &str); 15] = [
    ("toggle", "Ctrl+Alt+Space", "Play or pause scrolling"),
    ("faster", "Ctrl+Alt+Equal", "Faster"),
    ("slower", "Ctrl+Alt+Minus", "Slower"),
    ("up", "Ctrl+Alt+ArrowUp", "Nudge the text up (hold to repeat)"),
    ("down", "Ctrl+Alt+ArrowDown", "Nudge the text down (hold to repeat)"),
    ("top", "Ctrl+Alt+Home", "Back to the top of the notes"),
    ("slide:previous", "Ctrl+Alt+ArrowLeft", "Previous slide"),
    ("slide:next", "Ctrl+Alt+ArrowRight", "Next slide"),
    ("text:bigger", "Ctrl+Alt+BracketRight", "Bigger text"),
    ("text:smaller", "Ctrl+Alt+BracketLeft", "Smaller text"),
    ("ontop", "Ctrl+Alt+T", "Keep on top on or off"),
    ("settings", "Ctrl+Alt+S", "Open or close the settings"),
    ("bar", "Ctrl+Alt+H", "Show or hide the top bar"),
    ("fullscreen", "Ctrl+Alt+F", "Full screen on or off"),
    ("voice", "Ctrl+Alt+V", "Pause or resume voice follow"),
];

// The key for every action: the one saved in the settings, or the standard
// one. An empty text means "no key".
fn keybind_choices(settings: &serde_json::Value) -> Vec<(&'static str, String)> {
    let saved = settings.get("keybinds").and_then(|v| v.as_object());
    // Older settings had one switch for the two slide keys.
    let slide_keys_off = settings.get("slideHotkeys").and_then(|v| v.as_bool()) == Some(false);

    KEYBINDS
        .iter()
        .map(|(id, standard, _name)| {
            let chosen = saved.and_then(|map| map.get(*id)).and_then(|v| v.as_str());
            let key = match chosen {
                Some(text) => text.trim().to_string(),
                None if slide_keys_off && id.starts_with("slide:") => String::new(),
                None => standard.to_string(),
            };
            (*id, key)
        })
        .collect()
}

// The key chosen for one action ("" if it has none).
fn keybind_accelerator(settings: &serde_json::Value, id: &str) -> String {
    keybind_choices(settings)
        .into_iter()
        .find(|(action, _)| *action == id)
        .map(|(_, key)| key)
        .unwrap_or_default()
}

fn keybind_name(action: &str) -> String {
    if action == "clicker" {
        return "Clicker button".to_string();
    }
    if action.starts_with("preset:") {
        return "A preset's hotkey".to_string();
    }
    let id = action.strip_prefix("command:").unwrap_or(action);
    KEYBINDS
        .iter()
        .find(|(known, _, _)| *known == id)
        .map(|(_, _, name)| name.to_string())
        .unwrap_or_else(|| id.to_string())
}

// The Windows key codes behind a shortcut such as "Ctrl+Alt+ArrowUp", used
// to see whether it is still held down. None if a part is not recognised.
fn virtual_keys_for(accelerator: &str) -> Option<Vec<i32>> {
    let mut codes: Vec<i32> = Vec::new();
    let parts: Vec<&str> = accelerator.split('+').map(|p| p.trim()).collect();
    if parts.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    for part in &parts {
        let lower = part.to_ascii_lowercase();
        let code = match lower.as_str() {
            "ctrl" | "control" => 0x11,
            "alt" | "option" => 0x12,
            "shift" => 0x10,
            "super" | "win" | "meta" | "cmd" | "command" => 0x5B,
            "arrowup" | "up" => 0x26,
            "arrowdown" | "down" => 0x28,
            "arrowleft" | "left" => 0x25,
            "arrowright" | "right" => 0x27,
            "space" => 0x20,
            "home" => 0x24,
            "end" => 0x23,
            "pageup" => 0x21,
            "pagedown" => 0x22,
            "insert" => 0x2D,
            "delete" => 0x2E,
            "enter" | "return" => 0x0D,
            "tab" => 0x09,
            "minus" => 0xBD,
            "equal" => 0xBB,
            "comma" => 0xBC,
            "period" => 0xBE,
            "slash" => 0xBF,
            "backslash" => 0xDC,
            "semicolon" => 0xBA,
            "quote" => 0xDE,
            "bracketleft" => 0xDB,
            "bracketright" => 0xDD,
            "backquote" => 0xC0,
            other => {
                let bytes = other.as_bytes();
                if bytes.len() == 1 && bytes[0].is_ascii_lowercase() {
                    bytes[0].to_ascii_uppercase() as i32
                } else if bytes.len() == 1 && bytes[0].is_ascii_digit() {
                    bytes[0] as i32
                } else if let Some(n) = other.strip_prefix("numpad").and_then(|n| n.parse::<i32>().ok()) {
                    if !(0..=9).contains(&n) {
                        return None;
                    }
                    0x60 + n
                } else if let Some(n) = other.strip_prefix('f').and_then(|n| n.parse::<i32>().ok()) {
                    if !(1..=24).contains(&n) {
                        return None;
                    }
                    0x6F + n
                } else {
                    return None;
                }
            }
        };
        codes.push(code);
    }
    Some(codes)
}
// END KEYBIND HELPERS

// The hotkeys currently registered, and what each one does.
// An action is "clicker", "preset:<id>" or "command:<name>".
static DYNAMIC_KEYS: Mutex<Vec<(Shortcut, String)>> = Mutex::new(Vec::new());

// What was asked for last time, so nothing is re-registered needlessly.
static LAST_DESIRED: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);

// Problems from the last time hotkeys were registered.
static HOTKEY_WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

// While you choose a key in the settings window, all hotkeys are switched
// off, so the key you press reaches the window instead of triggering them.
static HOTKEYS_PAUSED: AtomicBool = AtomicBool::new(false);

// How quickly a second press must follow the first, in milliseconds.
static CLICKER_WINDOW_MS: AtomicU64 = AtomicU64::new(250);

// The hotkeys the settings and the preset list ask for, as (key, action).
fn desired_dynamic_hotkeys(app: &AppHandle) -> Vec<(String, String)> {
    let mut wanted: Vec<(String, String)> = Vec::new();

    let settings = read_settings(app);

    if let Some(ms) = settings.get("nudgeRepeatMs").and_then(|v| v.as_f64()) {
        NUDGE_REPEAT_MS.store(ms.max(0.0) as u64, Ordering::SeqCst);
    }
    if let Some(ms) = settings.get("clickerDoubleMs").and_then(|v| v.as_f64()) {
        CLICKER_WINDOW_MS.store(ms.max(0.0) as u64, Ordering::SeqCst);
    }

    // A master switch: with it off, this laptop registers no keyboard
    // shortcuts at all (handy when two copies of the app run on one computer).
    if settings.get("hotkeysEnabled").and_then(|v| v.as_bool()) == Some(false) {
        return wanted;
    }

    let clicker_on = settings
        .get("clickerEnabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if clicker_on {
        let key = settings
            .get("clickerKey")
            .and_then(|v| v.as_str())
            .unwrap_or("F24")
            .trim()
            .to_string();
        if !key.is_empty() {
            wanted.push((key, "clicker".to_string()));
        }
    }

    for (id, key) in keybind_choices(&settings) {
        if !key.is_empty() {
            wanted.push((key, format!("command:{id}")));
        }
    }

    let presets = read_presets(app);
    if let Some(list) = presets.get("presets").and_then(|v| v.as_array()) {
        for preset in list {
            let id = preset.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let key = preset
                .get("hotkey")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !id.is_empty() && !key.is_empty() {
                wanted.push((key.to_string(), format!("preset:{id}")));
            }
        }
    }
    wanted
}

// Makes the registered hotkeys match the settings and the preset list.
fn sync_hotkeys(app: &AppHandle) {
    if HOTKEYS_PAUSED.load(Ordering::SeqCst) {
        return;
    }
    let wanted = desired_dynamic_hotkeys(app);
    if lock(&LAST_DESIRED).as_ref() == Some(&wanted) {
        return;
    }

    let shortcuts = app.global_shortcut();
    let mut registered = lock(&DYNAMIC_KEYS);
    for (shortcut, _) in registered.drain(..) {
        let _ = shortcuts.unregister(shortcut);
    }

    let mut warnings: Vec<String> = Vec::new();
    for (text, action) in &wanted {
        let name = keybind_name(action);
        match text.parse::<Shortcut>() {
            Ok(shortcut) => {
                // Two actions on one key: the first one keeps it.
                if let Some((_, first)) = registered.iter().find(|(s, _)| *s == shortcut) {
                    warnings.push(format!(
                        "{text} is used for both \"{}\" and \"{name}\". Only the first works.",
                        keybind_name(first)
                    ));
                    continue;
                }
                match shortcuts.register(shortcut.clone()) {
                    Ok(()) => registered.push((shortcut, action.clone())),
                    Err(e) => warnings.push(format!(
                        "{text} (\"{name}\"): another program is probably using it ({e})"
                    )),
                }
            }
            Err(e) => warnings.push(format!("{text} (\"{name}\"): not a valid key combination ({e})")),
        }
    }
    drop(registered);

    *lock(&HOTKEY_WARNINGS) = warnings;
    *lock(&LAST_DESIRED) = Some(wanted);
}

fn pause_hotkeys(app: &AppHandle) {
    HOTKEYS_PAUSED.store(true, Ordering::SeqCst);
    let _ = app.global_shortcut().unregister_all();
    lock(&DYNAMIC_KEYS).clear();
    *lock(&LAST_DESIRED) = None;
}

fn resume_hotkeys(app: &AppHandle) {
    if !HOTKEYS_PAUSED.swap(false, Ordering::SeqCst) {
        return;
    }
    sync_hotkeys(app);
}

#[tauri::command]
fn set_hotkeys_paused(app: AppHandle, paused: bool) {
    if paused {
        pause_hotkeys(&app);
    } else {
        resume_hotkeys(&app);
    }
}

#[tauri::command]
fn get_hotkey_warnings() -> Vec<String> {
    lock(&HOTKEY_WARNINGS).clone()
}

fn run_dynamic_action(app: &AppHandle, action: &str) {
    if action == "clicker" {
        clicker_press(app);
    } else if let Some(id) = action.strip_prefix("preset:") {
        apply_preset_by_id(app, id);
    } else if let Some(command) = action.strip_prefix("command:") {
        if command == "up" || command == "down" {
            nudge_pressed(app, command);
        } else {
            send_control(app, command);
        }
    }
}

// ---------------------------------------------------------------------
// Clicker button
//
// Rebind a spare button on your clicker (in the clicker's own software)
// to a key nothing else uses, such as F24. Then:
//   one press     scrolls down
//   two presses   scroll up
//   three presses go back to the top
// To tell one press from two, we wait a moment after each press to see
// whether another follows.
// ---------------------------------------------------------------------

// (presses so far, id of the latest press, when the latest press was)
static CLICKER_STATE: Mutex<(u32, u64, Option<Instant>)> = Mutex::new((0, 0, None));

fn clicker_press(app: &AppHandle) {
    let wait = Duration::from_millis(CLICKER_WINDOW_MS.load(Ordering::SeqCst).clamp(100, 1000));

    let press_id = {
        let mut state = lock(&CLICKER_STATE);
        let now = Instant::now();
        // A held key sends a stream of quick repeats. Ignore those.
        if let Some(last) = state.2 {
            if now.duration_since(last) < Duration::from_millis(80) {
                state.2 = Some(now);
                return;
            }
        }
        state.0 += 1;
        state.1 += 1;
        state.2 = Some(now);
        state.1
    };

    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        let presses = {
            let mut state = lock(&CLICKER_STATE);
            // Another press came in while we waited. That one decides.
            if state.1 != press_id {
                return;
            }
            let count = state.0;
            state.0 = 0;
            count
        };
        match presses {
            0 => {}
            1 => send_control(&app, "down"),
            2 => send_control(&app, "up"),
            _ => send_control(&app, "top"),
        }
    });
}

// ---------------------------------------------------------------------
// Export and import
//
// "settings" is the current settings. "presets" is the whole preset list.
// Both are saved as plain JSON files that you can keep, share or edit.
// ---------------------------------------------------------------------

#[tauri::command]
async fn export_json(app: AppHandle, kind: String) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;

    let (value, file_name) = match kind.as_str() {
        "settings" => (read_settings(&app), "teleprompter-settings.json"),
        "presets" => (read_presets(&app), "teleprompter-presets.json"),
        "keybinds" => {
            let settings = read_settings(&app);
            let mut map = serde_json::Map::new();
            for (id, key) in keybind_choices(&settings) {
                map.insert(id.to_string(), serde_json::Value::String(key));
            }
            (
                serde_json::json!({ "type": "openprompterppt-keybinds", "keybinds": map }),
                "teleprompter-keys.json",
            )
        }
        _ => return Err("unknown kind of file".to_string()),
    };
    let picked = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .set_file_name(file_name)
        .blocking_save_file();
    let path = match picked {
        Some(chosen) => chosen.into_path().map_err(|e| e.to_string())?,
        None => return Ok("Cancelled".to_string()),
    };
    write_json_file(&path, &value)?;
    Ok(format!("Saved {}", path.display()))
}

#[tauri::command]
async fn import_json(app: AppHandle, kind: String) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;

    let picked = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .blocking_pick_file();
    let path = match picked {
        Some(chosen) => chosen.into_path().map_err(|e| e.to_string())?,
        None => return Ok("Cancelled".to_string()),
    };
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "That file is not valid JSON".to_string())?;

    match kind.as_str() {
        "settings" => {
            if !value.is_object() {
                return Err("That does not look like a settings file".to_string());
            }
            let target = settings_path(&app).ok_or("could not find the config folder")?;
            write_json_file(&target, &value)?;
            let _ = app.emit("settings-changed", value.clone());
            let _ = app.emit("settings-replaced", value);
            apply_settings_effects(&app);
            Ok("Settings imported".to_string())
        }
        "presets" => {
            let count = value
                .get("presets")
                .and_then(|v| v.as_array())
                .map(|list| list.len());
            match count {
                None => return Err("That does not look like a presets file".to_string()),
                Some(n) if n > 100 => return Err("A presets file can hold up to 100".to_string()),
                Some(_) => {}
            }
            let target = presets_path(&app).ok_or("could not find the config folder")?;
            write_json_file(&target, &value)?;
            let _ = app.emit("presets-replaced", value);
            sync_hotkeys(&app);
            Ok("Presets imported".to_string())
        }
        "keybinds" => {
            let incoming = value
                .get("keybinds")
                .and_then(|v| v.as_object())
                .ok_or("That does not look like a shortcuts file")?;
            let mut accepted = serde_json::Map::new();
            let mut skipped = 0;
            for (id, _, _) in KEYBINDS.iter() {
                if let Some(text) = incoming.get(*id).and_then(|v| v.as_str()) {
                    let text = text.trim();
                    if text.is_empty() || text.parse::<Shortcut>().is_ok() {
                        accepted.insert(id.to_string(), serde_json::Value::String(text.to_string()));
                    } else {
                        skipped += 1;
                    }
                }
            }
            let count = accepted.len();
            update_setting(&app, "keybinds", serde_json::Value::Object(accepted));
            apply_settings_effects(&app);
            if skipped > 0 {
                Ok(format!("Imported {count} shortcuts ({skipped} were not valid and were left out)"))
            } else {
                Ok(format!("Imported {count} shortcuts"))
            }
        }
        _ => Err("unknown kind of file".to_string()),
    }
}

// ---------------------------------------------------------------------
// Controls
//
// Every way of controlling the teleprompter (hotkeys, OSC, and later a
// browser remote) goes through send_control. Most commands are passed
// on to the page, which does the scrolling. A few are handled here
// because they change the windows themselves.
//
// Commands: toggle, play, pause, faster, slower, up, down, top,
//           speed:N (N = 1 to 30), ontop, ontop:on, ontop:off, settings,
//           bar (show or hide the top bar),
//           slide:next, slide:previous, slide:goto:N (these go to PowerPoint)
// ---------------------------------------------------------------------

static ON_TOP: AtomicBool = AtomicBool::new(true);

// Opens or closes a Word / PDF script (a Companion button). A display laptop
// asks the host, which has the files.
fn document_control(app: &AppHandle, command: &str) {
    if network::is_display() {
        if !network::send_command(command) {
            let _ = app.emit(
                "document-message",
                serde_json::json!({ "text": "Not connected to the host laptop", "error": true }),
            );
        }
        return;
    }
    docsource::run_command(app, command);
}

fn send_control(app: &AppHandle, command: &str) {
    // Slide commands go to PowerPoint, through the bridge.
    // "slide:goto:5" becomes the bridge command "goto 5".
    if let Some(rest) = command.strip_prefix("slide:") {
        if docsource::is_open() {
            // A document has no slides to move between.
            return;
        }
        if network::is_display() {
            // This laptop has no PowerPoint. The host laptop does the work.
            network::send_command(command);
        } else {
            send_to_bridge(&rest.replace(':', " "));
        }
        return;
    }
    if command == "settings" {
        // Opens the settings window, or closes it if it is already open.
        if let Some(window) = app.get_webview_window("settings") {
            let _ = window.close();
        } else {
            open_settings(app);
        }
        return;
    }
    if command == "ontop" || command == "ontop:on" || command == "ontop:off" {
        let new_value = match command {
            "ontop:on" => true,
            "ontop:off" => false,
            _ => !ON_TOP.load(Ordering::SeqCst),
        };
        // Keep on top is a saved setting, so it is remembered, and presets
        // can either share it or keep their own.
        update_setting(app, "keepOnTop", serde_json::json!(new_value));
        apply_window_settings(app);
        return;
    }
    if command == "fullscreen" || command == "fullscreen:on" || command == "fullscreen:off" {
        if let Some(window) = app.get_webview_window("main") {
            let on = match command {
                "fullscreen:on" => true,
                "fullscreen:off" => false,
                _ => !window.is_fullscreen().unwrap_or(false),
            };
            let _ = window.set_fullscreen(on);
        }
        return;
    }
    if let Some(change) = command.strip_prefix("text:") {
        change_text_size(app, change);
        return;
    }
    let _ = app.emit("control", command.to_string());
}

// Changes one setting in the settings file and tells the windows about it.
fn update_setting(app: &AppHandle, key: &str, value: serde_json::Value) {
    let mut settings = read_settings(app);
    if !settings.is_object() {
        settings = serde_json::json!({});
    }
    if let Some(object) = settings.as_object_mut() {
        object.insert(key.to_string(), value);
    }
    if let Some(path) = settings_path(app) {
        let _ = write_json_file(&path, &settings);
    }
    let _ = app.emit("settings-changed", settings.clone());
    let _ = app.emit("settings-replaced", settings);
}

// Makes the teleprompter window match the settings (for now, keep on top).
fn apply_window_settings(app: &AppHandle) {
    let settings = read_settings(app);
    let want = settings
        .get("keepOnTop")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if ON_TOP.swap(want, Ordering::SeqCst) != want {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_always_on_top(want);
        }
        let _ = app.emit("ontop", want);
    }
    // Windows hides content-protected windows from screenshots, recordings
    // and screen sharing. Off by default, so the notes stay private.
    let protect = !allow_capture(&settings);
    for label in ["main", "settings"] {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.set_content_protected(protect);
        }
    }
}

fn allow_capture(settings: &serde_json::Value) -> bool {
    settings
        .get("allowCapture")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

// Run whenever the settings change.
fn apply_settings_effects(app: &AppHandle) {
    apply_window_settings(app);
    sync_hotkeys(app);
}

// ---------------------------------------------------------------------
// Text size (Ctrl+Alt+] and Ctrl+Alt+[, and /prompter/text/...)
// ---------------------------------------------------------------------

const TEXT_SIZE_STEP: f64 = 2.0;
const MIN_TEXT_SIZE: f64 = 16.0;
const MAX_TEXT_SIZE: f64 = 120.0;

// The text size after a change: "bigger", "smaller" or "size:40".
fn text_size_after(current: f64, change: &str) -> f64 {
    let wanted = match change {
        "bigger" => current + TEXT_SIZE_STEP,
        "smaller" => current - TEXT_SIZE_STEP,
        other => match other.strip_prefix("size:").and_then(|n| n.parse::<f64>().ok()) {
            Some(size) => size,
            None => current,
        },
    };
    wanted.round().clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
}

fn change_text_size(app: &AppHandle, change: &str) {
    let settings = read_settings(app);
    let current = settings
        .get("fontSize")
        .and_then(|v| v.as_f64())
        .unwrap_or(32.0);
    let new_size = text_size_after(current, change);
    if (new_size - current).abs() > f64::EPSILON {
        update_setting(app, "fontSize", serde_json::json!(new_size));
    }
    let _ = app.emit("toast", format!("Text size {}", new_size as i64));
}

// ---------------------------------------------------------------------
// Holding a nudge key
//
// Hold Ctrl+Alt+Up or Ctrl+Alt+Down and the nudge repeats until you let
// go, so there is no need to tap the key again and again. Whether the
// keys are still held is asked of Windows directly.
// ---------------------------------------------------------------------

static NUDGE_UP_ACTIVE: AtomicBool = AtomicBool::new(false);
static NUDGE_DOWN_ACTIVE: AtomicBool = AtomicBool::new(false);

// How often a held nudge repeats, in milliseconds.
static NUDGE_REPEAT_MS: AtomicU64 = AtomicU64::new(140);

// How long to hold the key before it starts repeating, in milliseconds.
const NUDGE_REPEAT_DELAY_MS: u64 = 350;

#[cfg(windows)]
fn key_is_down(virtual_key: i32) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    // The top bit says the key is down right now.
    unsafe { (GetAsyncKeyState(virtual_key) as u16 & 0x8000) != 0 }
}

// On other systems there is no repeat, only the single nudge.
#[cfg(not(windows))]
fn key_is_down(_virtual_key: i32) -> bool {
    false
}

// Called when the nudge-up or nudge-down key is pressed. "command" is "up"
// or "down". Holding the key repeats the nudge.
fn nudge_pressed(app: &AppHandle, command: &str) {
    let active = if command == "up" {
        &NUDGE_UP_ACTIVE
    } else {
        &NUDGE_DOWN_ACTIVE
    };
    // The keys that make up the shortcut, to see whether they are still held.
    // If they can't be worked out, the nudge happens once and does not repeat.
    let held_keys = virtual_keys_for(&keybind_accelerator(&read_settings(app), command));

    // While a repeat is running, ignore the extra presses that Windows
    // itself makes when a key is held.
    if active.swap(true, Ordering::SeqCst) {
        return;
    }
    send_control(app, command);

    let app = app.clone();
    let command = command.to_string();
    std::thread::spawn(move || {
        let held = || match &held_keys {
            Some(keys) => keys.iter().all(|key| key_is_down(*key)),
            None => false,
        };

        // Wait before repeating, giving up at once if the key is let go.
        let mut waited = 0;
        while waited < NUDGE_REPEAT_DELAY_MS {
            if !held() {
                active.store(false, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
            waited += 20;
        }

        while held() {
            send_control(&app, &command);
            let wait = NUDGE_REPEAT_MS.load(Ordering::SeqCst).clamp(40, 1000);
            std::thread::sleep(Duration::from_millis(wait));
        }
        active.store(false, Ordering::SeqCst);
    });
}

// ---------------------------------------------------------------------
// Hotkeys
//
// These work even when PowerPoint has the keyboard focus. Which key does
// what is chosen in the settings (see KEYBINDS above); the standard keys all
// use Ctrl+Alt so they never clash with a clicker's arrow or page keys.
// ---------------------------------------------------------------------

fn start_hotkeys(app: &AppHandle) {
    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |handle, shortcut, event| {
            if !matches!(event.state(), ShortcutState::Pressed) {
                return;
            }
            let action = lock(&DYNAMIC_KEYS)
                .iter()
                .find(|entry| entry.0 == *shortcut)
                .map(|entry| entry.1.clone());
            if let Some(action) = action {
                run_dynamic_action(handle, &action);
            }
        })
        .build();

    if let Err(e) = app.plugin(plugin) {
        eprintln!("hotkeys: could not start: {e}");
        return;
    }

    ensure_presets_file(app);
    apply_settings_effects(app);
}

// ---------------------------------------------------------------------
// OSC remote control (for Bitfocus Companion and other OSC senders)
//
// Listens for OSC messages over UDP on the port below, from this
// computer or from other computers on the network.
//
//   /prompter/toggle        play or pause
//   /prompter/play          start scrolling
//   /prompter/pause         stop scrolling
//   /prompter/faster        speed up one level
//   /prompter/slower        slow down one level
//   /prompter/speed 8       set the speed level (1 to 30)
//   /prompter/up            nudge the text up
//   /prompter/down          nudge the text down
//   /prompter/top           back to the top of the notes
//   /prompter/bar           show or hide the top bar
//   /prompter/settings      open the settings window
//   /prompter/next          next slide (or the next click, like a clicker)
//   /prompter/previous      previous slide (or the previous click)
//   /prompter/goto 5        jump to slide 5
//   /prompter/voice         pause or resume voice follow
//   /prompter/voice 1       resume voice follow (0 = pause)
//   /prompter/ontop         toggle keep-on-top
//   /prompter/ontop 1       keep-on-top on (0 = off)
//   /prompter/text/bigger   make the text bigger
//   /prompter/text/smaller  make the text smaller
//   /prompter/text/size 40  set the text size
//   /prompter/fullscreen    toggle full screen (1 = on, 0 = off)
//   /prompter/preset/3      load preset number 3 (best for Companion: just
//                           the path, no argument needed)
//   /prompter/preset 3      the same, with the 3 sent as an argument
//                           (a 3 typed into the path after a space works too)
//   anything you type in a preset's OSC address box loads that preset
//   /prompter/subscribe     send status back to whoever sent this (the
//                           Companion module sends it every few seconds).
//                           An optional number argument is the port to
//                           reply to; otherwise the sender's own port.
//   /prompter/unsubscribe   stop sending status to the sender
//
// Status goes back as /opppt/status with one argument: a JSON text with
// playing, speed, slide, total, voice and so on. It is sent when something
// changes, and in reply to each /prompter/subscribe.
//
// For the action commands, a number argument of 0 is treated as a
// button release and ignored, because some controllers send 1 when a
// button goes down and 0 when it comes back up.
// ---------------------------------------------------------------------

const DEFAULT_OSC_PORT: u16 = 9000;

// The first argument of an OSC message as a number, if it has one.
fn first_number(args: &[OscType]) -> Option<f64> {
    match args.first()? {
        OscType::Int(v) => Some(*v as f64),
        OscType::Float(v) => Some(*v as f64),
        OscType::Double(v) => Some(*v),
        OscType::Long(v) => Some(*v as f64),
        OscType::Bool(v) => Some(if *v { 1.0 } else { 0.0 }),
        _ => None,
    }
}

// Works out which preset an OSC message asks for, from the part of the
// address after "preset". A 0 means a button was released, so it asks for
// nothing.
fn preset_number_from_osc(rest: &str, value: Option<f64>) -> Option<i64> {
    let digits = rest.trim_matches(|c: char| c == '/' || c == ' ' || c == '-' || c == '_');
    if digits.is_empty() {
        // No number in the address, so it should come as the argument.
        let v = value?;
        if v == 0.0 {
            return None;
        }
        return Some(v.round() as i64);
    }
    if value == Some(0.0) {
        return None;
    }
    digits.parse::<i64>().ok()
}

// ---- Status sent back to remote controllers (Companion) ----

// The socket OSC arrives on, kept so that replies come from the same port.
static OSC_SOCKET: Mutex<Option<UdpSocket>> = Mutex::new(None);
// The latest status from the page, as JSON text.
static REMOTE_STATUS: Mutex<String> = Mutex::new(String::new());
// Who asked for status, and when they last asked. They are dropped if they
// stop asking, so a closed Companion is not sent to forever.
static SUBSCRIBERS: Mutex<Vec<(SocketAddr, Instant)>> = Mutex::new(Vec::new());
const SUBSCRIBER_TIMEOUT: Duration = Duration::from_secs(15);

// The page's status, with the things only this side knows added in.
fn full_remote_status(app: &AppHandle) -> String {
    let raw = REMOTE_STATUS.lock().map(|s| s.clone()).unwrap_or_default();
    let mut status: serde_json::Value =
        serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(object) = status.as_object_mut() {
        let fullscreen = app
            .get_webview_window("main")
            .and_then(|w| w.is_fullscreen().ok())
            .unwrap_or(false);
        object.insert("fullscreen".into(), serde_json::json!(fullscreen));
        object.insert("onTop".into(), serde_json::json!(ON_TOP.load(Ordering::SeqCst)));
        object.insert(
            "settingsOpen".into(),
            serde_json::json!(app.get_webview_window("settings").is_some()),
        );
        let role = if network::is_display() { "display" } else { "host" };
        object.insert("role".into(), serde_json::json!(role));
        object.insert(
            "version".into(),
            serde_json::json!(app.package_info().version.to_string()),
        );
    }
    status.to_string()
}

fn send_status_to(socket: &UdpSocket, target: SocketAddr, status: &str) {
    let packet = OscPacket::Message(OscMessage {
        addr: "/opppt/status".to_string(),
        args: vec![OscType::String(status.to_string())],
    });
    if let Ok(bytes) = rosc::encoder::encode(&packet) {
        let _ = socket.send_to(&bytes, target);
    }
}

// Sends the status to everyone who has asked for it recently.
fn broadcast_remote_status(app: &AppHandle) {
    let targets: Vec<SocketAddr> = match SUBSCRIBERS.lock() {
        Ok(mut list) => {
            list.retain(|(_, seen)| seen.elapsed() < SUBSCRIBER_TIMEOUT);
            list.iter().map(|(addr, _)| *addr).collect()
        }
        Err(_) => return,
    };
    if targets.is_empty() {
        return;
    }
    let status = full_remote_status(app);
    if let Ok(socket) = OSC_SOCKET.lock() {
        if let Some(socket) = socket.as_ref() {
            for target in targets {
                send_status_to(socket, target, &status);
            }
        }
    }
}

// Reports the status a little later, for changes the page cannot see
// (full screen, the settings window) that take a moment to happen.
fn broadcast_remote_status_soon(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        broadcast_remote_status(&app);
    });
}

// The page calls this whenever its status changes.
#[tauri::command]
fn set_remote_status(app: AppHandle, status: String) {
    if let Ok(mut current) = REMOTE_STATUS.lock() {
        if *current == status {
            return;
        }
        *current = status;
    }
    broadcast_remote_status(&app);
}

// Where to reply: the sender, or another port on the sender's computer.
fn reply_target(sender: SocketAddr, reply_port: Option<f64>) -> SocketAddr {
    let mut target = sender;
    if let Some(port) = reply_port.filter(|p| *p >= 1.0 && *p <= 65535.0) {
        target.set_port(port as u16);
    }
    target
}

fn subscribe_remote(app: &AppHandle, sender: SocketAddr, reply_port: Option<f64>) {
    let target = reply_target(sender, reply_port);
    if let Ok(mut list) = SUBSCRIBERS.lock() {
        list.retain(|(addr, seen)| *addr != target && seen.elapsed() < SUBSCRIBER_TIMEOUT);
        list.push((target, Instant::now()));
    }
    let status = full_remote_status(app);
    if let Ok(socket) = OSC_SOCKET.lock() {
        if let Some(socket) = socket.as_ref() {
            send_status_to(socket, target, &status);
        }
    }
}

fn unsubscribe_remote(sender: SocketAddr, reply_port: Option<f64>) {
    let target = reply_target(sender, reply_port);
    if let Ok(mut list) = SUBSCRIBERS.lock() {
        list.retain(|(addr, _)| *addr != target);
    }
}

fn handle_osc_message(app: &AppHandle, message: &OscMessage, sender: SocketAddr) {
    // A preset can have an OSC address of its own. A 0 means a button release.
    if first_number(&message.args) != Some(0.0) && apply_preset_by_osc(app, &message.addr) {
        return;
    }

    let address = message.addr.trim_end_matches('/');
    let name = match address.strip_prefix("/prompter/") {
        Some(name) => name,
        None => {
            eprintln!("osc: ignored message to {}", message.addr);
            return;
        }
    };
    let value = first_number(&message.args);

    if name == "subscribe" {
        subscribe_remote(app, sender, value);
        return;
    }
    if name == "unsubscribe" {
        unsubscribe_remote(sender, value);
        return;
    }

    // Loading a preset: /prompter/preset/3, /prompter/preset 3 and
    // /prompter/preset with a 3 as the argument all mean preset number 3.
    if let Some(rest) = name.strip_prefix("preset") {
        if let Some(number) = preset_number_from_osc(rest, value) {
            apply_preset_by_number(app, number);
        }
        return;
    }

    match name {
        "toggle" | "play" | "pause" | "faster" | "slower" | "up" | "down" | "top"
        | "bar" | "settings" | "next" | "previous" | "text/bigger" | "text/smaller" => {
            // A 0 means the button was released, so do nothing.
            if value == Some(0.0) {
                return;
            }
            match name {
                "next" => send_control(app, "slide:next"),
                "previous" => send_control(app, "slide:previous"),
                "text/bigger" => send_control(app, "text:bigger"),
                "text/smaller" => send_control(app, "text:smaller"),
                "settings" => {
                    send_control(app, name);
                    broadcast_remote_status_soon(app);
                }
                _ => send_control(app, name),
            }
        }
        "goto" => {
            if let Some(v) = value {
                send_control(app, &format!("slide:goto:{}", v.round() as i32));
            }
        }
        // Word / PDF scripts: /prompter/document/close, /prompter/document/toggle,
        // and /prompter/document/recent 2 (or /prompter/document/recent/2).
        "document/close" | "document/toggle" => {
            if value != Some(0.0) {
                document_control(app, &name.replace('/', ":"));
            }
        }
        _ if name.starts_with("document/recent") => {
            if value == Some(0.0) && name == "document/recent" {
                return;
            }
            let number = match name.strip_prefix("document/recent/") {
                Some(rest) => rest.parse::<u32>().ok(),
                None if name == "document/recent" => Some(value.map(|v| v.round() as u32).unwrap_or(1)),
                None => None,
            };
            match number {
                Some(n) if n >= 1 => document_control(app, &format!("document:recent:{n}")),
                _ => eprintln!("osc: unknown command {}", message.addr),
            }
        }
        "ontop" => {
            match value {
                Some(v) if v >= 0.5 => send_control(app, "ontop:on"),
                Some(_) => send_control(app, "ontop:off"),
                None => send_control(app, "ontop"),
            }
            broadcast_remote_status_soon(app);
        }
        "text/size" => {
            if let Some(v) = value {
                send_control(app, &format!("text:size:{}", v.round() as i64));
            }
        }
        "fullscreen" => {
            match value {
                Some(v) if v >= 0.5 => send_control(app, "fullscreen:on"),
                Some(_) => send_control(app, "fullscreen:off"),
                None => send_control(app, "fullscreen"),
            }
            broadcast_remote_status_soon(app);
        }
        "voice" => match value {
            Some(v) if v >= 0.5 => send_control(app, "voice:on"),
            Some(_) => send_control(app, "voice:off"),
            None => send_control(app, "voice"),
        },
        "speed" => {
            if let Some(v) = value {
                send_control(app, &format!("speed:{}", v.round() as i32));
            }
        }
        _ => eprintln!("osc: unknown command {}", message.addr),
    }
}

// A packet is either one message or a bundle of them.
fn handle_osc_packet(app: &AppHandle, packet: &OscPacket, sender: SocketAddr) {
    match packet {
        OscPacket::Message(message) => handle_osc_message(app, message, sender),
        OscPacket::Bundle(bundle) => {
            for inner in &bundle.content {
                handle_osc_packet(app, inner, sender);
            }
        }
    }
}

fn start_osc(app: AppHandle) {
    // The port can be changed in the settings (it takes effect after a restart).
    let osc_port = read_settings(&app)
        .get("oscPort")
        .and_then(|v| v.as_f64())
        .filter(|p| *p >= 1024.0 && *p <= 65535.0)
        .map(|p| p as u16)
        .unwrap_or(DEFAULT_OSC_PORT);
    std::thread::spawn(move || {
        let socket = match UdpSocket::bind(("0.0.0.0", osc_port)) {
            Ok(socket) => socket,
            Err(e) => {
                eprintln!("osc: could not listen on port {osc_port}: {e}");
                return;
            }
        };
        eprintln!("osc: listening on port {osc_port}");
        if let Ok(copy) = socket.try_clone() {
            if let Ok(mut slot) = OSC_SOCKET.lock() {
                *slot = Some(copy);
            }
        }

        let mut buffer = [0u8; 2048];
        loop {
            let (size, sender) = match socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            if let Ok((_rest, packet)) = rosc::decoder::decode_udp(&buffer[..size]) {
                handle_osc_packet(&app, &packet, sender);
            }
        }
    });
}

// ---------------------------------------------------------------------
// PowerPoint bridge
//
// The bridge is a small program that talks to PowerPoint. This code starts
// it, passes its messages on to the page, and sends it commands such as
// "next". If the bridge stops for any reason, it is started again.
// ---------------------------------------------------------------------

// The running bridge, kept so that commands can be sent to it.
static BRIDGE: Mutex<Option<CommandChild>> = Mutex::new(None);

// Sends one command line to the bridge, such as "next" or "goto 5".
fn send_to_bridge(line: &str) {
    if let Ok(mut bridge) = BRIDGE.lock() {
        if let Some(child) = bridge.as_mut() {
            let _ = child.write(format!("{line}\n").as_bytes());
        }
    }
}

// Starts the bridge and passes on its messages until it stops.
fn run_bridge_once(app: &AppHandle) {
    let command = match app.shell().sidecar("ppt-bridge") {
        // Pass our own process number so the bridge quits when we do.
        Ok(cmd) => cmd.args([std::process::id().to_string()]),
        Err(e) => {
            eprintln!("bridge: could not find sidecar: {e}");
            return;
        }
    };
    let (mut rx, child) = match command.spawn() {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("bridge: could not start: {e}");
            return;
        }
    };

    if let Ok(mut bridge) = BRIDGE.lock() {
        *bridge = Some(child);
    }

    tauri::async_runtime::block_on(async {
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stdout(line) => {
                    let text = String::from_utf8_lossy(&line).trim().to_string();
                    // While a document is open, PowerPoint's lines are held back.
                    if !text.is_empty() && docsource::bridge_line(&text) {
                        // A host laptop also passes this on to its displays.
                        network::broadcast(&text);
                        let _ = app.emit("bridge-event", text);
                    }
                }
                CommandEvent::Terminated(_) => break,
                _ => {}
            }
        }
    });

    if let Ok(mut bridge) = BRIDGE.lock() {
        *bridge = None;
    }
}

// Stops the bridge (a display laptop does not run one).
fn stop_bridge() {
    if let Ok(mut bridge) = BRIDGE.lock() {
        if let Some(child) = bridge.take() {
            let _ = child.kill();
        }
    }
}

fn start_bridge(app: AppHandle) {
    std::thread::spawn(move || loop {
        // A display laptop gets its notes from the host, so no bridge here.
        if network::is_display() {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        run_bridge_once(&app);
        if network::is_display() {
            continue;
        }
        // The bridge stopped. Tell the page, wait a moment, then start it again.
        let _ = app.emit(
            "bridge-event",
            r#"{"type":"status","state":"bridge_stopped"}"#.to_string(),
        );
        std::thread::sleep(Duration::from_secs(2));
    });
}

// ---------------------------------------------------------------------
// Two laptops (see network.rs)
// ---------------------------------------------------------------------

fn network_config(app: &AppHandle) -> network::Config {
    let settings = read_settings(app);
    let text = |key: &str| {
        settings
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let port = settings
        .get("networkPort")
        .and_then(|v| v.as_f64())
        .filter(|p| *p >= 1024.0 && *p <= 65535.0)
        .map(|p| p as u16)
        .unwrap_or(network::DEFAULT_PORT);
    let name = match text("deviceName") {
        n if !n.is_empty() => n,
        _ => std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Display".to_string()),
    };
    network::Config {
        role: text("role"),
        port,
        code: text("pairingCode"),
        address: text("hostAddress"),
        name,
    }
}

fn start_network(app: AppHandle) {
    let hooks_app = app.clone();
    let hooks = network::Hooks {
        event: std::sync::Arc::new(move |name, payload| {
            let _ = hooks_app.emit(name, payload.to_string());
        }),
        bridge_command: std::sync::Arc::new(|line| {
            // Slide commands from a display mean nothing while a document is open.
            if !docsource::is_open() {
                send_to_bridge(line)
            }
        }),
        document_command: {
            let app = app.clone();
            std::sync::Arc::new(move |command| docsource::run_command(&app, command))
        },
        stop_bridge: std::sync::Arc::new(stop_bridge),
    };
    let config_app = app.clone();
    network::start(
        hooks,
        std::sync::Arc::new(move || network_config(&config_app)),
    );
}

// The shortcuts that can be changed: id, name and standard key.
#[tauri::command]
fn get_keybinds() -> serde_json::Value {
    serde_json::Value::Array(
        KEYBINDS
            .iter()
            .map(|(id, standard, name)| {
                serde_json::json!({ "id": id, "name": name, "standard": standard })
            })
            .collect(),
    )
}

// What the settings window shows about the two-laptop link.
#[tauri::command]
fn get_network_status() -> String {
    network::status_json()
}

// This laptop's name and address, for the host to read out to the display.
#[tauri::command]
fn get_network_info() -> serde_json::Value {
    serde_json::json!({
        "addresses": network::local_addresses(),
        "name": std::env::var("COMPUTERNAME").unwrap_or_default(),
        "defaultPort": network::DEFAULT_PORT,
    })
}

// ---------------------------------------------------------------------
// Microphone (for voice follow)
// ---------------------------------------------------------------------

fn audio_hooks(app: &AppHandle) -> audio::Hooks {
    let app = app.clone();
    audio::Hooks {
        event: std::sync::Arc::new(move |name, payload| {
            let _ = app.emit(name, payload.to_string());
        }),
    }
}

// The microphones this laptop has. This is async so it runs off the main
// thread, which is where the sound system likes not to be asked.
#[tauri::command]
async fn list_audio_inputs() -> serde_json::Value {
    serde_json::Value::Array(
        audio::list_inputs()
            .into_iter()
            .map(|input| {
                serde_json::json!({ "id": input.id, "name": input.name, "isDefault": input.is_default })
            })
            .collect(),
    )
}

// Starts listening so the settings window can show the level meter.
#[tauri::command]
fn start_audio_test(app: AppHandle, device: String, auto_gain: bool, manual_gain_db: f64) {
    audio::start(
        audio_hooks(&app),
        audio::Settings {
            device,
            auto_gain,
            manual_gain_db: manual_gain_db as f32,
        },
    );
}

#[tauri::command]
fn stop_audio_test() {
    audio::stop();
}

// The settings window says this every couple of seconds while it is watching.
#[tauri::command]
fn audio_keep_alive() {
    audio::keep_alive();
}

#[tauri::command]
fn set_audio_gain(auto_gain: bool, manual_gain_db: f64) {
    audio::set_gain(auto_gain, manual_gain_db as f32);
}

// ---------------------------------------------------------------------
// Voice follow: listening to the speaker so the notes can scroll by
// themselves. The listening and the speech recognition are in audio.rs and
// voice.rs; the page (follow.ts) works out where the speaker is.
// ---------------------------------------------------------------------

// Where the speech helper program and its model go.
fn voice_folder(app: &AppHandle) -> PathBuf {
    config_folder(app)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("whisper")
}

fn voice_config(app: &AppHandle) -> voice::Config {
    let settings = read_settings(app);
    let flag = |key: &str, default: bool| {
        settings.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    };
    let number = |key: &str| settings.get(key).and_then(|v| v.as_f64());
    let text = |key: &str| {
        settings
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
    let threads = match number("voiceThreads") {
        Some(n) if n >= 1.0 => (n as u32).min(32),
        _ => (cores / 2).clamp(2, 8),
    };
    let port = number("voicePort")
        .filter(|p| *p >= 1024.0 && *p <= 65535.0)
        .map(|p| p as u16)
        .unwrap_or(8178);
    voice::Config {
        enabled: flag("voiceFollow", false),
        device: text("micDevice"),
        auto_gain: flag("micAutoGain", true),
        gain_db: number("micGainDb").unwrap_or(0.0) as f32,
        folder: voice_folder(app),
        model: text("voiceModel"),
        port,
        threads,
        language: "en".to_string(),
        interval_ms: 1000,
    }
}

fn start_voice(app: AppHandle) {
    let event_app = app.clone();
    let audio_app = app.clone();
    let hooks = voice::Hooks {
        event: std::sync::Arc::new(move |name, payload| {
            let _ = event_app.emit(name, payload.to_string());
        }),
        start_audio: std::sync::Arc::new(move |device, auto_gain, manual_gain_db| {
            audio::start_persistent(
                audio_hooks(&audio_app),
                audio::Settings {
                    device,
                    auto_gain,
                    manual_gain_db,
                },
            );
        }),
        stop_audio: std::sync::Arc::new(audio::stop_persistent),
    };
    let config_app = app.clone();
    voice::start(
        hooks,
        std::sync::Arc::new(move || voice_config(&config_app)),
    );
}

// What the settings window shows about voice follow.
#[tauri::command]
fn get_voice_status() -> String {
    voice::status_json()
}

// Whether the helper program and a model have been found, and where they go.
#[tauri::command]
fn get_voice_files(app: AppHandle) -> serde_json::Value {
    let settings = read_settings(&app);
    let model = settings
        .get("voiceModel")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    voice::files_report(&voice_folder(&app), &model)
}

// Opens the folder for the helper program and model in Explorer.
#[tauri::command]
fn open_voice_folder(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder = voice_folder(&app);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(folder.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

// Pausing voice follow also stops sending sound to the speech helper.
#[tauri::command]
fn set_voice_paused(paused: bool) {
    voice::set_paused(paused);
}

// The words around the speaker's place in the notes, offered to the speech
// recogniser as a hint. An empty text turns the hint off.
#[tauri::command]
fn set_voice_hint(text: String) {
    voice::set_hint(&text);
}

// ---- Recording a session to replay and tune with later (voice.rs, replay.rs) ----

// Where recordings go: a "recordings" folder beside the "whisper" folder.
fn recordings_folder(app: &AppHandle) -> PathBuf {
    config_folder(app)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("recordings")
}

// Starts recording what voice follow hears. `name` is the folder name (the
// page makes it from the local date and time). `info` is saved with it.
#[tauri::command]
fn start_voice_recording(app: AppHandle, name: String, info: serde_json::Value) -> Result<String, String> {
    let config = voice_config(&app);
    let files = voice::find_files(&config.folder, &config.model);
    let mut details = serde_json::json!({
        "app": app.package_info().version.to_string(),
        "model": files.model.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()),
        "threads": config.threads,
        "language": config.language,
        "autoGain": config.auto_gain,
        "gainDb": config.gain_db,
    });
    if let (Some(details), serde_json::Value::Object(extra)) = (details.as_object_mut(), info) {
        for (key, value) in extra {
            details.insert(key, value);
        }
    }
    let folder = voice::start_recording(&recordings_folder(&app), &name, details)?;
    let _ = app.emit("voice-recording", voice::recording_json().to_string());
    Ok(folder.display().to_string())
}

#[tauri::command]
fn stop_voice_recording(app: AppHandle) -> Option<String> {
    let folder = voice::stop_recording();
    let _ = app.emit("voice-recording", voice::recording_json().to_string());
    folder.map(|f| f.display().to_string())
}

#[tauri::command]
fn get_voice_recording() -> serde_json::Value {
    voice::recording_json()
}

// Something the page did (a new slide, a nudge, what the matcher decided),
// added to the recording with the time. Does nothing when not recording.
#[tauri::command]
fn voice_record_event(event: serde_json::Value) {
    voice::record_event(event);
}

#[tauri::command]
fn open_recordings_folder(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder = recordings_folder(&app);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(folder.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

// ---- Automatic set-up of the speech helper and model (installer.rs) ----

// What the settings window needs to offer the choices.
#[tauri::command]
fn get_voice_install_options() -> serde_json::Value {
    installer::options_json(&installer::Catalog::official())
}

// Starts downloading the helper (if missing) and the chosen model.
// Progress arrives as "voice-install" events.
#[tauri::command]
fn start_voice_install(app: AppHandle, model: String) -> Result<(), String> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err("Automatic set-up is only available for 64-bit Windows.".to_string());
    }
    let event_app = app.clone();
    installer::start(
        voice_folder(&app),
        model,
        installer::Catalog::official(),
        std::sync::Arc::new(move |name, payload| {
            let _ = event_app.emit(name, payload.to_string());
        }),
    )
}

#[tauri::command]
fn cancel_voice_install() {
    installer::cancel();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|window, event| {
            // If the settings window closes while hotkeys are switched off
            // (you were choosing a key), switch them back on.
            if window.label() == "settings" {
                if let tauri::WindowEvent::Destroyed = event {
                    resume_hotkeys(window.app_handle());
                }
            }
        })
        .setup(|app| {
            // Make sure the teleprompter window (and so the taskbar) has the
            // app's icon.
            if let (Some(window), Some(icon)) =
                (app.get_webview_window("main"), app.default_window_icon())
            {
                let _ = window.set_icon(icon.clone());
            }
            start_network(app.handle().clone());
            start_bridge(app.handle().clone());
            docsource::start(app.handle().clone());
            start_hotkeys(app.handle());
            start_osc(app.handle().clone());
            start_voice(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            open_settings_window,
            set_settings_on_top,
            list_fonts,
            read_font,
            get_presets,
            save_presets,
            load_preset,
            get_hotkey_warnings,
            set_hotkeys_paused,
            get_network_status,
            get_keybinds,
            get_network_info,
            list_audio_inputs,
            start_audio_test,
            stop_audio_test,
            audio_keep_alive,
            set_audio_gain,
            get_voice_status,
            get_voice_files,
            open_voice_folder,
            set_voice_paused,
            set_voice_hint,
            get_voice_install_options,
            start_voice_install,
            cancel_voice_install,
            start_voice_recording,
            stop_voice_recording,
            get_voice_recording,
            voice_record_event,
            open_recordings_folder,
            export_json,
            import_json,
            set_remote_status,
            docsource::open_document,
            docsource::pick_document,
            docsource::close_document,
            docsource::recent_documents,
            docsource::current_document
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            // Stop the speech helper program when the app closes.
            if let tauri::RunEvent::Exit = event {
                voice::shutdown();
            }
        });
}
