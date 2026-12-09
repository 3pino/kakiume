//! kakiume tool: edits the conversion history and the user dictionary.
//! Changes go to the same files the IME reads; running input sessions pick
//! them up when a new session starts.
// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod conversion;
mod ime;
mod options;
mod romaji;
mod symbols;

use commands::Files;
use tauri::{image::Image, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

fn main() {
    let options = match options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let register = options.register.is_some();
    // The updater installs the signed Windows installer or Linux .deb (see src/lib/updater.svelte.ts).
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    // The tool is one window: starting it again (from the menu, or the desktop file) brings the running
    // one to the front, on the requested page. The word registration window is not part of this,
    // so it neither waits for nor blocks the tool.
    let builder = if register {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
            if let Ok(options) = options::parse(args.into_iter().skip(1)) {
                let _ = app.emit_to("main", "kakiume://page", options.page.name());
            }
        }))
    };
    builder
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
            romaji::romaji_load,
            romaji::romaji_key_names,
            romaji::romaji_check,
            romaji::romaji_save,
            romaji::romaji_stamp,
            romaji::romaji_open,
            romaji::romaji_tables,
            romaji::romaji_select,
            symbols::symbols_load,
            symbols::symbols_default,
            symbols::symbols_check,
            symbols::symbols_save,
            symbols::symbols_stamp,
            symbols::symbols_open,
            symbols::symbols_tables,
            symbols::symbols_select,
            symbols::symbols_enable,
            conversion::conversion_load,
            conversion::conversion_save,
            conversion::conversion_install_mozc,
            conversion::conversion_install_extra_dictionary,
            conversion::conversion_remove_extra_dictionary,
            conversion::conversion_set_dictionary_enabled,
            conversion::conversion_validate_custom_tsv,
            conversion::conversion_save_custom_dictionaries,
            conversion::conversion_open_custom_dictionaries_folder,
            conversion::conversion_install_zenz,
            ime::reload_ime,
            commands::open_settings,
            commands::open_devtools,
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
                    .inner_size(440.0, 280.0)
                    .resizable(false)
                    // No title bar: the page draws its own (the title is the drag handle), and Esc / Cancel close it.
                    .decorations(false)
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
