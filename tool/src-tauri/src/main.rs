//! kakiume tool: edits the conversion history and the user dictionary.
//! Changes go to the same files the IME reads; running input sessions pick
//! them up when a new session starts.
// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod options;

use commands::Files;
use tauri::{image::Image, WebviewUrl, WebviewWindowBuilder};

fn main() {
    let options = match options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let register = options.register.is_some();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Files::new(options))
        .invoke_handler(tauri::generate_handler![
            commands::start,
            commands::history_load,
            commands::history_forget,
            commands::history_clear,
            commands::history_set_paused,
            commands::dictionary_load,
            commands::dictionary_check,
            commands::dictionary_save,
            commands::dictionary_register,
            commands::dictionary_has_pos,
            commands::open_settings,
            commands::quit,
        ])
        .setup(move |app| {
            // The IME's Ctrl+F7 opens a small window on top; the tool itself a normal one.
            // The icon is set on the window itself (taskbar and title bar on X11 and Windows);
            // Wayland looks it up through kakiume-tool.desktop instead (adapters/fcitx5).
            let icon = Image::from_bytes(include_bytes!("../icons/icon.png"))?;
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .icon(icon)?;
            let window = if register {
                window
                    .title("kakiume 単語登録")
                    .inner_size(440.0, 300.0)
                    .resizable(false)
                    .always_on_top(true)
            } else {
                window
                    .title("kakiume ツール")
                    .inner_size(960.0, 620.0)
                    .min_inner_size(560.0, 360.0)
            };
            window.build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("kakiume-tool failed to start");
}
