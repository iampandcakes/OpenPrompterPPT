// The project's crate name has capital letters (OpenPrompterPPT_lib), which
// Rust warns about. This switches that warning off.
#![allow(non_snake_case)]

use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rosc::{OscMessage, OscPacket, OscType};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
};
use tauri_plugin_shell::{
    process::{CommandChild, CommandEvent},
    ShellExt,
};

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

// ---------------------------------------------------------------------
// Settings
//
// The settings are stored as a JSON file in the app's config folder
// (on Windows, under AppData\Roaming). This code does not need to know
// what the settings are: the page decides that (see src/lib/settings.ts).
// It only saves and loads them, and tells the teleprompter window when
// they change.
// ---------------------------------------------------------------------

fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    let folder = app.path().app_config_dir().ok()?;
    Some(folder.join("settings.json"))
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
    // The clicker button settings may have changed.
    sync_hotkeys(&app);
    Ok(())
}

// Settings window size, and the gap left between it and the teleprompter.
// The extra 16 allows for the window's frame.
const SETTINGS_WIDTH: f64 = 540.0;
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
        .content_protected(true);

        builder = match settings_placement(&app) {
            Some((x, y, height)) => builder.inner_size(SETTINGS_WIDTH, height).position(x, y),
            None => builder.inner_size(SETTINGS_WIDTH, SETTINGS_HEIGHT),
        };

        let result = builder.build();
        if let Err(e) = result {
            eprintln!("settings: could not open the window: {e}");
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
    if let Ok(config) = app.path().app_config_dir() {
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

// Settings that belong to the settings window rather than to the look of
// the teleprompter, so loading a preset leaves them alone.
const PRESET_SKIP_KEYS: [&str; 2] = ["settingsOnTop", "mirrorSettingsWindow"];

fn presets_path(app: &AppHandle) -> Option<PathBuf> {
    let folder = app.path().app_config_dir().ok()?;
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
    let mut settings = read_settings(app);
    if !settings.is_object() {
        settings = serde_json::json!({});
    }
    if let (Some(target), Some(source)) = (
        settings.as_object_mut(),
        preset.get("settings").and_then(|v| v.as_object()),
    ) {
        for (key, value) in source {
            if PRESET_SKIP_KEYS.contains(&key.as_str()) {
                continue;
            }
            target.insert(key.clone(), value.clone());
        }
    }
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

    // A preset can change the clicker button settings.
    sync_hotkeys(app);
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
    // The slide hotkeys are on unless the setting says otherwise.
    let slide_keys_on = settings
        .get("slideHotkeys")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if slide_keys_on {
        wanted.push((
            "Ctrl+Alt+Left".to_string(),
            "command:slide:previous".to_string(),
        ));
        wanted.push((
            "Ctrl+Alt+Right".to_string(),
            "command:slide:next".to_string(),
        ));
    }

    if let Some(ms) = settings.get("clickerDoubleMs").and_then(|v| v.as_f64()) {
        CLICKER_WINDOW_MS.store(ms.max(0.0) as u64, Ordering::SeqCst);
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
        match text.parse::<Shortcut>() {
            Ok(shortcut) => match shortcuts.register(shortcut.clone()) {
                Ok(()) => registered.push((shortcut, action.clone())),
                Err(e) => warnings.push(format!("{text}: could not be used ({e})")),
            },
            Err(e) => warnings.push(format!("{text}: not a valid key combination ({e})")),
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
    register_static_hotkeys(app);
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
        send_control(app, command);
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
            sync_hotkeys(&app);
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

fn send_control(app: &AppHandle, command: &str) {
    // Slide commands go to PowerPoint, through the bridge.
    // "slide:goto:5" becomes the bridge command "goto 5".
    if let Some(rest) = command.strip_prefix("slide:") {
        send_to_bridge(&rest.replace(':', " "));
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
        ON_TOP.store(new_value, Ordering::SeqCst);
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_always_on_top(new_value);
        }
        let _ = app.emit("ontop", new_value);
        return;
    }
    let _ = app.emit("control", command.to_string());
}

// ---------------------------------------------------------------------
// Hotkeys
//
// These work even when PowerPoint has the keyboard focus. They all use
// Ctrl+Alt so they never clash with a clicker's arrow or page keys.
// To change a hotkey, edit its line below.
// ---------------------------------------------------------------------

fn hotkey_list() -> Vec<(Shortcut, &'static str)> {
    let mods = Modifiers::CONTROL | Modifiers::ALT;
    vec![
        (Shortcut::new(Some(mods), Code::Space), "toggle"),
        (Shortcut::new(Some(mods), Code::Equal), "faster"),
        (Shortcut::new(Some(mods), Code::Minus), "slower"),
        (Shortcut::new(Some(mods), Code::ArrowUp), "up"),
        (Shortcut::new(Some(mods), Code::ArrowDown), "down"),
        (Shortcut::new(Some(mods), Code::Home), "top"),
        (Shortcut::new(Some(mods), Code::KeyT), "ontop"),
        (Shortcut::new(Some(mods), Code::KeyS), "settings"),
        (Shortcut::new(Some(mods), Code::KeyH), "bar"),
    ]
}

fn register_static_hotkeys(app: &AppHandle) {
    for (key, command) in hotkey_list() {
        if let Err(e) = app.global_shortcut().register(key) {
            // Usually means another program already uses that key combination.
            eprintln!("hotkeys: could not register '{command}': {e}");
        }
    }
}

fn start_hotkeys(app: &AppHandle) {
    let for_handler = hotkey_list();

    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |handle, shortcut, event| {
            if !matches!(event.state(), ShortcutState::Pressed) {
                return;
            }
            for (key, command) in for_handler.iter() {
                if shortcut == key {
                    send_control(handle, command);
                    return;
                }
            }
            // Then the hotkeys that can change: presets and the clicker button.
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

    register_static_hotkeys(app);
    ensure_presets_file(app);
    sync_hotkeys(app);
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
//   /prompter/ontop         toggle keep-on-top
//   /prompter/ontop 1       keep-on-top on (0 = off)
//   /prompter/preset/3      load preset number 3 (best for Companion: just
//                           the path, no argument needed)
//   /prompter/preset 3      the same, with the 3 sent as an argument
//                           (a 3 typed into the path after a space works too)
//   anything you type in a preset's OSC address box loads that preset
//
// For the action commands, a number argument of 0 is treated as a
// button release and ignored, because some controllers send 1 when a
// button goes down and 0 when it comes back up.
// ---------------------------------------------------------------------

const OSC_PORT: u16 = 9000;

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

fn handle_osc_message(app: &AppHandle, message: &OscMessage) {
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
        | "bar" | "settings" | "next" | "previous" => {
            // A 0 means the button was released, so do nothing.
            if value == Some(0.0) {
                return;
            }
            match name {
                "next" => send_control(app, "slide:next"),
                "previous" => send_control(app, "slide:previous"),
                _ => send_control(app, name),
            }
        }
        "goto" => {
            if let Some(v) = value {
                send_control(app, &format!("slide:goto:{}", v.round() as i32));
            }
        }
        "ontop" => match value {
            Some(v) if v >= 0.5 => send_control(app, "ontop:on"),
            Some(_) => send_control(app, "ontop:off"),
            None => send_control(app, "ontop"),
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
fn handle_osc_packet(app: &AppHandle, packet: &OscPacket) {
    match packet {
        OscPacket::Message(message) => handle_osc_message(app, message),
        OscPacket::Bundle(bundle) => {
            for inner in &bundle.content {
                handle_osc_packet(app, inner);
            }
        }
    }
}

fn start_osc(app: AppHandle) {
    std::thread::spawn(move || {
        let socket = match UdpSocket::bind(("0.0.0.0", OSC_PORT)) {
            Ok(socket) => socket,
            Err(e) => {
                eprintln!("osc: could not listen on port {OSC_PORT}: {e}");
                return;
            }
        };
        eprintln!("osc: listening on port {OSC_PORT}");

        let mut buffer = [0u8; 2048];
        loop {
            let size = match socket.recv_from(&mut buffer) {
                Ok((size, _sender)) => size,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            if let Ok((_rest, packet)) = rosc::decoder::decode_udp(&buffer[..size]) {
                handle_osc_packet(&app, &packet);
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
                    if !text.is_empty() {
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

fn start_bridge(app: AppHandle) {
    std::thread::spawn(move || loop {
        run_bridge_once(&app);
        // The bridge stopped. Tell the page, wait a moment, then start it again.
        let _ = app.emit(
            "bridge-event",
            r#"{"type":"status","state":"bridge_stopped"}"#.to_string(),
        );
        std::thread::sleep(Duration::from_secs(2));
    });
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
            start_bridge(app.handle().clone());
            start_hotkeys(app.handle());
            start_osc(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            greet,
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
            export_json,
            import_json
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
