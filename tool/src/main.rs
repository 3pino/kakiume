//! kakiume tool: edits the conversion history and the user dictionary.
//! Changes go to the same files the IME reads; running input sessions pick
//! them up when a new session starts.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod fonts;
mod pages;
mod register;

use eframe::egui;
use kakiume_core::{learning, userdict, PersonalFiles};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    History,
    Dictionary,
    Settings,
}
impl Page {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "history" => Some(Self::History),
            "dictionary" => Some(Self::Dictionary),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

struct Options {
    page: Page,
    settings: Option<PathBuf>,
    /// `--register`: only the window that adds one word, with this reading and surface.
    register: Option<(String, String)>,
}

fn options() -> Result<Options, String> {
    let mut options = Options {
        page: Page::History,
        settings: None,
        register: None,
    };
    let (mut reading, mut surface) = (String::new(), String::new());
    let mut register = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--page" => {
                let name = args.next().ok_or("--page needs a name")?;
                options.page = Page::parse(&name)
                    .ok_or("--page must be history, dictionary or settings")?;
            }
            "--settings" => options.settings = Some(args.next().ok_or("--settings needs a path")?.into()),
            "--register" => register = true,
            "--reading" => reading = args.next().ok_or("--reading needs a text")?,
            "--surface" => surface = args.next().ok_or("--surface needs a text")?,
            _ => {
                return Err(
                    "usage: kakiume-tool [--page history|dictionary|settings] [--settings settings.lua]\n       kakiume-tool --register [--reading <hiragana>] [--surface <text>] [--settings settings.lua]"
                        .into(),
                )
            }
        }
    }
    if register {
        options.register = Some((reading, surface));
    } else if !reading.is_empty() || !surface.is_empty() {
        return Err("--reading and --surface need --register".into());
    }
    Ok(options)
}

/// Shared state of the pages.
pub struct App {
    page: Page,
    settings_path: Option<PathBuf>,
    files: Result<PersonalFiles, String>,
    history: pages::History,
    dictionary: pages::UserDictionary,
    /// Whether the compiled dictionary can place user words (checked in the background).
    pos_check: std::sync::mpsc::Receiver<Result<bool, String>>,
    pos_status: Option<Result<bool, String>>,
    closing: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, options: Options) -> Self {
        fonts::install(&cc.egui_ctx);
        let settings_path = options
            .settings
            .or_else(|| kakiume_core::default_path().ok());
        let files = settings_path
            .as_deref()
            .ok_or_else(|| "cannot find the home directory".to_owned())
            .and_then(kakiume_core::personal_files);
        let (sender, pos_check) = std::sync::mpsc::channel();
        if let Some(dictionary) = files
            .as_ref()
            .ok()
            .and_then(|files| files.dictionary.clone())
        {
            std::thread::spawn(move || {
                let _ = sender.send(kakiume_core::Dictionary::compiled_has_pos(&dictionary));
            });
        }
        let history = pages::History::new(files.as_ref().ok().and_then(|f| f.learning.clone()));
        let dictionary =
            pages::UserDictionary::new(files.as_ref().ok().and_then(|f| f.user_dictionary.clone()));
        Self {
            page: options.page,
            settings_path,
            files,
            history,
            dictionary,
            pos_check,
            pos_status: None,
            closing: false,
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("設定");
        ui.add_space(8.0);
        let show = |path: Option<&std::path::Path>| {
            path.map_or_else(|| "（無効）".to_owned(), |path| path.display().to_string())
        };
        egui::Grid::new("files")
            .num_columns(2)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                ui.label("設定ファイル");
                ui.label(show(self.settings_path.as_deref()));
                ui.end_row();
                match &self.files {
                    Ok(files) => {
                        ui.label("学習履歴");
                        ui.label(show(files.learning.as_deref()));
                        ui.end_row();
                        ui.label("ユーザー辞書");
                        ui.label(show(files.user_dictionary.as_deref()));
                        ui.end_row();
                        ui.label("辞書");
                        ui.label(show(files.dictionary.as_deref()));
                        ui.end_row();
                    }
                    Err(error) => {
                        ui.label("読み込みエラー");
                        ui.colored_label(ui.visuals().error_fg_color, error);
                        ui.end_row();
                    }
                }
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let folder = self.settings_path.as_deref().and_then(|path| path.parent());
            if ui
                .add_enabled(folder.is_some(), egui::Button::new("設定フォルダーを開く"))
                .clicked()
            {
                if let Some(folder) = folder {
                    open(folder.as_os_str(), false);
                }
            }
            if ui
                .add_enabled(
                    self.settings_path.is_some(),
                    egui::Button::new("settings.lua を開く"),
                )
                .clicked()
            {
                if let Some(path) = &self.settings_path {
                    open(path.as_os_str(), true);
                }
            }
        });
        ui.add_space(8.0);
        ui.label(
            "設定の変更は settings.lua を編集してください。\
             変更は入力中のアプリを再起動すると反映されます。",
        );
    }
}

/// Opens a folder or a text file with the desktop's default program.
fn open(path: &std::ffi::OsStr, text: bool) {
    let result = if cfg!(windows) {
        std::process::Command::new(if text { "notepad.exe" } else { "explorer.exe" })
            .arg(path)
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
    if let Err(error) = result {
        eprintln!("cannot open {}: {error}", path.to_string_lossy());
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Ok(status) = self.pos_check.try_recv() {
            self.pos_status = Some(status);
        }
        // Unsaved dictionary edits are not dropped silently.
        if ctx.input(|input| input.viewport().close_requested())
            && self.dictionary.dirty()
            && !self.closing
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.page = Page::Dictionary;
            self.dictionary.ask_before_close = true;
        }
        if self.dictionary.ask_before_close {
            egui::Window::new("未保存の変更")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("ユーザー辞書の変更が保存されていません。");
                    ui.horizontal(|ui| {
                        if ui.button("保存して閉じる").clicked() && self.dictionary.save() {
                            self.closing = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("保存せずに閉じる").clicked() {
                            self.closing = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("キャンセル").clicked() {
                            self.dictionary.ask_before_close = false;
                        }
                    });
                });
        }
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.page, Page::History, "学習履歴");
                ui.selectable_value(&mut self.page, Page::Dictionary, "ユーザー辞書");
                ui.selectable_value(&mut self.page, Page::Settings, "設定");
            });
        });
        egui::CentralPanel::default().show(ui, |ui| match self.page {
            Page::History => self.history.show(ui),
            Page::Dictionary => self.dictionary.show(ui, self.pos_status.as_ref()),
            Page::Settings => self.settings_page(ui),
        });
    }
}

fn main() -> eframe::Result {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    if let Some((reading, surface)) = options.register.clone() {
        // The IME's Ctrl+F7: a small window on top, closed once the word is added.
        let path = options
            .settings
            .clone()
            .or_else(|| kakiume_core::default_path().ok())
            .and_then(|path| kakiume_core::personal_files(&path).ok())
            .and_then(|files| files.user_dictionary);
        let native = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("kakiume 単語登録")
                .with_inner_size([420.0, 230.0])
                .with_resizable(false)
                .with_always_on_top(),
            ..Default::default()
        };
        return eframe::run_native(
            "kakiume-register",
            native,
            Box::new(move |cc| {
                fonts::install(&cc.egui_ctx);
                Ok(Box::new(register::Register::new(path, reading, surface)))
            }),
        );
    }
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("kakiume ツール")
            .with_inner_size([860.0, 560.0])
            .with_min_inner_size([480.0, 320.0]),
        ..Default::default()
    };
    eframe::run_native(
        "kakiume-tool",
        native,
        Box::new(|cc| Ok(Box::new(App::new(cc, options)))),
    )
}

// Keep the core's public types in view of the pages module.
pub(crate) use learning::Commit as HistoryCommit;
pub(crate) use userdict::{Entry as WordEntry, Pos};
