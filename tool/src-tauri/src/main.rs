//! kakiume tool: edits the files of the input method.
//! Changes go to the same files the IME reads; running input sessions pick
//! them up when a new session starts.
// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bindings;
mod commands;
mod conversion;
mod data_folder;
mod diag;
mod ime;
mod ime_setup;
mod keyevent;
mod modes;
mod onboarding;
mod options;
mod preview;
mod romaji;
mod symbols;

use commands::Files;
use tauri::{image::Image, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_kit::BuilderExt;
use tauri_plugin_update_restart::UpdateRestartExt;

#[cfg(target_os = "windows")]
fn focus_main_window(window: &tauri::WebviewWindow) {
    use core::ffi::c_void;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    extern "system" {
        fn IsIconic(hwnd: *mut c_void) -> i32;
        fn ShowWindow(hwnd: *mut c_void, cmd_show: i32) -> i32;
        fn BringWindowToTop(hwnd: *mut c_void) -> i32;
        fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
        fn GetForegroundWindow() -> *mut c_void;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, process_id: *mut u32) -> u32;
        fn AttachThreadInput(attach: u32, attach_to: u32, attach_flag: i32) -> i32;
        fn SetActiveWindow(hwnd: *mut c_void) -> *mut c_void;
        fn SetFocus(hwnd: *mut c_void) -> *mut c_void;
        fn GetCurrentThreadId() -> u32;
    }
    let _ = window.unminimize();
    let _ = window.show();
    if let Ok(handle) = window.hwnd() {
        let hwnd = handle.0 as *mut c_void;
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }
            BringWindowToTop(hwnd);
            if SetForegroundWindow(hwnd) == 0 {
                let foreground = GetForegroundWindow();
                if !foreground.is_null() {
                    let fg_thread = GetWindowThreadProcessId(foreground, std::ptr::null_mut());
                    let cur_thread = GetCurrentThreadId();
                    if fg_thread != 0 && fg_thread != cur_thread {
                        let attached = AttachThreadInput(cur_thread, fg_thread, 1) != 0;
                        BringWindowToTop(hwnd);
                        SetForegroundWindow(hwnd);
                        SetActiveWindow(hwnd);
                        SetFocus(hwnd);
                        if attached {
                            AttachThreadInput(cur_thread, fg_thread, 0);
                        }
                    }
                }
            }
        }
    }
    let _ = window.set_focus();
}

#[cfg(not(target_os = "windows"))]
fn focus_main_window(window: &tauri::WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Before anything else: no window, and no single instance (a running tool is not asked)
    if options::is_migrate(&args) {
        std::process::exit(data_folder::from_command_line());
    }
    if options::is_reload_ime(&args) {
        data_folder::migrate();
        let code = ime::reload_from_command_line();
        // The old fcitx5 is gone now.
        data_folder::move_layout();
        std::process::exit(code);
    }
    let options = match options::parse(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let register = options.register.is_some();
    // Before the settings are looked for. Not from the window the IME opens while the user types.
    if !register {
        data_folder::migrate_at_start();
    }
    // The files of a first run, before the settings are read
    if !register && options.settings.is_none() {
        onboarding::prepare_at_start();
    }
    ime::restore_at_start();
    // The tool is one window: starting it again (from the menu, or the desktop file) brings the running
    // one to the front, on the requested page. The word registration window is not part of this,
    // so it neither waits for nor blocks the tool. Registered before the other plugins, so a second
    // launch does not start them up.
    // Nor is that window part of what an update saves, quits and brings back: with the plugin, it would
    // take what the tool saved and answer Pinohub in the tool's place. Open during an update, it is left
    // to itself (on Linux it goes on running; the Windows installer closes it).
    let builder = tauri::Builder::default();
    let builder = if register {
        builder
    } else {
        builder.with_single_instance_args(|app, args| {
            let page = options::parse(args.into_iter().skip(1))
                .ok()
                .map(|options| options.page.name());
            let app = app.clone();
            // Return from WM_COPYDATA immediately so SendMessageTimeoutW never stalls or deadlocks on COM/focus calls.
            std::thread::spawn(move || {
                let target = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(window) = target.get_webview_window("main") {
                        focus_main_window(&window);
                    }
                    if let Some(page) = page {
                        let _ = target.emit_to("main", "kakiume://page", page);
                    }
                });
            });
        })
        // Saves before an update quits the tool, and puts the window back afterwards (the pages' part:
        // src/lib/updateRestore.ts)
        .plugin(tauri_plugin_update_restart::init("kakiume"))
    };
    // The updater installs the signed Windows installer or Linux .deb (see src/lib/updater.svelte.ts).
    builder
        // Windows: no process starts once a sign-out or shutdown begins (it would show a dialog that holds it up)
        .with_session_end()
        .plugin(tauri_plugin_opener::init())
        .with_updater()
        // Windows: a quick click on the title of the word registration window (it has no title bar) must not stop
        // later drags. Workaround for tauri-apps/tao#1470; remove once a tao with tauri-apps/tao#1472 is used
        .with_window_drag_fix()
        .manage(Files::new(options))
        .plugin(tauri_plugin_diag::init(diag::config()))
        .plugin(tauri_plugin_theme::init("kakiume"))
        // `3pino-works dev kakiume`. The endpoint belongs to the first process that opens it: the tool,
        // or a word registration window opened while the tool is not running.
        .plugin(tauri_plugin_dev::init("kakiume"))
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
            bindings::bindings_commands,
            bindings::bindings_load,
            bindings::bindings_default,
            bindings::bindings_standard,
            bindings::bindings_check,
            bindings::bindings_save,
            bindings::bindings_stamp,
            bindings::bindings_open,
            bindings::bindings_tables,
            bindings::bindings_select,
            bindings::bindings_enable,
            keyevent::keyevent_check,
            keyevent::keyevent_open,
            modes::modes_load,
            modes::modes_stamp,
            modes::modes_check,
            modes::modes_save,
            modes::modes_bundled,
            modes::modes_files,
            modes::modes_open,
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
            ime::ime_stale,
            ime_setup::ime_state,
            ime_setup::ime_add,
            ime_setup::ime_enable_fcitx,
            ime_setup::ime_settings,
            onboarding::onboarding_state,
            onboarding::onboarding_layout,
            onboarding::onboarding_toggle,
            onboarding::onboarding_finish,
            commands::open_settings,
            preview::candidate_preview,
            // Ctrl+Shift+I: the web inspector (opens only; it closes from its own window)
            tauri_kit::commands::open_devtools,
            commands::quit,
        ])
        .setup(move |app| {
            if !register {
                app.update_restart().on_interrupt(|_app| {
                    conversion::interrupt_installation();
                    Ok(())
                });
            }
            // The IME's Ctrl+F7 opens a small window on top; the tool itself a normal one.
            // The icon is set on the window itself (taskbar and title bar on X11 and Windows);
            // Wayland looks it up through kakiume-tool.desktop instead (adapters/fcitx5).
            let icon = Image::from_bytes(include_bytes!("../icons/icon.png"))?;
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .icon(icon)?;
            let window = if register {
                window
                    .title("Kakiume 単語登録")
                    .inner_size(440.0, 330.0)
                    .resizable(false)
                    // No title bar: the page draws its own (the title is the drag handle), and Esc / Cancel close it.
                    .decorations(false)
                    .always_on_top(true)
            } else {
                window
                    .title("Kakiume ツール")
                    .inner_size(960.0, 620.0)
                    .min_inner_size(560.0, 360.0)
            };
            window.build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("kakiume-tool failed to start");
}
