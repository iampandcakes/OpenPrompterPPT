use tauri::{AppHandle, Emitter};
use tauri_plugin_shell::{process::CommandEvent, ShellExt};

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![greet])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}