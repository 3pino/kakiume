//! The small window the IME opens for Ctrl+F7: one word for the user
//! dictionary, with the reading and surface the user was typing filled in.
use crate::{Pos, WordEntry};
use eframe::egui;
use kakiume_core::userdict;
use std::path::PathBuf;

pub struct Register {
    path: Option<PathBuf>,
    entry: WordEntry,
    focus_pending: bool,
    status: Result<String, String>,
}

impl Register {
    pub fn new(path: Option<PathBuf>, reading: String, surface: String) -> Self {
        Self {
            path,
            entry: WordEntry {
                reading,
                surface,
                pos: Pos::Noun,
                comment: String::new(),
            },
            focus_pending: true,
            status: Ok(String::new()),
        }
    }

    /// Adds the word to the file as it is now: other editors' changes stay.
    /// Returns whether the word is in the dictionary afterwards.
    fn register(&mut self) -> bool {
        let Some(path) = &self.path else {
            self.status = Err("ユーザー辞書は無効です（settings.lua の user_dictionary）。".into());
            return false;
        };
        if let Some(problem) = self.entry.problem() {
            self.status = Err(problem.to_owned());
            return false;
        }
        let result = userdict::read(path).and_then(|(mut entries, _)| {
            if entries
                .iter()
                .any(|e| e.reading == self.entry.reading && e.surface == self.entry.surface)
            {
                return Err("同じ読みと表記がすでに登録されています。".to_owned());
            }
            entries.push(self.entry.clone());
            userdict::write(path, &entries)
        });
        match result {
            Ok(()) => true,
            Err(error) => {
                self.status = Err(error);
                false
            }
        }
    }
}

impl eframe::App for Register {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let mut submit = false;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("ユーザー辞書に登録");
            ui.add_space(6.0);
            egui::Grid::new("word")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("読み");
                    let reading = ui.add(
                        egui::TextEdit::singleline(&mut self.entry.reading)
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();
                    ui.label("表記");
                    let surface = ui.add(
                        egui::TextEdit::singleline(&mut self.entry.surface)
                            .desired_width(f32::INFINITY),
                    );
                    ui.end_row();
                    ui.label("品詞");
                    egui::ComboBox::from_id_salt("pos")
                        .selected_text(self.entry.pos.label())
                        .show_ui(ui, |ui| {
                            for pos in Pos::ALL {
                                ui.selectable_value(&mut self.entry.pos, pos, pos.label());
                            }
                        });
                    ui.end_row();
                    // The first empty field takes the cursor; the surface when both are filled.
                    if self.focus_pending {
                        self.focus_pending = false;
                        if self.entry.reading.is_empty() {
                            reading.request_focus();
                        } else {
                            surface.request_focus();
                        }
                    }
                    for field in [&reading, &surface] {
                        if field.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        {
                            submit = true;
                        }
                    }
                });
            ui.add_space(6.0);
            match &self.status {
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                Ok(_) => {
                    ui.label("読みはひらがなで入力します。Enter で登録、Esc で閉じます。");
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("登録").clicked() {
                    submit = true;
                }
                if ui.button("キャンセル").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
        if submit && self.register() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_added_to_the_file_as_it_is_now_and_not_twice() {
        let dir = std::env::temp_dir().join(format!("kakiume-register-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_dictionary.tsv");
        let mut form = Register::new(Some(path.clone()), "かきうめ".into(), "書埋".into());
        form.entry.pos = Pos::SahenNoun;
        assert!(form.register());
        // Another editor added a word meanwhile: registering keeps it.
        let (mut entries, _) = userdict::read(&path).unwrap();
        entries.push(WordEntry {
            reading: "やま".into(),
            surface: "山".into(),
            pos: Pos::Noun,
            comment: String::new(),
        });
        userdict::write(&path, &entries).unwrap();
        let mut second = Register::new(Some(path.clone()), "うみ".into(), "海".into());
        assert!(second.register());
        let (entries, skipped) = userdict::read(&path).unwrap();
        assert_eq!(skipped, 0);
        let words: Vec<_> = entries
            .iter()
            .map(|e| (e.reading.as_str(), e.surface.as_str()))
            .collect();
        assert_eq!(
            words,
            [("かきうめ", "書埋"), ("やま", "山"), ("うみ", "海")]
        );
        assert_eq!(entries[0].pos, Pos::SahenNoun);
        // The same word again, an empty form and a disabled dictionary are refused.
        assert!(!form.register() && form.status.is_err());
        let mut empty = Register::new(Some(path.clone()), String::new(), "海".into());
        assert!(!empty.register() && empty.status.is_err());
        let mut off = Register::new(None, "うみ".into(), "海".into());
        assert!(!off.register() && off.status.is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
