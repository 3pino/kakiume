//! The symbol input page: `symbols.tsv` as lines across `[[candidates]]`,
//! `[[autocursor]]`, and `[[pairs]]`. Untouched lines stay verbatim; edited
//! `items` lines are written back tab-separated using `escape_symbol`.
use crate::commands::{list_tables, open_text_file, Files, TableChoice};
use kakiume_core::romaji_tsv::{
    self, escape_symbol, SymbolLine, SymbolSection, SymbolsDocument,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::State;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SymbolLineText {
    /// `blank`, `comment`, `heading`, `section`, or `items`.
    kind: String,
    /// `candidates`, `autocursor`, or `pairs`.
    section: String,
    /// The line as written.
    text: String,
    /// Unescaped items (for `items`).
    items: Vec<String>,
    /// Set by the page when it edited an `items` line.
    edited: bool,
}

#[derive(Serialize)]
pub struct SymbolsFile {
    path: String,
    stamp: String,
    lines: Vec<SymbolLineText>,
}

const NO_SYMBOLS: &str = "settings.jsonc に \"symbols\" の指定がありません。";

fn section_name(section: SymbolSection) -> &'static str {
    match section {
        SymbolSection::Candidates => "candidates",
        SymbolSection::Autocursor => "autocursor",
        SymbolSection::Pairs => "pairs",
    }
}

pub fn stamp(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path) else {
        return String::new();
    };
    let nanos = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{nanos}:{}", meta.len())
}

fn lines_of(document: &SymbolsDocument) -> Vec<SymbolLineText> {
    document
        .lines
        .iter()
        .map(|line| match line {
            SymbolLine::Blank => SymbolLineText {
                kind: "blank".into(),
                section: String::new(),
                text: String::new(),
                items: Vec::new(),
                edited: false,
            },
            SymbolLine::Comment(text) => SymbolLineText {
                kind: "comment".into(),
                section: String::new(),
                text: text.clone(),
                items: Vec::new(),
                edited: false,
            },
            SymbolLine::Heading => SymbolLineText {
                kind: "heading".into(),
                section: String::new(),
                text: "[symbols]".into(),
                items: Vec::new(),
                edited: false,
            },
            SymbolLine::Section(section) => SymbolLineText {
                kind: "section".into(),
                section: section_name(*section).into(),
                text: section.heading().into(),
                items: Vec::new(),
                edited: false,
            },
            SymbolLine::Items { section, text, items } => SymbolLineText {
                kind: "items".into(),
                section: section_name(*section).into(),
                text: text.clone(),
                items: items.clone(),
                edited: false,
            },
        })
        .collect()
}

fn text_of(lines: &[SymbolLineText]) -> Result<String, String> {
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        match line.kind.as_str() {
            "items" if line.edited => {
                if line.items.is_empty() {
                    continue;
                }
                if line.items.iter().any(|item| item.is_empty()) {
                    return Err(format!("{} 行目: 空の項目があります。", index + 1));
                }
                let formatted: Vec<String> = line.items.iter().map(|s| escape_symbol(s)).collect();
                out.push_str(&formatted.join("\t"));
            }
            _ => out.push_str(&line.text),
        }
        out.push('\n');
    }
    Ok(out)
}

fn read(path: &Path) -> Result<SymbolsDocument, String> {
    let name = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|error| format!("{name}: {error}"))?;
    romaji_tsv::parse_symbols(&text, &name)
}

#[tauri::command]
pub fn symbols_stamp(files: State<Files>) -> Option<String> {
    files.symbols().map(|path| stamp(&path))
}

fn is_symbols_table(text: &str, name: &str) -> bool {
    let Ok(doc) = romaji_tsv::parse_symbols(text, name) else {
        return false;
    };
    let has_marker = doc
        .lines
        .iter()
        .any(|line| matches!(line, SymbolLine::Heading | SymbolLine::Section(_)));
    has_marker && kakiume_core::check_symbols(text, name).is_ok()
}

fn tables(files: &Files) -> Vec<TableChoice> {
    let current = files.symbols();
    let current_romaji = files.romaji();
    let current_bindings = files.bindings();
    let other: Vec<&Path> = files
        .personal()
        .into_iter()
        .flat_map(|found| [&found.learning, &found.user_dictionary, &found.romaji, &found.final_rules, &found.bindings])
        .flatten()
        .chain(current_romaji.iter())
        .chain(current_bindings.iter())
        .map(PathBuf::as_path)
        .collect();
    list_tables(files.folder(), current.as_deref(), &other, is_symbols_table)
}

#[tauri::command]
pub fn symbols_open(files: State<Files>) -> Result<(), String> {
    let path = files.symbols().ok_or(NO_SYMBOLS)?;
    open_text_file(&path)
}

#[tauri::command]
pub fn symbols_tables(files: State<Files>) -> Vec<TableChoice> {
    tables(&files)
}

#[tauri::command]
pub fn symbols_select(files: State<Files>, name: String) -> Result<(), String> {
    if !tables(&files).iter().any(|table| table.name == name) {
        return Err(format!("{name}: 記号表として読めるファイルではありません。"));
    }
    let folder = files.folder().ok_or("設定フォルダがわかりません")?;
    let path = if Path::new(&name).is_absolute() { PathBuf::from(&name) } else { folder.join(&name) };
    files.choose_symbols(path, &name)
}

#[tauri::command]
pub fn symbols_load(files: State<Files>) -> Result<Option<SymbolsFile>, String> {
    let Some(path) = files.symbols() else {
        return Ok(None);
    };
    let stamp = stamp(&path);
    Ok(Some(SymbolsFile {
        path: path.display().to_string(),
        stamp,
        lines: lines_of(&read(&path)?),
    }))
}

#[tauri::command]
pub fn symbols_default() -> Vec<SymbolLineText> {
    lines_of(
        &romaji_tsv::parse_symbols(kakiume_core::default_symbols(), "examples/symbols.tsv")
            .expect("bundled symbols.tsv is valid"),
    )
}

#[tauri::command]
pub fn symbols_check(lines: Vec<SymbolLineText>) -> Option<String> {
    let text = match text_of(&lines) {
        Ok(text) => text,
        Err(error) => return Some(error),
    };
    kakiume_core::check_symbols(&text, "symbols.tsv").err()
}

#[tauri::command]
pub fn symbols_save(files: State<Files>, lines: Vec<SymbolLineText>) -> Result<(), String> {
    let path = files.symbols().ok_or(NO_SYMBOLS)?;
    save(&path, &lines)
}

#[tauri::command]
pub fn symbols_enable(files: State<Files>) -> Result<(), String> {
    files.enable_symbols()?;
    Ok(())
}

fn save(path: &Path, lines: &[SymbolLineText]) -> Result<(), String> {
    let text = text_of(lines)?;
    kakiume_core::check_symbols(&text, &path.display().to_string())?;
    let temporary = path.with_extension("tsv.tmp");
    std::fs::write(&temporary, text).map_err(|error| format!("{}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "# head\n[symbols]\n[[candidates]]\n！\t‼\t!\n＃\t#\n[[autocursor]]\n（c）\t{C}\n[[pairs]]\n（\t）\n";

    #[test]
    fn untouched_lines_stay_verbatim_and_edited_lines_write_tabs() {
        let doc = romaji_tsv::parse_symbols(SOURCE, "symbols.tsv").unwrap();
        let mut lines = lines_of(&doc);
        assert_eq!(text_of(&lines).unwrap(), SOURCE);
        lines[3].items.push("❗".into());
        lines[3].edited = true;
        let out = text_of(&lines).unwrap();
        assert!(out.contains("！\t‼\t!\t❗\n"), "{out}");
        assert!(out.contains("＃\t#\n"), "{out}");
    }

    #[test]
    fn empty_items_drop_line_and_blank_item_fails_check() {
        let doc = romaji_tsv::parse_symbols(SOURCE, "symbols.tsv").unwrap();
        let mut lines = lines_of(&doc);
        lines[3].items = vec!["".into(), "‼".into()];
        lines[3].edited = true;
        assert!(symbols_check(lines.clone()).is_some());
        lines[3].items.clear();
        assert!(symbols_check(lines.clone()).is_none());
        assert!(!text_of(&lines).unwrap().contains("！"));
    }

    #[test]
    fn saving_validates_and_writes_atomically() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-symbols-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("symbols.tsv");
        let lines = symbols_default();
        save(&path, &lines).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written, text_of(&lines).unwrap());
        kakiume_core::check_symbols(&written, "symbols.tsv").unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn symbols_table_filter_accepts_symbol_files_and_skips_others() {
        assert!(is_symbols_table(SOURCE, "symbols.tsv"));
        assert!(is_symbols_table("[[candidates]]\n！\t‼\n", "alt.tsv"));
        assert!(!is_symbols_table("[romaji]\nKA\tか\n", "romaji.tsv"));
        assert!(!is_symbols_table("[final]\nKK\tっ\n", "final.tsv"));
        assert!(!is_symbols_table("きょう\t今日\t名詞\n", "user_dictionary.tsv"));
        assert!(!is_symbols_table("[[candidates]]\n！\n", "bad.tsv"));
    }

    #[test]
    fn list_tables_discovers_and_switches_symbols_tables() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-sym-tables-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.jsonc");
        std::fs::write(&settings, "{\n  \"symbols\": \"symbols.tsv\"\n}\n").unwrap();
        std::fs::write(dir.join("symbols.tsv"), SOURCE).unwrap();
        std::fs::write(dir.join("symbols-alt.tsv"), "[[candidates]]\n！\t‼\n").unwrap();
        std::fs::write(dir.join("romaji.tsv"), "[romaji]\nKA\tか\n").unwrap();
        std::fs::write(dir.join("notes.tsv"), "きょう\t今日\t名詞\n").unwrap();

        let files = Files::new(crate::options::Options {
            page: crate::options::Page::Symbols,
            settings: Some(settings.clone()),
            register: None,
        });
        let found = tables(&files);
        assert_eq!(
            found,
            vec![
                TableChoice { name: "symbols-alt.tsv".into(), current: false },
                TableChoice { name: "symbols.tsv".into(), current: true },
            ]
        );
        files.choose_symbols(dir.join("symbols-alt.tsv"), "symbols-alt.tsv").unwrap();
        let updated = tables(&files);
        assert_eq!(
            updated,
            vec![
                TableChoice { name: "symbols-alt.tsv".into(), current: true },
                TableChoice { name: "symbols.tsv".into(), current: false },
            ]
        );
        assert!(std::fs::read_to_string(&settings).unwrap().contains("\"symbols\": \"symbols-alt.tsv\""));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
