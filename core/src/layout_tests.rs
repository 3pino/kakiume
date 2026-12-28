//! A settings folder of the new layout (`layout`) is read with the settings of the old one, and a process that goes on
//! running follows what moves.
use crate::config::{conversion_settings, load_light, personal_files};
use std::fs;
use std::path::PathBuf;

const SETTINGS: &str = r#"{
  "romaji": "romaji.tsv", "final": "final.tsv", "symbols": "symbols.tsv", "bindings": "bindings.tsv",
  "keyevent": "keyevent.lua", "learning": {}, "user_dictionary": {},
  "dictionaries": [{"format": "kakiume-binary", "path": "mozc.kdict"}],
  "disabled_dictionaries": ["dictionaries/off.kdict"],
  "conversion": {"model": "models/model.gguf"}
}"#;

/// What a move does to each name, in an order that makes the folders first.
const MOVES: [(&str, &str); 9] = [
    ("romaji.tsv", "user/romaji.tsv"),
    ("final.tsv", "user/final.tsv"),
    ("symbols.tsv", "user/symbols.tsv"),
    ("bindings.tsv", "user/bindings.tsv"),
    ("keyevent.lua", "user/keyevent.lua"),
    ("custom-dictionaries", "user/custom-dictionaries"),
    ("dictionaries", "app/dictionaries"),
    ("mozc.kdict", "app/dictionaries/mozc.kdict"),
    ("models", "app/models"),
];

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn old(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("kakiume-layout-read-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for dir in ["dictionaries", "custom-dictionaries", "models"] {
            fs::create_dir_all(folder.join(dir)).unwrap();
        }
        for (file, text) in [
            ("settings.jsonc", SETTINGS),
            ("romaji.tsv", include_str!("../../examples/romaji.tsv")),
            ("final.tsv", include_str!("../../examples/final.tsv")),
            ("symbols.tsv", include_str!("../../examples/symbols.tsv")),
            ("bindings.tsv", include_str!("../../examples/bindings.tsv")),
            ("keyevent.lua", include_str!("../../examples/keyevent.lua")),
            ("mozc.kdict", "dictionary"),
            ("dictionaries/extra.kdict", "dictionary"),
            ("dictionaries/off.kdict", "dictionary"),
            ("custom-dictionaries/mine.tsv", "じしょ\t辞書\n"),
            ("models/model.gguf", "model"),
        ] {
            fs::write(folder.join(file), text).unwrap();
        }
        Self(folder)
    }

    fn settings(&self) -> PathBuf {
        self.0.join("settings.jsonc")
    }

    fn move_to_new_layout(&self) {
        fs::create_dir_all(self.0.join("user")).unwrap();
        fs::create_dir_all(self.0.join("app")).unwrap();
        for (from, to) in MOVES {
            fs::rename(self.0.join(from), self.0.join(to)).unwrap();
        }
    }
}

#[test]
fn the_settings_of_the_old_layout_read_the_new_one() {
    let folder = Folder::old("settings");
    load_light(&folder.settings(), false).unwrap();
    folder.move_to_new_layout();
    load_light(&folder.settings(), false).unwrap();

    let at = |name: &str| Some(folder.0.join(name));
    let files = personal_files(&folder.settings()).unwrap();
    assert_eq!(files.romaji, at("user/romaji.tsv"));
    assert_eq!(files.final_rules, at("user/final.tsv"));
    assert_eq!(files.symbols, at("user/symbols.tsv"));
    assert_eq!(files.bindings, at("user/bindings.tsv"));
    assert_eq!(files.learning, at("app/learning.tsv"));
    assert_eq!(files.user_dictionary, at("user/user_dictionary.tsv"));
    assert_eq!(files.dictionary, at("app/dictionaries/mozc.kdict"));
    let dictionaries: Vec<PathBuf> = [
        "app/dictionaries/mozc.kdict",
        "app/dictionaries/extra.kdict",
        "user/custom-dictionaries/mine.tsv",
    ]
    .into_iter()
    .map(|name| folder.0.join(name))
    .collect();
    assert_eq!(files.dictionaries, dictionaries);
    let conversion = conversion_settings(&folder.settings()).unwrap();
    assert_eq!(Some(conversion.model_resolved), at("app/models/model.gguf"));
}

#[test]
fn a_running_process_writes_the_history_where_it_has_moved() {
    let folder = Folder::old("history");
    let settings = load_light(&folder.settings(), false).unwrap();
    let store = settings.learning.clone().unwrap();
    store.set_paused(true).unwrap();
    assert!(folder.0.join("learning.tsv").is_file());
    folder.move_to_new_layout();
    let moved = folder.0.join("app/learning.tsv");
    fs::rename(folder.0.join("learning.tsv"), &moved).unwrap();
    assert!(store.paused());
    store.set_paused(false).unwrap();
    assert!(!folder.0.join("learning.tsv").exists());
    let text = fs::read_to_string(&moved).unwrap();
    assert_eq!(text.lines().filter(|line| line.starts_with("P\t")).count(), 2, "{text}");
}
