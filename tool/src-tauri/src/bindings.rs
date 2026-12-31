//! The key assignments page: `bindings.tsv` as lines of `context<TAB>keys<TAB>command`.
//! Untouched lines stay verbatim (comments, blank lines, spacing); an edited assignment is
//! written back tab-separated. The page also shows the standard candidate keys, which are not in the
//! file (`standard` lines), and an edited `candidate_n` is written behind `#+`, which versions before
//! 0.11.27 skip as a comment.
use crate::commands::{list_tables, open_text_file, table_choice, Files, TableChoice};
use crate::symbols::stamp;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::State;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BindingLineText {
    /// `blank`, `comment`, `binding`, or `standard` (a candidate key the file does not have).
    kind: String,
    /// The line as written.
    text: String,
    /// `input`, `conversion`, or `imeoff` (for `binding`).
    context: String,
    keys: String,
    command: String,
    /// Set by the page when it edited a `binding` line.
    edited: bool,
}

#[derive(Serialize)]
pub struct BindingsFile {
    path: String,
    stamp: String,
    lines: Vec<BindingLineText>,
}

#[derive(Serialize)]
pub struct CommandName {
    name: String,
}

/// Starts an assignment which versions before 0.11.27 skip as a comment (docs/keyevent.md).
const LATER: &str = "#+";

fn candidate_place(command: &str) -> bool {
    command.strip_prefix("candidate_").is_some_and(|place| place.parse::<u8>().is_ok())
}

fn lines_of(source: &str) -> Vec<BindingLineText> {
    source
        .lines()
        .map(|line| {
            let trimmed = line.strip_prefix('\u{feff}').unwrap_or(line).trim();
            let later = trimmed.strip_prefix(LATER);
            let fields: Vec<&str> = later.unwrap_or(trimmed).split_whitespace().collect();
            // `#+` starts an assignment only when one follows; otherwise it is a comment.
            let comment = match later {
                Some(_) => !matches!(fields.first(), Some(&("input" | "conversion" | "imeoff"))),
                None => trimmed.starts_with('#'),
            };
            let (kind, context, keys, command) = if trimmed.is_empty() {
                ("blank", "", "", "")
            } else if comment || fields.len() < 3 {
                ("comment", "", "", "")
            } else {
                ("binding", fields[0], fields[1], fields[2])
            };
            BindingLineText {
                kind: kind.into(),
                text: line.into(),
                context: context.into(),
                keys: keys.into(),
                command: command.into(),
                edited: false,
            }
        })
        .collect()
}

fn text_of(lines: &[BindingLineText]) -> Result<String, String> {
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        // The standard keys work without being written.
        if line.kind == "standard" {
            continue;
        }
        if line.kind == "binding" && line.edited {
            let fields = [&line.context, &line.keys, &line.command];
            if fields.iter().any(|field| field.is_empty()) {
                return Err(format!("{} 行目: キーとコマンドを入力してください。", index + 1));
            }
            if fields.iter().any(|field| field.contains(char::is_whitespace)) {
                return Err(format!("{} 行目: 空白は入れられません。", index + 1));
            }
            if candidate_place(&line.command) {
                out.push_str(LATER);
                out.push('\t');
            }
            out.push_str(&format!("{}\t{}\t{}", line.context, line.keys, line.command));
        } else {
            out.push_str(&line.text);
        }
        out.push('\n');
    }
    Ok(out)
}

const NO_BINDINGS: &str = "settings.jsonc に \"bindings\" の指定がありません（標準の割り当てを使っています）。";

fn is_bindings_table(text: &str, name: &str) -> bool {
    let names = kakiume_core::command_names();
    lines_of(text).iter().any(|line| {
        line.kind == "binding" && (names.contains(&line.command.as_str()) || line.command.starts_with("mode"))
    }) && kakiume_core::readable_bindings(text, name).is_ok()
}

fn tables(files: &Files) -> Vec<TableChoice> {
    let current = files.bindings();
    let current_romaji = files.romaji();
    let current_symbols = files.symbols();
    let other: Vec<&Path> = files
        .personal()
        .into_iter()
        .flat_map(|found| [&found.learning, &found.user_dictionary, &found.romaji, &found.symbols, &found.final_rules])
        .flatten()
        .chain(current_romaji.iter())
        .chain(current_symbols.iter())
        .map(PathBuf::as_path)
        .collect();
    list_tables(files.folder(), current.as_deref(), &other, is_bindings_table)
}

fn read(path: &Path) -> Result<String, String> {
    let name = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|error| format!("{name}: {error}"))?;
    kakiume_core::readable_bindings(&text, &name)?;
    Ok(text)
}

/// The command names, in the order of the documentation, then the commands of each mode.
#[tauri::command]
pub fn bindings_commands(files: State<Files>) -> Vec<CommandName> {
    commands(crate::modes::names(&files))
}

fn commands(modes: Vec<String>) -> Vec<CommandName> {
    kakiume_core::command_names()
        .into_iter()
        .map(str::to_owned)
        .chain(modes.into_iter().flat_map(|mode| [format!("mode:{mode}"), format!("mode_once:{mode}")]))
        .map(|name| CommandName { name })
        .collect()
}

/// The file the settings name, or `None` when the standard assignments are in use.
#[tauri::command]
pub fn bindings_load(files: State<Files>) -> Result<Option<BindingsFile>, String> {
    let Some(path) = files.bindings() else {
        return Ok(None);
    };
    let stamp = stamp(&path);
    Ok(Some(BindingsFile {
        path: path.display().to_string(),
        stamp,
        lines: lines_of(&read(&path)?),
    }))
}

#[tauri::command]
pub fn bindings_default() -> Vec<BindingLineText> {
    lines_of(kakiume_core::default_bindings())
}

/// The candidate keys which work without being in the file, as `standard` lines.
#[tauri::command]
pub fn bindings_standard() -> Vec<BindingLineText> {
    lines_of(kakiume_core::standard_candidate_bindings())
        .into_iter()
        .filter(|line| line.kind == "binding")
        .map(|line| BindingLineText { kind: "standard".into(), text: String::new(), ..line })
        .collect()
}

#[tauri::command]
pub fn bindings_stamp(files: State<Files>) -> Option<String> {
    files.bindings().map(|path| stamp(&path))
}

#[tauri::command]
pub fn bindings_open(files: State<Files>) -> Result<(), String> {
    let path = files.bindings().ok_or(NO_BINDINGS)?;
    open_text_file(&path)
}

#[tauri::command]
pub fn bindings_tables(files: State<Files>) -> Vec<TableChoice> {
    tables(&files)
}

#[tauri::command]
pub fn bindings_select(files: State<Files>, name: String) -> Result<(), String> {
    if !tables(&files).iter().any(|table| table.name == name) {
        return Err(format!("{name}: キーの割り当てとして読めるファイルではありません。"));
    }
    let folder = files.folder().ok_or("設定フォルダがわかりません")?;
    let (path, setting) = table_choice(folder, &name);
    files.choose_bindings(path, &setting)
}

#[tauri::command]
pub fn bindings_enable(files: State<Files>) -> Result<(), String> {
    files.enable_bindings()?;
    Ok(())
}

#[tauri::command]
pub fn bindings_check(lines: Vec<BindingLineText>) -> Option<String> {
    let text = match text_of(&lines) {
        Ok(text) => text,
        Err(error) => return Some(error),
    };
    kakiume_core::check_bindings(&text, "bindings.tsv").err()
}

#[tauri::command]
pub fn bindings_save(files: State<Files>, lines: Vec<BindingLineText>) -> Result<(), String> {
    let path = files.bindings().ok_or(NO_BINDINGS)?;
    save(&path, &lines)
}

fn save(path: &Path, lines: &[BindingLineText]) -> Result<(), String> {
    let text = text_of(lines)?;
    kakiume_core::check_bindings(&text, &path.display().to_string())?;
    let temporary = path.with_extension("tsv.tmp");
    std::fs::write(&temporary, text).map_err(|error| format!("{}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "# keys\n\ninput\tSpace\tconvert\ninput  Enter   commit\n# conversion\nconversion\tSpace\tcandidate_next\n";

    #[test]
    fn untouched_lines_stay_verbatim_and_edited_lines_write_tabs() {
        let mut lines = lines_of(SOURCE);
        assert_eq!(text_of(&lines).unwrap(), SOURCE);
        assert_eq!(lines.iter().filter(|line| line.kind == "binding").count(), 3);
        lines[3].command = "convert".into();
        lines[3].edited = true;
        let out = text_of(&lines).unwrap();
        assert!(out.contains("input\tEnter\tconvert\n"), "{out}");
        assert!(out.contains("input\tSpace\tconvert\n"), "{out}");
    }

    #[test]
    fn empty_or_spaced_fields_fail_the_check_and_a_duplicate_too() {
        let mut lines = lines_of(SOURCE);
        lines[2].keys = String::new();
        lines[2].edited = true;
        assert!(bindings_check(lines.clone()).is_some());
        lines[2].keys = "Shift Left".into();
        assert!(bindings_check(lines.clone()).is_some());
        lines[2].keys = "Enter".into();
        // The same key twice in a context.
        assert!(bindings_check(lines.clone()).unwrap().contains("duplicate"));
        lines[2].keys = "Tab".into();
        assert!(bindings_check(lines.clone()).is_none());
        // A command of a later version: its line does nothing here.
        lines[2].command = "fly".into();
        assert!(bindings_check(lines).is_none());
    }

    #[test]
    fn the_standard_assignments_are_lines_the_page_can_edit_and_save() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-bindings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bindings.tsv");
        let lines = bindings_default();
        assert!(lines.iter().filter(|line| line.kind == "binding").count() > 20);
        assert!(bindings_check(lines.clone()).is_none());
        save(&path, &lines).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), kakiume_core::default_bindings());
        let names: Vec<String> = commands(vec!["math".into()]).into_iter().map(|c| c.name).collect();
        for name in ["convert", "register_word", "mode_off", "mode:math", "mode_once:math"] {
            assert!(names.iter().any(|n| n == name), "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_standard_candidate_keys_are_shown_but_not_written() {
        let standard = bindings_standard();
        assert_eq!(standard.len(), 10);
        assert!(standard.iter().all(|line| line.kind == "standard" && line.context == "conversion"));
        let mut lines = lines_of(SOURCE);
        lines.extend(standard.clone());
        assert_eq!(text_of(&lines).unwrap(), SOURCE);
        assert!(!kakiume_core::default_bindings().lines().any(|line| !line.starts_with('#') && line.contains("candidate_1")));
    }

    #[test]
    fn a_changed_candidate_key_is_a_comment_to_earlier_versions() {
        let mut lines = lines_of(SOURCE);
        let mut changed = bindings_standard().remove(1);
        changed.kind = "binding".into();
        changed.keys = "S".into();
        changed.edited = true;
        lines.push(changed.clone());
        changed.keys = "-".into();
        changed.command = "candidate_3".into();
        lines.push(changed);
        let out = text_of(&lines).unwrap();
        assert!(out.ends_with("#+\tconversion\tS\tcandidate_2\n#+\tconversion\t-\tcandidate_3\n"), "{out}");
        assert!(bindings_check(lines).is_none());
        // Read back as assignments, and kept as written.
        let again = lines_of(&out);
        assert_eq!(again.iter().filter(|line| line.kind == "binding").count(), 5);
        assert_eq!(text_of(&again).unwrap(), out);
        assert_eq!(lines_of("#+ a note\n#+\n").iter().filter(|line| line.kind == "comment").count(), 2);
        // `candidate_next` is in every version.
        let mut lines = lines_of(SOURCE);
        lines[5].keys = "Tab".into();
        lines[5].edited = true;
        assert!(text_of(&lines).unwrap().contains("\nconversion\tTab\tcandidate_next\n"));
    }

    #[test]
    fn the_table_filter_accepts_binding_files_and_skips_others() {
        assert!(is_bindings_table(SOURCE, "bindings.tsv"));
        assert!(!is_bindings_table("# only a comment\n", "empty.tsv"));
        assert!(!is_bindings_table("[romaji]\nKA\tか\n", "romaji.tsv"));
        assert!(!is_bindings_table("きょう\t今日\t名詞\n", "user_dictionary.tsv"));
        assert!(!is_bindings_table("input\tSpace\tfly\n", "bad.tsv"));
    }

    #[test]
    fn enabling_writes_the_standard_file_and_names_it_in_the_settings() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-bindings-enable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.jsonc");
        std::fs::write(&settings, "{\n  \"romaji\": \"romaji.tsv\"\n}\n").unwrap();
        let files = Files::new(crate::options::Options {
            page: crate::options::Page::Bindings,
            settings: Some(settings.clone()),
            register: None,
        });
        assert_eq!(files.bindings(), None);
        files.enable_bindings().unwrap();
        assert_eq!(files.bindings(), Some(dir.join("bindings.tsv")));
        assert_eq!(std::fs::read_to_string(dir.join("bindings.tsv")).unwrap(), kakiume_core::default_bindings());
        assert!(std::fs::read_to_string(&settings).unwrap().contains("\"bindings\": \"bindings.tsv\""));
        assert_eq!(tables(&files), vec![TableChoice { name: "bindings.tsv".into(), current: true }]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
