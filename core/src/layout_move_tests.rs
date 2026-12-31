//! The move into `user/` and `app/`, in a folder of each test's own.
use super::*;
use crate::config::{conversion_settings, personal_files};
use crate::learning::{Clause, Store};
use crate::userdict::{self, Entry, Pos};
use std::collections::BTreeSet;

const WRITTEN: &str = r#"{
  "romaji": "romaji.tsv", "final": "final.tsv", "symbols": "symbols.tsv", "bindings": "bindings.tsv",
  "keyevent": "keyevent.lua", "learning": {}, "user_dictionary": {},
  "dictionaries": [{"format": "kakiume-binary", "path": "mozc.kdict"},
                   {"format": "kakiume-binary", "path": "listed.kdict"}],
  "disabled_dictionaries": ["off.kdict"],
  "conversion": {"model": "models/model.gguf"}
}"#;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn empty(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("kakiume-into-layout-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn install(name: &str) -> Self {
        let folder = Self::empty(name);
        for (name, text) in [
            (SETTINGS, WRITTEN),
            ("romaji.tsv", include_str!("../../examples/romaji.tsv")),
            ("final.tsv", "N\tん\n"),
            ("symbols.tsv", include_str!("../../examples/symbols.tsv")),
            ("bindings.tsv", include_str!("../../examples/bindings.tsv")),
            ("keyevent.lua", include_str!("../../examples/keyevent.lua")),
            ("other.lua", "-- not chosen\n"),
            ("mozc.kdict", "base"),
            ("listed.kdict", "listed"),
            ("unlisted.kdict", "unlisted"),
            ("dictionaries/extra.kdict", "extra"),
            ("custom-dictionaries/mine.tsv", "じしょ\t辞書\n"),
            ("special-characters/greek.tsv", "alpha\tα\n"),
            ("models/model.gguf", "model"),
            (OLD_MODEL, "old model"),
            ("settings.json", "{}"),
            ("settings.lua", "return {}"),
            ("settings.lua.bak-before-tsv", "return {}"),
            ("romaji.lua", "return {}"),
            ("diag/old.log", "old\n"),
            ("local/migration-state.json", "{\"schemaVersion\":1,\"migratedIds\":[\"data\"]}"),
            ("logs/kakiume.log", "log\n"),
            ("mode_learning.tsv", "# kakiume-mode-learning 1\nM\tone\tgreek\tα\n"),
            ("notes.txt", "not Kakiume's"),
            (".git/config", "not Kakiume's"),
        ] {
            folder.write(name, text);
        }
        folder.learn("learning.tsv", "はじめ");
        folder.word("user_dictionary.tsv", "とうろく");
        folder
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn has(&self, name: &str) -> bool {
        present(&self.0.join(name))
    }

    fn learn(&self, file: &str, surface: &str) {
        fs::create_dir_all(self.0.join(file).parent().unwrap()).unwrap();
        let clause = Clause {
            reading: "よみ".into(),
            surface: surface.into(),
            manual: true,
            joined: false,
            learn: true,
        };
        Store::open_lazy(self.0.join(file), 0.0).learn(None, &[clause]).unwrap();
    }

    fn learned(&self, file: &str) -> BTreeSet<String> {
        let store = Store::open(self.0.join(file), 0.0).unwrap();
        store.items().unwrap().into_iter().map(|item| item.surface).collect()
    }

    fn word(&self, file: &str, reading: &str) {
        let path = self.0.join(file);
        let (mut words, _) = userdict::read(&path).unwrap();
        words.push(Entry {
            reading: reading.into(),
            surface: "登録".into(),
            pos: Pos::Noun,
            comment: String::new(),
        });
        userdict::write(&path, &words).unwrap();
    }

    fn words(&self, file: &str) -> BTreeSet<String> {
        userdict::read(&self.0.join(file)).unwrap().0.into_iter().map(|word| word.reading).collect()
    }

    fn top(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn run(&self) -> Moved {
        move_folder(&self.0, &|| false).unwrap()
    }

    /// What Kakiume reads from each place the settings name; the dictionaries in any order.
    fn contents(&self) -> (Vec<Vec<u8>>, BTreeSet<Vec<u8>>) {
        let settings = self.0.join(SETTINGS);
        let files = personal_files(&settings).unwrap();
        let model = conversion_settings(&settings).unwrap().model_resolved;
        let read = |path: PathBuf| fs::read(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
        let one = [files.romaji, files.final_rules, files.symbols, files.bindings, files.learning, files.user_dictionary]
            .into_iter()
            .map(|path| path.unwrap())
            .chain([model])
            .map(read)
            .collect();
        (one, files.dictionaries.into_iter().map(read).collect())
    }
}

#[test]
fn an_install_moves_and_reads_the_same() {
    let folder = Folder::install("install");
    let before = folder.contents();
    let moved = folder.run();
    assert_eq!(moved.left, 0);
    assert_eq!(folder.top(), [".git", "app", "notes.txt", "settings.jsonc", "unlisted.kdict", "user"]);
    assert_eq!(folder.read(SETTINGS), WRITTEN);
    for name in [
        "user/romaji.tsv",
        "user/other.lua",
        "unlisted.kdict",
        "user/custom-dictionaries/listed.kdict",
        "user/custom-dictionaries/mine.tsv",
        "user/special-characters/greek.tsv",
        "user/user_dictionary.tsv",
        "app/dictionaries/mozc.kdict",
        "app/dictionaries/extra.kdict",
        "app/models/model.gguf",
        "app/learning.tsv",
        "app/mode_learning.tsv",
        "app/local/migration-state.json",
        "app/logs/kakiume.log",
        "app/old/settings.json",
        "app/old/settings.lua",
        "app/old/settings.lua.bak-before-tsv",
        "app/old/romaji.lua",
        "app/old/diag/old.log",
        "app/old/models/zenz-v3-small-Q5_K_M.gguf",
    ] {
        assert!(folder.has(name), "{name}");
    }
    assert_eq!(folder.contents(), before);
    assert_eq!(folder.run(), Moved::default(), "a second run moves nothing");
}

#[test]
fn nothing_moves_while_an_old_version_runs_or_the_settings_cannot_be_read() {
    let folder = Folder::install("busy");
    let before = folder.top();
    assert!(move_folder(&folder.0, &|| true).is_err());
    assert_eq!(folder.top(), before);
    folder.write(SETTINGS, "{");
    assert!(move_folder(&folder.0, &|| false).is_err());
    assert_eq!(folder.top(), before);
}

#[test]
fn a_new_install_gets_the_new_layout() {
    let folder = Folder::empty("new");
    folder.write("local/migration-state.json", "{\"schemaVersion\":1,\"migratedIds\":[\"data\"]}");
    folder.run();
    assert_eq!(folder.top(), ["app", "user"]);
    assert!(folder.has("app/local/migration-state.json"));
    // Once moved, a Kakiume that runs does not matter.
    assert_eq!(move_folder(&folder.0, &|| true), Ok(Moved::default()));
}

#[test]
fn files_of_one_name_lose_nothing() {
    let folder = Folder::install("both");
    folder.learn("app/learning.tsv", "あと");
    folder.word("user/user_dictionary.tsv", "あたらしい");
    folder.write("user/romaji.tsv", "[romaji]\nka\tか\n");
    folder.write("user/final.tsv", "N\tん\n");
    folder.write("app/dictionaries/newer.kdict", "newer");
    folder.write("app/local/migration-state.json", "{\"schemaVersion\":1,\"migratedIds\":[\"other\"]}");
    let romaji = folder.read("romaji.tsv");
    let moved = folder.run();
    assert_eq!(moved.left, 1, "the other romaji table stays");
    assert_eq!(folder.learned("app/learning.tsv"), ["あと".to_owned(), "はじめ".to_owned()].into());
    assert_eq!(folder.words("user/user_dictionary.tsv"), ["あたらしい".to_owned(), "とうろく".to_owned()].into());
    assert_eq!(folder.learned("app/old/learning.tsv"), ["はじめ".to_owned()].into());
    assert_eq!(folder.words("app/old/user_dictionary.tsv"), ["とうろく".to_owned()].into());
    assert_eq!(folder.read("romaji.tsv"), romaji);
    assert_eq!(folder.read("user/romaji.tsv"), "[romaji]\nka\tか\n");
    assert!(!folder.has("final.tsv") && folder.has("app/old/final.tsv"));
    assert!(folder.has("app/dictionaries/newer.kdict") && folder.has("app/dictionaries/extra.kdict"));
    assert!(!folder.has("local") && folder.has("app/old/local/migration-state.json"));
    let record = folder.read("app/local/migration-state.json");
    assert!(record.contains("\"data\"") && record.contains("\"other\""), "{record}");
    // Once more, with the same names taken in app/old/
    folder.learn("learning.tsv", "また");
    folder.run();
    assert_eq!(folder.learned("app/learning.tsv").len(), 3);
    assert!(!folder.has("learning.tsv"));
    assert_eq!(folder.learned("app/old/learning.tsv"), ["はじめ".to_owned()].into());
}

#[test]
fn a_move_that_stopped_finishes() {
    let folder = Folder::install("stopped");
    let before = folder.contents();
    for name in ["user", "app/dictionaries"] {
        fs::create_dir_all(folder.0.join(name)).unwrap();
    }
    // Some files moved, and halfway through a folder
    fs::rename(folder.0.join("dictionaries/extra.kdict"), folder.0.join("app/dictionaries/extra.kdict")).unwrap();
    fs::rename(folder.0.join("symbols.tsv"), folder.0.join("user/symbols.tsv")).unwrap();
    assert_eq!(folder.contents(), before, "read the same halfway");
    assert_eq!(folder.run().left, 0);
    assert_eq!(folder.top(), [".git", "app", "notes.txt", "settings.jsonc", "unlisted.kdict", "user"]);
    assert_eq!(folder.contents(), before);
}

#[test]
fn a_taken_name_is_not_written_over() {
    let folder = Folder::empty("taken");
    folder.write("a", "a");
    folder.write("b", "b");
    assert!(rename_to_free(&folder.0.join("a"), &folder.0.join("b")).is_err());
    assert_eq!((folder.read("a"), folder.read("b")), ("a".into(), "b".into()));
    rename_to_free(&folder.0.join("a"), &folder.0.join("c")).unwrap();
    assert_eq!(folder.read("c"), "a");
}

#[test]
fn nothing_moves_while_another_kakiume_holds_a_lock() {
    let folder = Folder::install("locked");
    folder.write("local/reload.lock", "");
    let before = folder.top();
    let lock = OpenOptions::new().read(true).write(true).open(folder.0.join("local/reload.lock")).unwrap();
    lock.lock().unwrap();
    assert!(move_folder(&folder.0, &|| false).is_err());
    // Only the folders that the move itself made are new
    let mut expected = before;
    expected.extend([APP.to_owned(), USER.to_owned()]);
    expected.sort();
    assert_eq!(folder.top(), expected);
    drop(lock);
    assert_eq!(folder.run().left, 0);
    assert!(folder.has("app/local/reload.lock"));
}

#[cfg(unix)]
#[test]
fn what_a_link_needs_stays() {
    use std::os::unix::fs::symlink;
    let folder = Folder::install("links");
    let outside = Folder::empty("links-outside");
    outside.write("shared.kdict", "shared");
    // A link of the user's at the top, one out of a folder, one within a folder, and one from outside
    symlink("other.lua", folder.0.join("chosen.lua")).unwrap();
    let up = Path::new("../..").join(outside.0.file_name().unwrap());
    symlink(up.join("shared.kdict"), folder.0.join("dictionaries/shared.kdict")).unwrap();
    symlink("mine.tsv", folder.0.join("custom-dictionaries/alias.tsv")).unwrap();
    symlink(folder.0.join("symbols.tsv"), outside.0.join("symbols.tsv")).unwrap();
    let named = WRITTEN.replace("\"symbols.tsv\"", &format!("{:?}", outside.0.join("symbols.tsv")));
    folder.write(SETTINGS, &named);
    let before = folder.contents();

    folder.run();
    for name in ["chosen.lua", "other.lua", "dictionaries/extra.kdict", "dictionaries/shared.kdict", "symbols.tsv"] {
        assert!(folder.has(name), "{name}");
    }
    assert_eq!(folder.read("chosen.lua"), "-- not chosen\n");
    assert_eq!(folder.read("dictionaries/shared.kdict"), "shared");
    assert_eq!(folder.read("user/custom-dictionaries/alias.tsv"), "じしょ\t辞書\n");
    assert_eq!(folder.contents(), before);
}

#[cfg(windows)]
#[test]
fn the_editor_in_a_superseded_folder_sees_an_old_version() {
    let local = Folder::empty("superseded");
    local.write("kakiume/releases/one/kakiume_core.dll", "an older version");
    let beside = local.0.join("kakiume/releases/one");
    assert!(!loaded_beside(&beside, &local.0), "the folder of the installed version");
    local.write("kakiume/releases/one/superseded", "");
    assert!(loaded_beside(&beside, &local.0), "an application loaded it and started this editor");
}

#[cfg(windows)]
#[test]
fn a_loaded_library_counts_as_in_use() {
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> isize;
        fn FreeLibrary(module: isize) -> i32;
    }
    use std::os::windows::ffi::OsStrExt;

    let folder = Folder::empty("loaded");
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/version.dll");
    let library = folder.0.join("releases/one").join(LIBRARY);
    fs::create_dir_all(library.parent().unwrap()).unwrap();
    fs::copy(system, &library).unwrap();
    let installed = folder.0.join("releases/two").join(LIBRARY);
    fs::create_dir_all(installed.parent().unwrap()).unwrap();
    fs::write(&installed, "another version").unwrap();
    folder.write("unregistered.dll", "a version that is not registered");

    assert!(!other_loaded(&folder.0, Some(&installed)));
    assert!(other_loaded(&folder.0, Some(&folder.0.join("unregistered.dll"))));
    let name: Vec<u16> = library.as_os_str().encode_wide().chain([0]).collect();
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    assert_ne!(module, 0);
    assert!(other_loaded(&folder.0, Some(&installed)), "another version is loaded");
    assert!(!other_loaded(&folder.0, Some(&library)), "the installed version is loaded");
    unsafe { FreeLibrary(module) };
    assert!(!other_loaded(&folder.0, Some(&installed)));
}
