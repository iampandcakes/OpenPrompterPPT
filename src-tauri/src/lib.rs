use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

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

fn start_hotkeys(app: &AppHandle) {
    let hotkeys = hotkey_list();
    let for_handler = hotkeys.clone();

    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |handle, shortcut, event| {
            if !matches!(event.state(), ShortcutState::Pressed) {
                return;
            }
            for (key, command) in for_handler.iter() {
                if shortcut == key {
                    send_control(handle, command);
                }
            }
        })
        .build();

    if let Err(e) = app.plugin(plugin) {
        eprintln!("hotkeys: could not start: {e}");
        return;
    }

    for (key, command) in hotkeys {
        if let Err(e) = app.global_shortcut().register(key) {
            // Usually means another program already uses that key combination.
            eprintln!("hotkeys: could not register '{command}': {e}");
        }
    }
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

fn handle_osc_message(app: &AppHandle, message: &OscMessage) {
    let address = message.addr.trim_end_matches('/');
    let name = match address.strip_prefix("/prompter/") {
        Some(name) => name,
        None => {
            eprintln!("osc: ignored message to {}", message.addr);
            return;
        }
    };
    let value = first_number(&message.args);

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
            read_font
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
