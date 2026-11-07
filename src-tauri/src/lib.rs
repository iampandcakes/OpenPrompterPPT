use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
};
use tauri_plugin_shell::{process::CommandEvent, ShellExt};

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

// ---------------------------------------------------------------------
// Controls
//
// Every way of controlling the teleprompter (hotkeys now, a network
// remote later) goes through send_control. Most commands are passed on
// to the page, which does the scrolling. "ontop" is handled here
// because it changes the window itself.
// ---------------------------------------------------------------------

static ON_TOP: AtomicBool = AtomicBool::new(true);

fn send_control(app: &AppHandle, command: &str) {
    if command == "ontop" {
        let new_value = !ON_TOP.load(Ordering::SeqCst);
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
// PowerPoint bridge
// ---------------------------------------------------------------------

fn start_bridge(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let command = match app.shell().sidecar("ppt-bridge") {
            // Pass our own process number so the bridge quits when we do.
            Ok(cmd) => cmd.args([std::process::id().to_string()]),
            Err(e) => {
                eprintln!("bridge: could not find sidecar: {e}");
                return;
            }
        };
        let (mut rx, _child) = match command.spawn() {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("bridge: could not start: {e}");
                return;
            }
        };
        while let Some(event) = rx.recv().await {
            if let CommandEvent::Stdout(line) = event {
                let text = String::from_utf8_lossy(&line).trim().to_string();
                if !text.is_empty() {
                    let _ = app.emit("bridge-event", text);
                }
            }
        }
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![greet])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
