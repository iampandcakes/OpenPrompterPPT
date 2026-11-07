use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rosc::{OscMessage, OscPacket, OscType};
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
// Every way of controlling the teleprompter (hotkeys, OSC, and later a
// browser remote) goes through send_control. Most commands are passed
// on to the page, which does the scrolling. The "ontop" commands are
// handled here because they change the window itself.
//
// Commands: toggle, play, pause, faster, slower, up, down, top,
//           speed:N (N = 1 to 30), ontop, ontop:on, ontop:off
// ---------------------------------------------------------------------

static ON_TOP: AtomicBool = AtomicBool::new(true);

fn send_control(app: &AppHandle, command: &str) {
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
        "toggle" | "play" | "pause" | "faster" | "slower" | "up" | "down" | "top" => {
            // A 0 means the button was released, so do nothing.
            if value == Some(0.0) {
                return;
            }
            send_control(app, name);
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
            start_osc(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![greet])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
