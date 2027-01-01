use super::*;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Folder(PathBuf);
impl Folder {
    fn new(settings: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "kakiume-check-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        let folder = Self(path);
        folder.write("romaji.tsv", "a\tあ\n");
        folder.write("settings.jsonc", settings);
        folder
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }
    fn check(&self) -> CheckReport {
        check_all(&self.0.join("settings.jsonc"))
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_command_which_does_not_exist_is_an_error_with_its_line() {
    let folder = Folder::new(r#"{"romaji": "romaji.tsv", "bindings": "bindings.tsv"}"#);
    folder.write("bindings.tsv", "# keys\ninput\tCtrl>J\thiragana_commit\ninput\tSpace\tconvert\n");
    let report = folder.check();
    let file = folder.0.join("bindings.tsv").display().to_string();
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(report.errors[0].starts_with(&format!("{file}:2: unknown command \"hiragana_commit\"")));
    assert!(report.warnings.is_empty());
}

#[test]
fn names_nothing_reads_are_warnings() {
    let folder = Folder::new(
        r#"{"romaji": "romaji.tsv", "learnning": {}, "appearance": {"preedit": {"colour": "red"}}}"#,
    );
    let report = folder.check();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    assert!(report.warnings[0].ends_with("unknown setting \"learnning\""));
    assert!(report.warnings[1].ends_with("unknown setting \"appearance.preedit.colour\""));
}

#[test]
fn every_broken_table_is_reported_once() {
    let folder = Folder::new(r#"{"romaji": "romaji.tsv", "symbols": "symbols.tsv"}"#);
    folder.write("romaji.tsv", "a\tあ\na\tい\n");
    folder.write("symbols.tsv", "[[unknown]]\n");
    let report = folder.check();
    assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
    assert!(report.errors[0].contains("romaji.tsv:2"), "{:?}", report.errors);
    assert!(report.errors[1].contains("symbols.tsv:1"), "{:?}", report.errors);

    assert_eq!(Folder::new("{ broken").check().errors.len(), 1);
    let missing = check_all(Path::new("/nonexistent/settings.jsonc"));
    assert_eq!(missing.errors.len(), 1);
}

#[test]
fn the_examples_are_clean() {
    let report = check_all(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/settings.jsonc"));
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn every_name_the_loader_reads_is_known() {
    let mut read = BTreeSet::new();
    for source in [include_str!("config.rs"), include_str!("modes.rs")] {
        let code: String = source.split_whitespace().collect();
        for before in ["settings.get::<Value>(\"", "field_string(&settings,\"", "settings.get(\""] {
            for (at, _) in code.match_indices(before) {
                read.insert(code[at + before.len()..].split('"').next().unwrap().to_owned());
            }
        }
    }
    assert!(read.contains("romaji") && read.contains("modes"), "{read:?}");
    for name in &read {
        assert!(KEYS.contains(&name.as_str()), "{name} is read but not in KEYS");
    }
}
