//! The settings read again when their files change, in a folder of each test's own.
use super::*;
use crate::{KakiumeContext, KakiumeKeyEvent, TEXT};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("kakiume-reload-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("user")).unwrap();
        fs::create_dir_all(root.join("app/dictionaries")).unwrap();
        let folder = Self(root);
        for (name, text) in [
            ("user/romaji.tsv", include_str!("../../examples/romaji.tsv")),
            ("user/keyevent.lua", include_str!("../../examples/keyevent.lua")),
        ] {
            fs::write(folder.0.join(name), text).unwrap();
        }
        folder.settings("");
        folder
    }
    fn settings(&self, extra: &str) {
        fs::write(
            self.0.join("settings.jsonc"),
            format!("{{\"romaji\": \"user/romaji.tsv\", \"keyevent\": \"user/keyevent.lua\"{extra}}}\n"),
        )
        .unwrap();
    }
    fn reading(&self) -> Reloading {
        Reloading::new(self.0.join("settings.jsonc"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn settings_are_read_again_when_a_file_changes() {
    let folder = Folder::new("change");
    let reading = folder.reading();
    let first = reading.settings().unwrap();
    assert!(Arc::ptr_eq(&first, &reading.settings().unwrap()));
    // what the IME reads again by itself changes nothing
    fs::write(folder.0.join("user/user_dictionary.tsv"), "# x\n").unwrap();
    fs::write(folder.0.join("app/learning.tsv"), "# x\n").unwrap();
    assert!(Arc::ptr_eq(&first, &reading.settings().unwrap()));

    fs::write(folder.0.join("user/romaji.tsv"), "[romaji]\nka\tか\nzz\tっっ\n").unwrap();
    let second = reading.settings().unwrap();
    assert!(!Arc::ptr_eq(&first, &second));

    // a file which cannot be read leaves them as they were, until it can
    folder.settings(", \"symbols\": \"user/symbols.tsv\"");
    assert!(Arc::ptr_eq(&second, &reading.settings().unwrap()));
    fs::write(
        folder.0.join("user/symbols.tsv"),
        include_str!("../../examples/symbols.tsv"),
    )
    .unwrap();
    assert!(!Arc::ptr_eq(&second, &reading.settings().unwrap()));
}

#[test]
fn an_error_is_read_again_once_the_files_change() {
    let folder = Folder::new("error");
    fs::remove_file(folder.0.join("user/romaji.tsv")).unwrap();
    let reading = folder.reading();
    assert!(reading.settings().is_err());
    fs::write(folder.0.join("user/romaji.tsv"), "[romaji]\nka\tか\n").unwrap();
    assert!(reading.settings().is_ok());
}

#[test]
fn a_dictionary_still_on_its_way_does_not_stop_input() {
    let folder = Folder::new("dictionary");
    folder.settings(
        ", \"dictionaries\": [{\"format\": \"kakiume-binary\", \"path\": \"app/dictionaries/mozc.kdict\"}]",
    );
    let settings = folder.reading().settings().unwrap();
    assert!(!settings.has_dictionary());
    // one which is not of the folder which arrives is still an error
    folder.settings(
        ", \"dictionaries\": [{\"format\": \"kakiume-binary\", \"path\": \"mine/words.kdict\"}]",
    );
    assert!(folder.reading().settings().is_err());
}

#[test]
fn a_context_takes_new_settings_between_inputs() {
    let folder = Folder::new("context");
    let reading = folder.reading();
    let mut context = KakiumeContext::with_settings(reading.settings().unwrap());
    let ascii = |context: &mut KakiumeContext, ch: char| {
        context.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: u32::from(ch),
            modifiers: 0,
        })
    };
    ascii(&mut context, 'k');
    assert!(!context.idle());
    fs::write(folder.0.join("user/romaji.tsv"), "[romaji]\nka\tきゃ\n").unwrap();
    let new = reading.settings().unwrap();
    let typed = ascii(&mut context, 'a').preedit;
    assert_eq!(typed, "か");
    context.finish();
    assert!(context.idle());
    context.take_settings(new.clone());
    assert!(Arc::ptr_eq(&context.base_settings, &new));
    ascii(&mut context, 'k');
    assert_eq!(ascii(&mut context, 'a').preedit, "きゃ");
}
