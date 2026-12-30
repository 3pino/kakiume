//! The character table page: `romaji.tsv` as lines. A rule line is shown by its cells (the items of its
//! fields: `KA,KI,KU  か,き,く` is three keys and three outputs in one line) and edited as that line: it
//! stays one line. The page shows one output and one next input for each key (a single one that the file
//! writes for all the keys is copied to each); a line it edited is written from its cells, and the items
//! that are all the same are written as a single one again. A line the page did not touch is written
//! back as it was. A comment line is the title of the rules after it; the page groups the lines that way.
//! The rules under `[[final]]` (the end of the input) are a part of their own. A table without that
//! section is shown with the rules of the `final` file there, which the table gets once they are changed.
use crate::commands::{list_tables, open_text_file, table_choice, Files, TableChoice};
use kakiume_core::romaji_tsv::{self, Cells, Document, Line, RomajiSection};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::State;

/// One line of the file. The cells are as written in the file (escapes included: `\,` is a comma).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LineText {
    /// `blank`, `comment`, `heading` (the `[romaji]` line), `section` (`[[romaji]]` or `[[final]]`),
    /// `setting` or `rules`.
    kind: String,
    /// The line as written.
    text: String,
    /// The keys, one per rule. A `rules` line has at least one.
    keys: Vec<String>,
    /// The confirmed text (four and five columns): one for each key; empty has none.
    #[serde(default)]
    confirmed: Vec<String>,
    /// The reading of the confirmed text (five columns): one for each key; empty names none.
    #[serde(default)]
    readings: Vec<String>,
    /// The outputs: one for each key.
    outputs: Vec<String>,
    /// The input to keep (shown as the next input): one for each key; empty keeps nothing.
    pendings: Vec<String>,
    /// `@fixed`, `@reading=かんじ`; each with its `@`.
    options: Vec<String>,
    /// A trailing comment (`# note`), or empty.
    comment: String,
    /// Only on the `[[final]]` line added for a table without one: the rule lines it was filled with,
    /// those of the `final` file. While the rules after it are still these, none of it is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inherited: Option<Vec<String>>,
    /// Set by the page when it changed a `rules` line: it is then written from its cells.
    edited: bool,
}

impl LineText {
    fn plain(kind: &str, text: &str) -> Self {
        Self {
            kind: kind.into(),
            text: text.into(),
            keys: vec![],
            confirmed: vec![],
            readings: vec![],
            outputs: vec![],
            pendings: vec![],
            options: vec![],
            comment: String::new(),
            inherited: None,
            edited: false,
        }
    }

    /// A rule line: its cells, with one item of each column for each key.
    fn rules(text: &str, cells: &Cells) -> Self {
        let count = cells.keys.len();
        Self {
            keys: cells.keys.clone(),
            confirmed: each_key(&cells.confirmed, count),
            readings: each_key(&cells.readings, count),
            outputs: each_key(&cells.outputs, count),
            pendings: each_key(&cells.pendings, count),
            options: cells.options.clone(),
            comment: cells.comment.clone(),
            ..Self::plain("rules", text)
        }
    }

    fn cells(&self) -> Cells {
        let trimmed = |items: &[String]| -> Vec<String> { items.iter().map(|item| item.trim().to_owned()).collect() };
        let keys = trimmed(&self.keys);
        // Items that are all the same are written once (for all the keys).
        let once = |items: Vec<String>| {
            if keys.len() > 1 && items.len() == keys.len() && items.iter().all(|item| *item == items[0]) {
                vec![items[0].clone()]
            } else {
                items
            }
        };
        // A column none of whose items is written is left out.
        let column = |items: &[String]| -> Vec<String> {
            let mut items = trimmed(items);
            if items.iter().all(String::is_empty) {
                items.clear();
            }
            once(items)
        };
        // An empty item is `\0` (a bare empty item would make a TAB beside a comma).
        let nothing = |items: Vec<String>| -> Vec<String> {
            items.into_iter().map(|item| if item.is_empty() { NOTHING.to_owned() } else { item }).collect()
        };
        let mut confirmed = column(&self.confirmed);
        let readings = nothing(column(&self.readings));
        // A reading alone is kept, so that the check says what is missing.
        if confirmed.is_empty() && !readings.is_empty() {
            confirmed = vec![String::new()];
        }
        let confirmed = nothing(confirmed);
        // Confirmed text takes all the columns, so an empty output is written too.
        let (outputs, pendings) = if confirmed.is_empty() {
            let pendings = column(&self.pendings);
            let pendings = if pendings.len() > 1 { nothing(pendings) } else { pendings };
            (once(trimmed(&self.outputs)), pendings)
        } else {
            (nothing(once(trimmed(&self.outputs))), nothing(column(&self.pendings)))
        };
        Cells {
            confirmed,
            readings,
            outputs,
            pendings,
            keys,
            options: self.options.iter().map(|option| option.trim().to_owned()).filter(|o| !o.is_empty()).collect(),
            comment: self.comment.trim().to_owned(),
        }
    }
}

#[derive(Serialize)]
pub struct RomajiFile {
    path: String,
    /// Changes when the file does (see `stamp`), to notice an edit made elsewhere.
    stamp: String,
    lines: Vec<LineText>,
}

/// The modification time and size of the file, as text (empty when it cannot be read).
fn stamp(path: &Path) -> String {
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

/// The stamp of the file now: it differs from the one `romaji_load` gave when the file changed since.
#[tauri::command]
pub fn romaji_stamp(files: State<Files>) -> Option<String> {
    files.romaji().map(|path| stamp(&path))
}

/// Opens the file with the desktop's default program.
#[tauri::command]
pub fn romaji_open(files: State<Files>) -> Result<(), String> {
    let path = files.romaji().ok_or(NO_TABLE)?;
    open_text_file(&path)
}

const NO_TABLE: &str = "settings.jsonc に \"romaji\": \"romaji.tsv\" がありません。";

/// The character tables: the `.tsv` files next to `settings.jsonc` that read as one (the files the
/// settings use for something else are left out), and the table in use even if it is elsewhere.
#[tauri::command]
pub fn romaji_tables(files: State<Files>) -> Vec<TableChoice> {
    tables(&files)
}

fn tables(files: &Files) -> Vec<TableChoice> {
    let current = files.romaji();
    let current_symbols = files.symbols();
    let current_bindings = files.bindings();
    let other: Vec<&Path> = files
        .personal()
        .into_iter()
        .flat_map(|found| [&found.learning, &found.user_dictionary, &found.symbols, &found.final_rules, &found.bindings])
        .flatten()
        .chain(current_symbols.iter())
        .chain(current_bindings.iter())
        .map(PathBuf::as_path)
        .collect();
    list_tables(files.folder(), current.as_deref(), &other, |text, name| {
        kakiume_core::check_romaji(text, name).is_ok()
    })
}

/// Uses the character table `name` (one of `romaji_tables`): writes it to `settings.jsonc`.
#[tauri::command]
pub fn romaji_select(files: State<Files>, name: String) -> Result<(), String> {
    if !tables(&files).iter().any(|table| table.name == name) {
        return Err(format!("{name}: 文字変換表として読めるファイルではありません。"));
    }
    let folder = files.folder().ok_or("設定フォルダがわかりません")?;
    let (path, setting) = table_choice(folder, &name);
    files.choose_romaji(path, &setting)
}

/// One item for each key: a single item is copied to all of them; none is empty ones.
fn each_key(items: &[String], count: usize) -> Vec<String> {
    let shown = |item: &String| if item == NOTHING { String::new() } else { item.clone() };
    match items {
        [] => vec![String::new(); count],
        [one] => vec![shown(one); count],
        many => many.iter().map(shown).collect(),
    }
}

/// The item that is nothing: an empty column, or an empty item among several.
const NOTHING: &str = "\\0";

fn lines_of(document: &Document) -> Vec<LineText> {
    document
        .lines
        .iter()
        .map(|line| match line {
            Line::Blank => LineText::plain("blank", ""),
            Line::Comment(text) => LineText::plain("comment", text),
            Line::Heading => LineText::plain("heading", "[romaji]"),
            Line::Setting { text, .. } => LineText::plain("setting", text),
            Line::Section(section) => LineText::plain("section", section.heading()),
            Line::Rules { text, cells, .. } => LineText::rules(text, cells),
        })
        .collect()
}

/// The `[[final]]` section shown for a table without one: the rules of the `final` file (none when the
/// settings name no such file, or it cannot be read).
fn final_section(file: Option<&Path>) -> Vec<LineText> {
    let rules: Vec<LineText> = file
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| romaji_tsv::parse_final(&text, "final.tsv").ok())
        .map_or_else(Vec::new, |document| {
            lines_of(&document).into_iter().filter(|line| line.kind == "rules").collect()
        });
    let mut heading = LineText::plain("section", RomajiSection::Final.heading());
    heading.inherited = Some(rules.iter().map(|line| line.text.clone()).collect());
    std::iter::once(heading).chain(rules).collect()
}

/// The lines that go into the file: all of them, but the `[[final]]` section that was added for the page
/// while its rules are those it was given.
fn kept(lines: &[LineText]) -> &[LineText] {
    let Some((at, given)) = lines.iter().enumerate().find_map(|(at, line)| Some((at, line.inherited.as_ref()?))) else {
        return lines;
    };
    let now = lines[at + 1..].iter().filter(|line| line.kind == "rules").map(LineText::cells);
    let then = given.iter().map(|text| LineText::rules(text, &romaji_tsv::cells_of(text)).cells());
    if now.eq(then) {
        &lines[..at]
    } else {
        lines
    }
}

/// The file text for these lines.
fn text_of(lines: &[LineText]) -> String {
    let mut out = String::new();
    for line in lines {
        match line.kind.as_str() {
            "rules" if line.edited => {
                if line.keys.is_empty() {
                    continue; // Every key of the line was deleted: no line.
                }
                out.push_str(&line.cells().to_text());
            }
            _ => {
                // The section the table gets now starts after an empty line.
                if line.inherited.is_some() && !out.is_empty() && !out.ends_with("\n\n") {
                    out.push('\n');
                }
                out.push_str(&line.text);
            }
        }
        out.push('\n');
    }
    out
}

fn read(path: &Path) -> Result<Document, String> {
    let name = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|error| format!("{name}: {error}"))?;
    romaji_tsv::parse(&text, &name)
}

/// A key name and the character it stands for (`At`: `@`), for the page's key column.
#[derive(Serialize)]
pub struct KeyName {
    name: String,
    glyph: Option<String>,
}

#[tauri::command]
pub fn romaji_key_names() -> Vec<KeyName> {
    kakiume_core::key_names()
        .into_iter()
        .map(|(name, glyph)| KeyName { name, glyph: glyph.map(String::from) })
        .collect()
}

/// The character table, or `None` when settings.jsonc does not name one.
#[tauri::command]
pub fn romaji_load(files: State<Files>) -> Result<Option<RomajiFile>, String> {
    let Some(path) = files.romaji() else {
        return Ok(None);
    };
    let stamp = stamp(&path);
    let document = read(&path)?;
    let mut lines = lines_of(&document);
    if !document.has_final_section() {
        lines.extend(final_section(files.final_rules().as_deref()));
    }
    Ok(Some(RomajiFile { path: path.display().to_string(), stamp, lines }))
}

/// Why this table cannot be saved (`None` when it can), as loading it would say.
#[tauri::command]
pub fn romaji_check(lines: Vec<LineText>) -> Option<String> {
    kakiume_core::check_romaji(&text_of(&lines), "romaji.tsv").err()
}

#[tauri::command]
pub fn romaji_save(files: State<Files>, lines: Vec<LineText>) -> Result<(), String> {
    let path = files.romaji().ok_or(NO_TABLE)?;
    save(&path, &lines)
}

fn save(path: &Path, lines: &[LineText]) -> Result<(), String> {
    let text = text_of(kept(lines));
    kakiume_core::check_romaji(&text, &path.display().to_string())?;
    // Write beside it and rename, so the IME never reads half a file.
    let temporary = path.with_extension("tsv.tmp");
    std::fs::write(&temporary, text).map_err(|error| format!("{}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "# head\n[romaji]\nSA,SI  さ,し  # group\nBB\tっ\tB\nl>d\tない\t@fixed\n\n# tail\nzz んん\n";

    fn lines() -> Vec<LineText> {
        lines_of(&romaji_tsv::parse(SOURCE, "t.tsv").unwrap())
    }

    #[test]
    fn untouched_lines_are_written_back_as_they_were() {
        assert_eq!(text_of(&lines()), SOURCE);
    }

    #[test]
    fn a_line_with_several_keys_stays_one_line_when_edited() {
        let mut lines = lines();
        let line = &mut lines[2];
        assert_eq!((line.keys.as_slice(), line.outputs.as_slice()), (&["SA".to_owned(), "SI".to_owned()][..], &["さ".to_owned(), "し".to_owned()][..]));
        assert_eq!(line.comment, "# group");
        line.outputs[1] = "シ".into();
        line.keys.push("SU".into());
        line.outputs.push("す".into());
        line.edited = true;
        let text = text_of(&lines);
        // The comment of the line is kept; the other lines keep their text.
        assert!(text.contains("# head\n[romaji]\nSA,SI,SU\tさ,シ,す\t# group\nBB\tっ\tB\n"), "{text}");
        assert!(text.ends_with("l>d\tない\t@fixed\n\n# tail\nzz んん\n"));
        assert_eq!(lines[3].pendings, ["B"]);
        assert_eq!(lines[4].options, ["@fixed"]);
        // No next input: an empty one for each key.
        assert_eq!(lines[2].pendings, ["", ""]);
    }

    #[test]
    fn the_same_item_for_every_key_is_shown_for_each_and_written_once() {
        let document = romaji_tsv::parse("BB,CC\tっ\tB\nSA,SI\tさ,し\n", "t.tsv").unwrap();
        let mut lines = lines_of(&document);
        assert_eq!((lines[0].outputs.clone(), lines[0].pendings.clone()), (vec!["っ".to_owned(); 2], vec!["B".to_owned(); 2]));
        // The same pending written for each key stays the same one after an edit; a different one is kept.
        lines[0].edited = true;
        assert_eq!(text_of(&lines), "BB,CC\tっ\tB\nSA,SI\tさ,し\n");
        lines[0].pendings[1] = "C".into();
        assert_eq!(text_of(&lines), "BB,CC\tっ\tB,C\nSA,SI\tさ,し\n");
        // One key without a next input: an empty item.
        lines[0].pendings[1].clear();
        assert_eq!(text_of(&lines), "BB,CC\tっ\tB,\\0\nSA,SI\tさ,し\n");
        assert_eq!(lines_of(&romaji_tsv::parse(&text_of(&lines), "t.tsv").unwrap())[0].pendings, ["B", ""]);
        // Every output the same: written once.
        lines[1].edited = true;
        lines[1].outputs[1] = "さ".into();
        assert_eq!(text_of(&lines), "BB,CC\tっ\tB,\\0\nSA,SI\tさ\n");
    }

    #[test]
    fn lines_with_confirmed_text_keep_their_columns() {
        let source = "CN\t感\t\\0\t\\0\nCM\t動\tうご\t\\0\tk\nCS\t公\tこう\tえん\ts\nxa,xb\t感,動\t\\0\t\\0\n";
        let mut lines = lines_of(&romaji_tsv::parse(source, "t.tsv").unwrap());
        assert_eq!(text_of(&lines), source);
        assert_eq!((lines[0].confirmed[0].as_str(), lines[0].readings[0].as_str(), lines[0].outputs[0].as_str()), ("感", "", ""));
        assert_eq!((lines[1].readings[0].as_str(), lines[1].pendings[0].as_str()), ("うご", "k"));
        // Written again from its cells, every line is the same.
        for line in &mut lines {
            line.edited = true;
        }
        assert_eq!(text_of(&lines), source);
        assert!(romaji_check(lines.clone()).is_none());
        // A reading without confirmed text is not dropped silently.
        lines[1].confirmed[0].clear();
        assert_eq!(text_of(&lines[1..2]), "CM\t\\0\tうご\t\\0\tk\n");
        assert!(romaji_check(lines[1..2].to_vec()).is_some());
        // Without confirmed text and reading, it is a line of the old form.
        lines[2].confirmed[0].clear();
        lines[2].readings[0].clear();
        assert_eq!(text_of(&lines[2..3]), "CS\tえん\ts\n");
    }

    #[test]
    fn a_table_without_final_gets_the_section_once_its_rules_are_changed() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-final-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("final.tsv");
        std::fs::write(&file, "# memo\nN ん\n").unwrap();
        let document = romaji_tsv::parse("ka\tか\n", "t.tsv").unwrap();
        let mut lines = lines_of(&document);
        lines.extend(final_section(Some(&file)));
        let kinds: Vec<&str> = lines.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(kinds, ["rules", "section", "rules"]);
        // Unchanged, or changed back: the table stays as it was.
        assert_eq!(text_of(kept(&lines)), "ka\tか\n");
        lines[2].edited = true;
        assert_eq!(text_of(kept(&lines)), "ka\tか\n");
        lines[2].outputs[0] = "ン".into();
        assert_eq!(text_of(kept(&lines)), "ka\tか\n\n[[final]]\nN\tン\n");
        assert!(romaji_check(lines.clone()).is_none());
        // All removed: the section says so, or the rules of the file would apply again.
        lines.truncate(2);
        assert_eq!(text_of(kept(&lines)), "ka\tか\n\n[[final]]\n");
        // Without such a file an empty section is not written.
        let mut lines = lines_of(&document);
        lines.extend(final_section(None));
        assert_eq!(text_of(kept(&lines)), "ka\tか\n");
        // A rule the file repeats is refused, as loading would.
        let mut lines = lines_of(&romaji_tsv::parse("N\tの\n", "t.tsv").unwrap());
        lines.extend(final_section(Some(&file)));
        assert!(romaji_check(lines).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deleting_every_key_of_a_line_drops_the_line() {
        let mut lines = lines();
        lines[3].keys.clear();
        lines[3].edited = true;
        assert!(!text_of(&lines).contains("BB"));
    }

    #[test]
    fn saving_checks_the_table_and_replaces_the_file() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-romaji-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("romaji.tsv");
        std::fs::write(&path, SOURCE).unwrap();
        let mut lines = read_lines(&path);
        lines[3].pendings = vec!["BB".into()];
        lines[3].edited = true;
        // `BB` cannot be kept after `BB`: refused, and the file stays.
        assert!(save(&path, &lines).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
        lines[3].pendings = vec!["P".into()];
        save(&path, &lines).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("BB\tっ\tP\n"));
        assert!(!dir.join("romaji.tsv.tmp").exists());
        // A rule without a key is a mistake that names its line.
        lines[3].keys = vec![String::new()];
        assert!(romaji_check(lines).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_setting_of_the_table_is_a_line_that_stays_as_written() {
        let source = "# memo\n\n[romaji]\n\tshiftMode=fallback\n\n# group\nQ\tた\n";
        let lines = lines_of(&romaji_tsv::parse(source, "t.tsv").unwrap());
        let kinds: Vec<&str> = lines.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(kinds, ["comment", "blank", "heading", "setting", "blank", "comment", "rules"]);
        // (Lines are read without the space around them.)
        assert_eq!(text_of(&lines), source.replace("\tshiftMode", "shiftMode"));
        assert!(romaji_check(lines).is_none());
    }

    fn read_lines(path: &Path) -> Vec<LineText> {
        lines_of(&read(path).unwrap())
    }
}
