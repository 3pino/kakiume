//! The modes page: `mode_options` and `modes` of settings.jsonc, and the mode tables
//! (`special-characters/<name>.tsv`, lines of `reading<TAB>surface`). Untouched table lines
//! stay verbatim; an edited row is written back tab-separated.
use crate::commands::{open_text_file, Files};
use kakiume_core::{
    default_mode_tables, layout, math_is_greek_math, mode_name_problem, modes_config, parse_mode_table, CaseRule,
    ModesConfig, MODE_TABLE_DIR,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tauri::State;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TableLine {
    /// `row`, or `other` (blank, comment or unreadable).
    kind: String,
    /// The line as written.
    text: String,
    reading: String,
    surface: String,
    /// Set by the page when it edited a row.
    edited: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Mode {
    name: String,
    /// `None`: as `mode_options`.
    auto_commit: Option<bool>,
    case: Option<String>,
    /// `None`: the mode's own table.
    files: Option<Vec<String>>,
    /// The lines of the own table (empty with `files`).
    lines: Vec<TableLine>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Modes {
    auto_commit: bool,
    case: String,
    modes: Vec<Mode>,
}

#[derive(Serialize)]
pub struct ModesPage {
    data: Modes,
    /// Changes when the files are changed outside the page.
    stamp: String,
}

#[derive(Serialize)]
pub struct BundledTable {
    name: &'static str,
    lines: Vec<TableLine>,
}

fn settings_path(files: &Files) -> Result<&Path, String> {
    files
        .settings_path
        .as_deref()
        .ok_or_else(|| "設定ファイルの場所がわかりません".to_owned())
}

fn settings_of(path: &Path) -> Result<Value, String> {
    if path.exists() {
        kakiume_core::settings_value(path)
    } else {
        Ok(json!({}))
    }
}

fn table_path(folder: &Path, name: &str) -> PathBuf {
    layout::user_path(folder, format!("{MODE_TABLE_DIR}/{name}.tsv"))
}

/// The names of the tables in the mode folder, of either layout.
fn table_names(folder: &Path) -> Vec<String> {
    layout::places(folder, MODE_TABLE_DIR)
        .iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "tsv"))
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
        .filter(|name| mode_name_problem(name).is_none())
        .collect()
}

/// The names of the modes the settings and the mode folder define.
pub fn names(files: &Files) -> Vec<String> {
    let Ok(path) = settings_path(files) else {
        return Vec::new();
    };
    let config = settings_of(path)
        .and_then(|value| modes_config(&value))
        .unwrap_or_default();
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut names: Vec<String> = config.modes.keys().cloned().collect();
    names.extend(table_names(folder));
    if math_is_greek_math(folder, &config) {
        names.retain(|name| name != "math");
    }
    names.sort();
    names.dedup();
    names
}

fn lines_of(source: &str) -> Vec<TableLine> {
    source
        .lines()
        .map(|line| {
            let (rows, _) = parse_mode_table(line);
            let (kind, reading, surface) = match rows.into_iter().next() {
                Some((reading, surface)) => ("row", reading, surface),
                None => ("other", String::new(), String::new()),
            };
            TableLine {
                kind: kind.into(),
                text: line.into(),
                reading,
                surface,
                edited: false,
            }
        })
        .collect()
}

fn text_of(mode: &Mode) -> Result<String, String> {
    let mut out = String::new();
    let mut row = 0;
    for line in &mode.lines {
        if line.kind == "row" {
            row += 1;
        }
        if line.kind == "row" && line.edited {
            let place = format!("「{}」の {row} 行目", mode.name);
            if line.reading.is_empty() || line.surface.is_empty() {
                return Err(format!("{place}: 読みと文字を入力してください"));
            }
            if line.reading.chars().any(char::is_whitespace) {
                return Err(format!("{place}: 読みに空白は使えません"));
            }
            let written = format!("{}\t{}", line.reading, line.surface);
            // What is written must read back as this row (`#` first would be a comment).
            if parse_mode_table(&written).0 != [(line.reading.clone(), line.surface.clone())] {
                return Err(format!("{place}: 保存できない文字があります"));
            }
            out.push_str(&written);
        } else {
            out.push_str(&line.text);
        }
        out.push('\n');
    }
    Ok(out)
}

fn page_of(folder: &Path, config: &ModesConfig) -> Result<Modes, String> {
    // While `math` is an old name of `greek_math`, a table left from it is no mode, and its options are greek_math's.
    let merged = math_is_greek_math(folder, config);
    let mut config = config.clone();
    if merged {
        config.merge_math();
    }
    let mut all: BTreeMap<String, Mode> = BTreeMap::new();
    let blank = |name: &str| Mode {
        name: name.to_owned(),
        auto_commit: None,
        case: None,
        files: None,
        lines: Vec::new(),
    };
    for name in table_names(folder).into_iter().filter(|name| !(merged && name == "math")) {
        all.insert(name.clone(), blank(&name));
    }
    for (name, entry) in &config.modes {
        let mode = all.entry(name.clone()).or_insert_with(|| blank(name));
        mode.auto_commit = entry.auto_commit;
        mode.case = entry.case.map(|case| case.name().to_owned());
        mode.files = entry.files.clone();
    }
    for mode in all.values_mut().filter(|mode| mode.files.is_none()) {
        let path = table_path(folder, &mode.name);
        match std::fs::read_to_string(&path) {
            Ok(text) => mode.lines = lines_of(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    Ok(Modes {
        auto_commit: config.defaults.auto_commit,
        case: config.defaults.case.name().to_owned(),
        modes: all.into_values().collect(),
    })
}

fn load(settings: &Path) -> Result<ModesPage, String> {
    let folder = settings.parent().unwrap_or(Path::new("."));
    let data = page_of(folder, &modes_config(&settings_of(settings)?)?)?;
    let stamp = serde_json::to_string(&data).map_err(|error| error.to_string())?;
    Ok(ModesPage { data, stamp })
}

fn check(data: &Modes) -> Result<(), String> {
    if CaseRule::parse(&data.case).is_none() {
        return Err("大文字と小文字の指定が正しくありません".into());
    }
    let mut seen = Vec::new();
    for mode in &data.modes {
        if let Some(problem) = mode_name_problem(&mode.name) {
            return Err(format!("「{}」: {problem}", mode.name));
        }
        // Table files differ only in case on Windows.
        let folded = mode.name.to_lowercase();
        if seen.contains(&folded) {
            return Err(format!("「{}」: 同じ名前のモードがあります", mode.name));
        }
        seen.push(folded);
        if mode
            .case
            .as_deref()
            .is_some_and(|case| CaseRule::parse(case).is_none())
        {
            return Err("大文字と小文字の指定が正しくありません".into());
        }
        match &mode.files {
            Some(files) if files.is_empty() || files.iter().any(|file| file.trim().is_empty()) => {
                return Err(format!("「{}」: 辞書を指定してください", mode.name));
            }
            Some(_) => (),
            None => {
                text_of(mode)?;
            }
        }
    }
    Ok(())
}

/// The `modes` member for the page's data: modes with anything to say.
fn modes_member(data: &Modes) -> Map<String, Value> {
    let mut modes = Map::new();
    for mode in &data.modes {
        let mut entry = Map::new();
        if let Some(files) = &mode.files {
            entry.insert("files".into(), json!(files));
        }
        if let Some(auto_commit) = mode.auto_commit {
            entry.insert("auto_commit".into(), json!(auto_commit));
        }
        if let Some(case) = &mode.case {
            entry.insert("case".into(), json!(case));
        }
        if !entry.is_empty() {
            modes.insert(mode.name.clone(), Value::Object(entry));
        }
    }
    modes
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let temporary = path.with_extension("tsv.tmp");
    std::fs::write(&temporary, text).map_err(failed)?;
    std::fs::rename(&temporary, path).map_err(failed)
}

fn save(settings: &Path, data: &Modes) -> Result<(), String> {
    check(data)?;
    let folder = settings.parent().unwrap_or(Path::new("."));
    let value = settings_of(settings)?;
    let config = modes_config(&value)?;
    let before = page_of(folder, &config)?;
    for mode in data.modes.iter().filter(|mode| mode.files.is_none()) {
        let path = table_path(folder, &mode.name);
        let text = text_of(mode)?;
        // A new mode gets its file even without rows: the file is what keeps the mode.
        let known = before.modes.iter().any(|old| old.name == mode.name);
        match std::fs::read_to_string(&path) {
            Ok(current) if current == text => (),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && known && text.is_empty() => {}
            _ => write(&path, &text)?,
        }
    }
    // The table of a removed mode goes with it: its own, or the one of its name among
    // its files. A table another mode uses stays.
    let used: Vec<PathBuf> = data
        .modes
        .iter()
        .flat_map(|mode| mode.files.iter().flatten())
        .map(|file| layout::current(&folder.join(file), folder))
        .collect();
    for removed in before
        .modes
        .iter()
        .filter(|old| !data.modes.iter().any(|mode| mode.name == old.name))
    {
        let path = table_path(folder, &removed.name);
        let own = removed
            .files
            .as_ref()
            .is_none_or(|files| files.iter().any(|file| layout::current(&folder.join(file), folder) == path));
        if own && path.is_file() && !used.contains(&path) {
            std::fs::remove_file(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    // settings.jsonc is rewritten only for what changed, so its comments stay otherwise.
    let options_changed = data.auto_commit != config.defaults.auto_commit
        || data.case != config.defaults.case.name();
    let modes = modes_member(data);
    let modes_changed = modes != modes_member(&before);
    if (options_changed || modes_changed) && !settings.exists() {
        write(settings, "{}\n")?;
    }
    if options_changed {
        let options = json!({"auto_commit": data.auto_commit, "case": data.case});
        kakiume_core::set_setting_json(settings, "mode_options", &options)?;
    }
    if modes_changed {
        kakiume_core::set_setting_json(settings, "modes", &Value::Object(modes))?;
    }
    // greek_math may have the symbols of math now. The save itself has succeeded.
    let _ = kakiume_core::update_bundled_tables(settings);
    Ok(())
}

#[tauri::command]
pub fn modes_load(files: State<Files>) -> Result<ModesPage, String> {
    load(settings_path(&files)?)
}

#[tauri::command]
pub fn modes_stamp(files: State<Files>) -> Option<String> {
    Some(load(settings_path(&files).ok()?).ok()?.stamp)
}

#[tauri::command]
pub fn modes_check(data: Modes) -> Option<String> {
    check(&data).err()
}

#[tauri::command]
pub fn modes_save(files: State<Files>, data: Modes) -> Result<(), String> {
    save(settings_path(&files)?, &data)
}

/// The bundled tables, for adding them as modes.
#[tauri::command]
pub fn modes_bundled() -> Vec<BundledTable> {
    default_mode_tables()
        .iter()
        .map(|(name, text)| BundledTable {
            name,
            lines: lines_of(text),
        })
        .collect()
}

/// The dictionaries and tables in the settings folder, as paths a mode can name.
#[tauri::command]
pub fn modes_files(files: State<Files>) -> Vec<String> {
    settings_path(&files)
        .ok()
        .and_then(Path::parent)
        .map_or_else(Vec::new, dictionaries_in)
}

fn dictionaries_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for (directory, extensions) in [
        ("", &["kdict"][..]),
        ("dictionaries", &["kdict"]),
        ("custom-dictionaries", &["tsv", "kdict"]),
        (MODE_TABLE_DIR, &["tsv"]),
    ] {
        let dirs = if directory.is_empty() {
            vec![folder.to_owned()]
        } else {
            layout::places(folder, directory).to_vec()
        };
        // Of two files with one name, the one of the new layout.
        let mut files: Vec<(std::ffi::OsString, PathBuf)> = Vec::new();
        for entry in dirs.iter().flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten()) {
            let path = entry.path();
            let known = files.iter().any(|(name, _)| *name == entry.file_name());
            if !known
                && path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extensions.contains(&extension))
            {
                files.push((entry.file_name(), path));
            }
        }
        files.sort();
        found.extend(files.iter().map(|(_, path)| layout::setting_name(path, folder)));
    }
    found
}

/// Opens a mode's table file with the OS's program.
#[tauri::command]
pub fn modes_open(files: State<Files>, name: String) -> Result<(), String> {
    let settings = settings_path(&files)?;
    if mode_name_problem(&name).is_some() {
        return Err(format!("「{name}」の表はありません"));
    }
    let path = table_path(settings.parent().unwrap_or(Path::new(".")), &name);
    if !path.is_file() {
        return Err(format!("「{name}」の表はありません"));
    }
    open_text_file(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kakiume-tool-modes-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn row(reading: &str, surface: &str) -> TableLine {
        TableLine {
            kind: "row".into(),
            text: String::new(),
            reading: reading.into(),
            surface: surface.into(),
            edited: true,
        }
    }

    fn mode(name: &str) -> Mode {
        Mode {
            name: name.into(),
            auto_commit: None,
            case: None,
            files: None,
            lines: Vec::new(),
        }
    }

    #[test]
    fn saving_without_changes_leaves_the_files_as_they_are() {
        let dir = folder("unchanged");
        let settings = dir.join("settings.jsonc");
        let source = "{\n  // comment\n  \"romaji\": \"romaji.tsv\",\n  \"modes\": {\"a\": {/* why */ \"case\": \"upper\"}},\n}\n";
        std::fs::write(&settings, source).unwrap();
        std::fs::create_dir_all(dir.join(MODE_TABLE_DIR)).unwrap();
        let table = "# head\r\nalpha α\n\nbroken\n";
        std::fs::write(table_path(&dir, "a"), table).unwrap();
        let page = load(&settings).unwrap();
        assert_eq!(page.data.case, "exact");
        assert_eq!(page.data.modes.len(), 1);
        let kinds: Vec<&str> = page.data.modes[0].lines.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(kinds, ["other", "row", "other", "other"]);
        save(&settings, &page.data).unwrap();
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), source);
        assert_eq!(load(&settings).unwrap().data, page.data);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn edits_write_the_table_and_the_settings() {
        let dir = folder("edit");
        let settings = dir.join("settings.jsonc");
        std::fs::write(&settings, "{\n  // keep\n  \"romaji\": \"romaji.tsv\"\n}\n").unwrap();
        let mut data = load(&settings).unwrap().data;
        assert!(data.modes.is_empty() && !data.auto_commit);
        let mut greek = mode("greek");
        greek.lines = vec![row("alpha", "α"), row("Alpha", "Α")];
        greek.auto_commit = Some(true);
        let mut medical = mode("医学用語");
        medical.files = Some(vec!["dictionaries/medical.kdict".into()]);
        data.modes = vec![greek, medical];
        data.case = "upper".into();
        save(&settings, &data).unwrap();
        assert_eq!(
            std::fs::read_to_string(table_path(&dir, "greek")).unwrap(),
            "alpha\tα\nAlpha\tΑ\n"
        );
        let text = std::fs::read_to_string(&settings).unwrap();
        assert!(text.contains("// keep"), "{text}");
        let config = modes_config(&settings_of(&settings).unwrap()).unwrap();
        assert_eq!(config.defaults.case, CaseRule::Upper);
        assert_eq!(config.modes["greek"].auto_commit, Some(true));
        assert_eq!(config.modes["greek"].files, None);
        assert!(config.modes["医学用語"].files.is_some());
        // Removing a mode removes its table.
        let mut data = load(&settings).unwrap().data;
        data.modes.retain(|mode| mode.name != "greek");
        save(&settings, &data).unwrap();
        assert!(!table_path(&dir, "greek").exists());
        assert_eq!(load(&settings).unwrap().data.modes.len(), 1);
        // A new table without rows is still a mode.
        let mut data = load(&settings).unwrap().data;
        data.modes.push(mode("empty"));
        save(&settings, &data).unwrap();
        assert!(table_path(&dir, "empty").is_file());
        assert_eq!(load(&settings).unwrap().data.modes.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_table_another_mode_uses_stays() {
        let dir = folder("shared");
        let settings = dir.join("settings.jsonc");
        std::fs::write(&settings, "{\"modes\": {\"both\": {\"files\": [\"special-characters/a.tsv\"]}}}").unwrap();
        std::fs::create_dir_all(dir.join(MODE_TABLE_DIR)).unwrap();
        std::fs::write(table_path(&dir, "a"), "a\tα\n").unwrap();
        let mut data = load(&settings).unwrap().data;
        data.modes.retain(|mode| mode.name == "both");
        save(&settings, &data).unwrap();
        assert!(table_path(&dir, "a").exists());
        assert_eq!(dictionaries_in(&dir), ["special-characters/a.tsv"]);
        // Without that other mode, the table goes with its own.
        let mut data = load(&settings).unwrap().data;
        data.modes.clear();
        save(&settings, &data).unwrap();
        assert!(!table_path(&dir, "a").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn problems_are_named() {
        let data = |modes: Vec<Mode>| Modes {
            auto_commit: false,
            case: "exact".into(),
            modes,
        };
        assert!(check(&data(vec![mode("a")])).is_ok());
        assert!(check(&data(vec![mode("a b")])).is_err());
        assert!(check(&data(vec![mode("a"), mode("A")])).is_err());
        let mut without = mode("a");
        without.files = Some(vec![]);
        assert!(check(&data(vec![without])).is_err());
        for bad in [("", "α"), ("a b", "α"), ("#a", "α"), ("a", "")] {
            let mut table = mode("a");
            table.lines = vec![row(bad.0, bad.1)];
            assert!(check(&data(vec![table])).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_table_left_from_math_is_not_a_mode() {
        let dir = folder("left");
        let settings = dir.join("settings.jsonc");
        std::fs::write(&settings, "{\"modes\": {\"math\": {\"case\": \"upper\"}}}").unwrap();
        std::fs::create_dir_all(dir.join(MODE_TABLE_DIR)).unwrap();
        // The tables as the version before had them.
        let math = include_str!("../../../core/src/old_tables/math.tsv");
        std::fs::write(table_path(&dir, "math"), math).unwrap();
        std::fs::write(table_path(&dir, "greek_math"), include_str!("../../../core/src/old_tables/greek_math.tsv"))
            .unwrap();
        kakiume_core::update_bundled_tables(&settings).unwrap();
        let data = load(&settings).unwrap().data;
        assert_eq!(data.modes.len(), 1);
        assert_eq!((data.modes[0].name.as_str(), data.modes[0].case.as_deref()), ("greek_math", Some("upper")));
        // Removing greek_math does not bring math back, and its file stays.
        let mut removed = data.clone();
        removed.modes.clear();
        save(&settings, &removed).unwrap();
        assert!(load(&settings).unwrap().data.modes.is_empty());
        assert_eq!(std::fs::read_to_string(table_path(&dir, "math")).unwrap(), math);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundled_tables_are_offered_as_lines() {
        let tables = modes_bundled();
        assert_eq!(tables.len(), 1);
        assert!(tables.iter().all(|table| table.lines.iter().any(|line| line.kind == "row")));
    }
}
