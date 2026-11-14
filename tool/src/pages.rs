//! The history and user dictionary tables.
use crate::{HistoryItem, Pos, WordEntry};
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use kakiume_core::{learning, userdict};
use std::collections::HashSet;
use std::path::PathBuf;

const ROW: f32 = 24.0;

fn error_label(ui: &mut egui::Ui, text: &str) {
    ui.colored_label(ui.visuals().error_fg_color, text);
}

fn matches(filter: &str, texts: &[&str]) -> bool {
    filter.is_empty() || texts.iter().any(|text| text.contains(filter))
}

pub struct History {
    store: Option<Result<learning::Store, String>>,
    items: Vec<HistoryItem>,
    selected: HashSet<usize>,
    filter: String,
    status: Result<String, String>,
    confirm_clear: bool,
}

impl History {
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut page = Self {
            // The margin only matters for conversion, never for editing.
            store: path.map(|path| learning::Store::open(path, 0.0)),
            items: Vec::new(),
            selected: HashSet::new(),
            filter: String::new(),
            status: Ok(String::new()),
            confirm_clear: false,
        };
        page.reload();
        page
    }

    fn reload(&mut self) {
        self.selected.clear();
        if let Some(Ok(store)) = &self.store {
            match store.items() {
                Ok(items) => {
                    self.items = items;
                    self.status = Ok(format!("{} 件", self.items.len()));
                }
                Err(error) => self.status = Err(error),
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let store = match &self.store {
            None => {
                ui.label("学習は無効です（settings.lua の learning）。");
                return;
            }
            Some(Err(error)) => {
                error_label(ui, error);
                return;
            }
            Some(Ok(store)) => store,
        };
        let mut reload = false;
        ui.horizontal(|ui| {
            ui.label("絞り込み");
            ui.add(egui::TextEdit::singleline(&mut self.filter).desired_width(160.0));
            if ui.button("再読み込み").clicked() {
                reload = true;
            }
            let delete = egui::Button::new(format!("選択を削除（{}）", self.selected.len()));
            if ui.add_enabled(!self.selected.is_empty(), delete).clicked() {
                let items: Vec<_> = self
                    .selected
                    .iter()
                    .map(|&at| self.items[at].clone())
                    .collect();
                if let Err(error) = store.delete(&items) {
                    self.status = Err(error);
                }
                reload = true;
            }
            if ui.button("すべて削除…").clicked() {
                self.confirm_clear = true;
            }
        });
        if self.confirm_clear {
            egui::Window::new("学習履歴をすべて削除")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ui.ctx(), |ui| {
                    ui.label("すべての学習履歴を削除します。元に戻せません。");
                    ui.horizontal(|ui| {
                        if ui.button("削除する").clicked() {
                            if let Err(error) = store.clear() {
                                self.status = Err(error);
                            }
                            self.confirm_clear = false;
                            reload = true;
                        }
                        if ui.button("キャンセル").clicked() {
                            self.confirm_clear = false;
                        }
                    });
                });
        }
        if reload {
            let error = self.status.clone().err();
            self.reload();
            if let Some(error) = error {
                self.status = Err(error);
            }
        }
        match &self.status {
            Ok(status) => {
                ui.label(format!(
                    "{status}　手動＝候補を選び直して確定した回数、確定＝そのまま確定した回数。\
                     「組」は直前の文節があるときだけ効く学習。"
                ));
            }
            Err(error) => error_label(ui, error),
        }
        ui.separator();
        let visible: Vec<usize> = (0..self.items.len())
            .filter(|&at| {
                let item = &self.items[at];
                let before = item.before.as_ref();
                matches(
                    &self.filter,
                    &[
                        &item.reading,
                        &item.surface,
                        before.map_or("", |(reading, _)| reading),
                        before.map_or("", |(_, surface)| surface),
                    ],
                )
            })
            .collect();
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(24.0))
            .column(Column::initial(48.0))
            .column(Column::initial(140.0))
            .column(Column::initial(160.0))
            .column(Column::initial(200.0))
            .column(Column::initial(48.0))
            .column(Column::remainder())
            .header(ROW, |mut header| {
                for title in ["", "種類", "前の文節", "読み", "表記", "手動", "確定"]
                {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(ROW, visible.len(), |mut row| {
                    let at = visible[row.index()];
                    let item = &self.items[at];
                    row.col(|ui| {
                        let mut checked = self.selected.contains(&at);
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                self.selected.insert(at);
                            } else {
                                self.selected.remove(&at);
                            }
                        }
                    });
                    row.col(|ui| {
                        ui.label(if item.before.is_some() {
                            "組"
                        } else {
                            "文節"
                        });
                    });
                    row.col(|ui| {
                        if let Some((_, surface)) = &item.before {
                            ui.label(surface);
                        }
                    });
                    row.col(|ui| {
                        ui.label(&item.reading);
                    });
                    row.col(|ui| {
                        ui.label(&item.surface);
                    });
                    row.col(|ui| {
                        ui.label(item.manual.to_string());
                    });
                    row.col(|ui| {
                        ui.label(item.accepted.to_string());
                    });
                });
            });
    }
}

pub struct UserDictionary {
    path: Option<PathBuf>,
    entries: Vec<WordEntry>,
    saved: Vec<WordEntry>,
    filter: String,
    status: Result<String, String>,
    pub ask_before_close: bool,
}

impl UserDictionary {
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut page = Self {
            path,
            entries: Vec::new(),
            saved: Vec::new(),
            filter: String::new(),
            status: Ok(String::new()),
            ask_before_close: false,
        };
        page.reload();
        page
    }

    pub fn dirty(&self) -> bool {
        self.entries != self.saved
    }

    fn reload(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        match userdict::read(path) {
            Ok((entries, skipped)) => {
                self.entries = entries.clone();
                self.saved = entries;
                self.status = Ok(if skipped > 0 {
                    format!("読み込めない行を {skipped} 行読み飛ばしました（保存すると消えます）")
                } else {
                    String::new()
                });
            }
            Err(error) => self.status = Err(error),
        }
    }

    // The first problem, as "row: reason".
    fn problem(&self) -> Option<String> {
        let mut seen = HashSet::new();
        for (at, entry) in self.entries.iter().enumerate() {
            if let Some(problem) = entry.problem() {
                return Some(format!("{} 行目: {problem}", at + 1));
            }
            if !seen.insert((&entry.reading, &entry.surface)) {
                return Some(format!("{} 行目: 同じ読みと表記が重複しています", at + 1));
            }
        }
        None
    }

    /// Returns whether the file now holds the edited list.
    pub fn save(&mut self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        if let Some(problem) = self.problem() {
            self.status = Err(problem);
            return false;
        }
        match userdict::write(path, &self.entries) {
            Ok(()) => {
                self.saved = self.entries.clone();
                self.status = Ok("保存しました。新しく入力を始めると反映されます。".into());
                true
            }
            Err(error) => {
                self.status = Err(error);
                false
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, pos_status: Option<&Result<bool, String>>) {
        if self.path.is_none() {
            ui.label("ユーザー辞書は無効です（settings.lua の user_dictionary）。");
            return;
        }
        let problem = self.problem();
        ui.horizontal(|ui| {
            ui.label("絞り込み");
            ui.add(egui::TextEdit::singleline(&mut self.filter).desired_width(160.0));
            if ui.button("追加").clicked() {
                self.filter.clear();
                self.entries.push(WordEntry {
                    reading: String::new(),
                    surface: String::new(),
                    pos: Pos::Noun,
                    comment: String::new(),
                });
            }
            let save = egui::Button::new(if self.dirty() { "保存 *" } else { "保存" });
            if ui
                .add_enabled(self.dirty() && problem.is_none(), save)
                .clicked()
            {
                self.save();
            }
            if ui
                .add_enabled(self.dirty(), egui::Button::new("変更を破棄"))
                .clicked()
            {
                self.reload();
            }
        });
        if let Some(Ok(false)) = pos_status {
            error_label(
                ui,
                "辞書に品詞表がないため、登録した語は変換に使われません。\
                 kakiume-dict add-pos で追加してください（docs/tool.md）。",
            );
        }
        match (&problem, &self.status) {
            (Some(problem), _) => error_label(ui, problem),
            (None, Err(error)) => error_label(ui, error),
            (None, Ok(status)) => {
                ui.label(if status.is_empty() {
                    "読みはひらがなで入力します。短縮よみは、その読み全体を入力したときに優先されます。"
                } else {
                    status
                });
            }
        }
        ui.separator();
        let visible: Vec<usize> = (0..self.entries.len())
            .filter(|&at| {
                let entry = &self.entries[at];
                matches(
                    &self.filter,
                    &[&entry.reading, &entry.surface, &entry.comment],
                )
            })
            .collect();
        let mut remove = None;
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(160.0))
            .column(Column::initial(200.0))
            .column(Column::initial(110.0))
            .column(Column::initial(200.0))
            .column(Column::remainder())
            .header(ROW, |mut header| {
                for title in ["読み", "表記", "品詞", "コメント", ""] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(ROW + 4.0, visible.len(), |mut row| {
                    let at = visible[row.index()];
                    let entry = &mut self.entries[at];
                    row.col(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut entry.reading)
                                .desired_width(f32::INFINITY),
                        );
                    });
                    row.col(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut entry.surface)
                                .desired_width(f32::INFINITY),
                        );
                    });
                    row.col(|ui| {
                        egui::ComboBox::from_id_salt(("pos", at))
                            .selected_text(entry.pos.label())
                            .show_ui(ui, |ui| {
                                for pos in Pos::ALL {
                                    ui.selectable_value(&mut entry.pos, pos, pos.label());
                                }
                            });
                    });
                    row.col(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut entry.comment)
                                .desired_width(f32::INFINITY),
                        );
                    });
                    row.col(|ui| {
                        if ui.button("削除").clicked() {
                            remove = Some(at);
                        }
                    });
                });
            });
        if let Some(at) = remove {
            self.entries.remove(at);
        }
    }
}
