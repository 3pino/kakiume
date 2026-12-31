//! The first run of Kakiume on a computer (the pages' 初期設定): the files it starts with, the choice of the layout
//! and of the key that switches Japanese input. It is the first run while there is no `settings.jsonc`; the tool then
//! writes the standard files and leaves a mark, which stays until the pages are done. Without the mark, nothing here
//! writes anything: the settings of someone who uses Kakiume are never changed by opening 初期設定 again.

use crate::commands::Files;
use kakiume_core::layout;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::State;

const SETTINGS: &str = "settings.jsonc";
/// In `app/local/`, which stays on this computer.
const MARK: &str = "local/onboarding";
const ROMAJI: &str = include_str!("../../../examples/romaji.tsv");
const KANA: &str = include_str!("../../../examples/kana.tsv");
/// The first line of the key assignments written here: only such a file is written again.
const TOGGLE_HEADER: &str = "# 初期設定で指定した日本語入力の切り替えキー: ";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Romaji,
    Kana,
}

impl Layout {
    fn file(self) -> &'static str {
        match self {
            Self::Romaji => "romaji.tsv",
            Self::Kana => "kana.tsv",
        }
    }

    fn table(self) -> &'static str {
        match self {
            Self::Romaji => ROMAJI,
            Self::Kana => KANA,
        }
    }
}

fn write_if_missing(path: &Path, text: &str) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn mark(folder: &Path) -> PathBuf {
    layout::app_path(folder, MARK)
}

/// The standard files of a new folder. Does nothing when `settings.jsonc` is there.
fn prepare(folder: &Path) -> Result<(), String> {
    let settings = folder.join(SETTINGS);
    if settings.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    for sub in ["user", "app"] {
        let path = folder.join(sub);
        fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let mut names = Vec::new();
    for (name, text) in [
        (Layout::Romaji.file(), ROMAJI),
        ("symbols.tsv", kakiume_core::default_symbols()),
        (Layout::Kana.file(), KANA),
    ] {
        let path = layout::user_path(folder, name);
        write_if_missing(&path, text)?;
        names.push(layout::setting_name(&path, folder));
    }
    // The mark first: cut off before the settings are written, the next start does all of this again.
    write_if_missing(&mark(folder), "")?;
    let quoted = |name: &str| serde_json::Value::from(name).to_string();
    write_if_missing(
        &settings,
        &format!(
            "// Kakiume の設定。書き方: https://github.com/3pino/kakiume/blob/master/docs/configuration.md\n{{\n  \"romaji\": {},\n  \"symbols\": {}\n}}\n",
            quoted(&names[0]),
            quoted(&names[1]),
        ),
    )
}

/// At the tool's start, before the settings are read.
pub fn prepare_at_start() {
    let Ok(settings) = kakiume_core::default_path() else { return };
    let Some(folder) = settings.parent() else { return };
    if prepare(folder).is_err() {
        // This log takes no paths and no error messages (kakiume_core::diag)
        kakiume_core::diag::warn("onboarding: the first files are not written");
    }
}

/// The folder of a first run that is not finished; `None` for everyone else.
fn pending(files: &Files) -> Option<PathBuf> {
    if files.options.settings.is_some() || files.options.register.is_some() {
        return None;
    }
    let folder = files.folder()?;
    mark(folder).exists().then(|| folder.to_owned())
}

fn layout_of(settings: &Path) -> Option<Layout> {
    let named = kakiume_core::setting_string(settings, "romaji").ok()??;
    let name = Path::new(&named).file_name()?.to_str()?.to_owned();
    [Layout::Romaji, Layout::Kana].into_iter().find(|layout| layout.file() == name)
}

#[derive(Serialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingState {
    /// 初期設定 is not done yet: it opens by itself and may write.
    first: bool,
    windows: bool,
    /// No 半角/全角 key: a key to switch Japanese input is chosen.
    english_keyboard: bool,
    /// `None`: another table is in use.
    layout: Option<Layout>,
    dictionary: bool,
    model: bool,
    /// The switching key chosen here.
    toggle: Option<String>,
}

fn toggle_of(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(layout::user_path(folder, "bindings.tsv")).ok()?;
    Some(text.lines().next()?.strip_prefix(TOGGLE_HEADER)?.trim().to_owned())
}

fn state(files: &Files) -> OnboardingState {
    let settings = files.settings_path.as_deref();
    OnboardingState {
        first: pending(files).is_some(),
        windows: cfg!(windows),
        english_keyboard: crate::ime_setup::english_keyboard(),
        layout: settings.and_then(layout_of),
        dictionary: files.dictionaries().iter().any(|path| path.is_file()),
        model: settings
            .and_then(|path| kakiume_core::conversion_settings(path).ok())
            .is_some_and(|conversion| conversion.model_resolved.is_file()),
        toggle: files.folder().and_then(toggle_of),
    }
}

fn choose_layout(files: &Files, chosen: Layout) -> Result<(), String> {
    let folder = pending(files).ok_or("初期設定は完了しています")?;
    let path = layout::user_path(&folder, chosen.file());
    write_if_missing(&path, chosen.table())?;
    files.choose_romaji(path.clone(), &layout::setting_name(&path, &folder))
}

/// Whether `key` can switch Japanese input without taking a key that types.
fn can_toggle(key: &str) -> bool {
    let tokens: Vec<&str> = key.split(['>', '+']).collect();
    let command_modifier = |token: &str| {
        let token = token.strip_prefix('L').or_else(|| token.strip_prefix('R')).unwrap_or(token);
        matches!(token, "Ctrl" | "Alt" | "Win")
    };
    let function_key = |token: &str| token.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok());
    tokens.iter().any(|token| command_modifier(token))
        || tokens.iter().any(|token| function_key(token) || matches!(*token, "Henkan" | "Muhenkan" | "Zenhan"))
        || (tokens.iter().any(|token| token.ends_with("Shift")) && tokens.last() == Some(&"Space"))
}

/// The standard key assignments with `key` switching Japanese input on and off.
fn toggle_table(key: &str) -> Result<String, String> {
    if !can_toggle(key) {
        return Err("このキーは使えません".into());
    }
    let standard = kakiume_core::default_bindings();
    let taken = standard.lines().filter(|line| !line.starts_with('#')).any(|line| {
        let mut fields = line.split_whitespace();
        let (_, bound, command) = (fields.next(), fields.next(), fields.next());
        bound == Some(key) && !matches!(command, Some("ime_on" | "ime_off"))
    });
    if taken {
        return Err("このキーは使われています".into());
    }
    let kept: String = standard
        .lines()
        .filter(|line| line.starts_with('#') || line.split_whitespace().nth(1) != Some(key))
        .map(|line| format!("{line}\n"))
        .collect();
    let table = format!(
        "{TOGGLE_HEADER}{key}\n{kept}\ninput\t{key}\time_off\nconversion\t{key}\time_off\nimeoff\t{key}\time_on\n"
    );
    kakiume_core::check_bindings(&table, "bindings.tsv")?;
    Ok(table)
}

fn choose_toggle(files: &Files, key: &str) -> Result<(), String> {
    let folder = pending(files).ok_or("初期設定は完了しています")?;
    let table = toggle_table(key)?;
    let path = layout::user_path(&folder, "bindings.tsv");
    // A bindings.tsv that was not written here is the user's
    if path.exists() && toggle_of(&folder).is_none() {
        return Err("bindings.tsv があるため、キー割り当てで変更してください".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(&path, table).map_err(|e| format!("{}: {e}", path.display()))?;
    files.choose_bindings(path.clone(), &layout::setting_name(&path, &folder))
}

fn finish(files: &Files) -> Result<(), String> {
    let Some(folder) = pending(files) else { return Ok(()) };
    let mark = mark(&folder);
    fs::remove_file(&mark).map_err(|e| format!("{}: {e}", mark.display()))
}

#[tauri::command]
pub fn onboarding_state(files: State<Files>) -> OnboardingState {
    state(&files)
}

#[tauri::command]
pub fn onboarding_layout(files: State<Files>, layout: Layout) -> Result<OnboardingState, String> {
    choose_layout(&files, layout)?;
    Ok(state(&files))
}

#[tauri::command]
pub fn onboarding_toggle(files: State<Files>, key: String) -> Result<OnboardingState, String> {
    choose_toggle(&files, &key)?;
    Ok(state(&files))
}

#[tauri::command]
pub fn onboarding_finish(files: State<Files>) -> Result<(), String> {
    finish(&files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Options, Page};

    fn temporary(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kakiume-onboarding-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The tool's files as `Files::new` makes them for the default folder.
    fn files(folder: &Path) -> Files {
        let options = Options { settings: Some(folder.join(SETTINGS)), page: Page::History, register: None };
        let mut files = Files::new(options);
        files.options.settings = None;
        files
    }

    #[test]
    fn a_new_folder_gets_the_standard_files_and_the_mark() {
        let folder = temporary("new");
        prepare(&folder).unwrap();
        let settings = folder.join(SETTINGS);
        for name in ["user/romaji.tsv", "user/kana.tsv", "user/symbols.tsv", "app/local/onboarding"] {
            assert!(folder.join(name).is_file(), "{name}");
        }
        let loaded = kakiume_core::personal_files(&settings).unwrap();
        assert_eq!(loaded.romaji, Some(folder.join("user/romaji.tsv")));
        assert_eq!(layout_of(&settings), Some(Layout::Romaji));

        let files = files(&folder);
        assert!(pending(&files).is_some());
        choose_layout(&files, Layout::Kana).unwrap();
        assert_eq!(layout_of(&settings), Some(Layout::Kana));
        assert_eq!(files.romaji(), Some(folder.join("user/kana.tsv")));
        // What the input method loads is the chosen table
        assert!(kakiume_core::check_settings(&settings).is_ok());

        finish(&files).unwrap();
        assert!(pending(&files).is_none());
        assert!(choose_layout(&files, Layout::Romaji).is_err());
        assert!(choose_toggle(&files, "Shift>Space").is_err());
        assert_eq!(layout_of(&settings), Some(Layout::Kana));
        // Prepared again, nothing changes
        prepare(&folder).unwrap();
        assert!(pending(&files).is_none());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn the_settings_of_someone_who_uses_kakiume_are_left_alone() {
        let folder = temporary("used");
        let settings = folder.join(SETTINGS);
        fs::write(&settings, "{ \"romaji\": \"mine.tsv\" }").unwrap();
        prepare(&folder).unwrap();
        assert_eq!(fs::read_to_string(&settings).unwrap(), "{ \"romaji\": \"mine.tsv\" }");
        assert!(!folder.join("user").exists() && !folder.join("app").exists());
        let files = files(&folder);
        assert!(pending(&files).is_none());
        assert_eq!(state(&files).layout, None);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn tables_that_are_there_are_not_replaced() {
        let folder = temporary("tables");
        fs::write(folder.join("romaji.tsv"), "[romaji]\nA\tあ\n").unwrap();
        prepare(&folder).unwrap();
        assert_eq!(fs::read_to_string(folder.join("romaji.tsv")).unwrap(), "[romaji]\nA\tあ\n");
        assert_eq!(layout_of(&folder.join(SETTINGS)), Some(Layout::Romaji));
        assert_eq!(
            kakiume_core::personal_files(&folder.join(SETTINGS)).unwrap().romaji,
            Some(folder.join("romaji.tsv"))
        );
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn the_chosen_key_switches_japanese_input() {
        let folder = temporary("toggle");
        prepare(&folder).unwrap();
        let files = files(&folder);
        choose_toggle(&files, "Shift>Space").unwrap();
        choose_toggle(&files, "Ctrl>Backquote").unwrap();
        let text = fs::read_to_string(folder.join("user/bindings.tsv")).unwrap();
        assert!(text.contains("imeoff\tCtrl>Backquote\time_on"));
        assert!(!text.contains("Shift>Space"));
        assert_eq!(toggle_of(&folder), Some("Ctrl>Backquote".into()));
        assert!(kakiume_core::check_settings(&folder.join(SETTINGS)).is_ok());

        // Not a key that types, nor one with another use
        for key in ["Space", "A", "Shift>A", "Enter"] {
            assert!(choose_toggle(&files, key).is_err(), "{key}");
        }
        for key in ["Ctrl>Delete", "Henkan"] {
            assert!(choose_toggle(&files, key).is_err(), "{key}");
        }
        for key in ["Alt>Backquote", "Ctrl>Space", "RAlt", "F13", "Zenhan"] {
            assert!(toggle_table(key).is_ok(), "{key}");
        }
        // The user's own file is left alone
        fs::write(folder.join("user/bindings.tsv"), "input\tSpace\tconvert\n").unwrap();
        assert!(choose_toggle(&files, "Shift>Space").is_err());
        let _ = fs::remove_dir_all(folder);
    }
}
