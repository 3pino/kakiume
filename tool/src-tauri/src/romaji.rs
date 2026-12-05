//! The character table page: `romaji.tsv` as lines. A line of the file may stand for several rules
//! (`s(a, i, u, e, o)`); the page shows those expanded. A line the page did not touch is written back as it
//! was (comments and groups stay); a line it edited is written as one line per rule. A comment line is
//! the title of the rules after it; the page groups the lines that way.
use crate::commands::Files;
use kakiume_core::romaji_tsv::{self, Document, Line};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::State;

/// One rule as the text of its fields (as written in the file: escapes included).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RuleText {
    key: String,
    output: String,
    /// The input to keep (`bb っ b`); empty for none.
    pending: String,
    /// `@fixed @reading=かんじ`; empty for none.
    options: String,
}

impl RuleText {
    fn of(rule: &romaji_tsv::Rule) -> Self {
        // `Rule::to_text` is `key TAB output [TAB pending] [TAB @option]...`.
        let text = rule.to_text();
        let mut fields = text.split('\t');
        let key = fields.next().unwrap_or_default().to_owned();
        let output = fields.next().unwrap_or_default().to_owned();
        let rest: Vec<&str> = fields.collect();
        let (pending, options) = match rest.split_first() {
            Some((first, options)) if !first.starts_with('@') => ((*first).to_owned(), options.join(" ")),
            _ => (String::new(), rest.join(" ")),
        };
        Self { key, output, pending, options }
    }

    fn line(&self) -> String {
        let mut line = format!("{}\t{}", self.key.trim(), self.output.trim());
        if !self.pending.trim().is_empty() {
            line.push('\t');
            line.push_str(self.pending.trim());
        }
        if !self.options.trim().is_empty() {
            line.push('\t');
            line.push_str(self.options.trim());
        }
        line
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LineText {
    /// `blank`, `comment`, `heading` (the `[romaji]` line) or `rules`.
    kind: String,
    /// The line as written.
    text: String,
    rules: Vec<RuleText>,
    /// Set by the page when it changed a `rules` line: it is then written one rule per line.
    edited: bool,
}

#[derive(Serialize)]
pub struct RomajiFile {
    path: String,
    lines: Vec<LineText>,
}

fn lines_of(document: &Document) -> Vec<LineText> {
    document
        .lines
        .iter()
        .map(|line| match line {
            Line::Blank => LineText { kind: "blank".into(), text: String::new(), rules: vec![], edited: false },
            Line::Heading => LineText { kind: "heading".into(), text: "[romaji]".into(), rules: vec![], edited: false },
            Line::Comment(text) => LineText { kind: "comment".into(), text: text.clone(), rules: vec![], edited: false },
            Line::Rules { text, rules } => LineText {
                kind: "rules".into(),
                text: text.clone(),
                rules: rules.iter().map(RuleText::of).collect(),
                edited: false,
            },
        })
        .collect()
}

/// The file text for these lines.
fn text_of(lines: &[LineText]) -> String {
    let mut out = String::new();
    for line in lines {
        match line.kind.as_str() {
            "rules" if line.edited => {
                let rows: Vec<String> = line.rules.iter().map(RuleText::line).collect();
                out.push_str(&rows.join("\n"));
                if rows.is_empty() {
                    continue; // The last rule of a line was deleted: no line.
                }
            }
            _ => out.push_str(&line.text),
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

/// The character table, or `None` when settings.lua does not name one.
#[tauri::command]
pub fn romaji_load(files: State<Files>) -> Result<Option<RomajiFile>, String> {
    let Some(path) = files.romaji() else {
        return Ok(None);
    };
    Ok(Some(RomajiFile { path: path.display().to_string(), lines: lines_of(&read(path)?) }))
}

/// Why this table cannot be saved (`None` when it can), as loading it would say.
#[tauri::command]
pub fn romaji_check(lines: Vec<LineText>) -> Option<String> {
    kakiume_core::check_romaji(&text_of(&lines), "romaji.tsv").err()
}

#[tauri::command]
pub fn romaji_save(files: State<Files>, lines: Vec<LineText>) -> Result<(), String> {
    let path = files.romaji().ok_or("settings.lua に romaji = \"romaji.tsv\" がありません。")?;
    save(path, &lines)
}

fn save(path: &Path, lines: &[LineText]) -> Result<(), String> {
    let text = text_of(lines);
    kakiume_core::check_romaji(&text, &path.display().to_string())?;
    // Write beside it and rename, so the IME never reads half a file.
    let temporary = path.with_extension("tsv.tmp");
    std::fs::write(&temporary, text).map_err(|error| format!("{}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "# head\n[romaji]\ns(a, i) (さ, し)  # group\nbb\tっ\tb\nl>d\tない\t@fixed\n\n# tail\nzz んん\n";

    fn lines() -> Vec<LineText> {
        lines_of(&romaji_tsv::parse(SOURCE, "t.tsv").unwrap())
    }

    #[test]
    fn untouched_lines_are_written_back_as_they_were() {
        assert_eq!(text_of(&lines()), SOURCE);
    }

    #[test]
    fn a_group_is_shown_expanded_and_an_edit_writes_one_line_per_rule() {
        let mut lines = lines();
        assert_eq!(lines[2].rules.len(), 2);
        assert_eq!(lines[2].rules[1], RuleText { key: "si".into(), output: "し".into(), pending: String::new(), options: String::new() });
        lines[2].rules[1].output = "シ".into();
        lines[2].edited = true;
        let text = text_of(&lines);
        assert!(text.contains("# head\n[romaji]\nsa\tさ\nsi\tシ\nbb\tっ\tb\n"), "{text}");
        // The other lines keep their text.
        assert!(text.ends_with("l>d\tない\t@fixed\n\n# tail\nzz んん\n"));
        let rule = &lines[3].rules[0];
        assert_eq!((rule.key.as_str(), rule.pending.as_str()), ("bb", "b"));
        assert_eq!(lines[4].rules[0].options, "@fixed");
    }

    #[test]
    fn deleting_every_rule_of_a_line_drops_the_line() {
        let mut lines = lines();
        lines[3].rules.clear();
        lines[3].edited = true;
        assert!(!text_of(&lines).contains("bb"));
    }

    #[test]
    fn saving_checks_the_table_and_replaces_the_file() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-romaji-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("romaji.tsv");
        std::fs::write(&path, SOURCE).unwrap();
        let mut lines = read_lines(&path);
        lines[3].rules[0].pending = "bb".into();
        lines[3].edited = true;
        // `bb` cannot be kept after `bb`: refused, and the file stays.
        assert!(save(&path, &lines).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
        lines[3].rules[0].pending = "p".into();
        save(&path, &lines).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("bb\tっ\tp\n"));
        assert!(!dir.join("romaji.tsv.tmp").exists());
        // A rule without a key is a mistake that names its line.
        lines[3].rules[0].key.clear();
        assert!(romaji_check(lines).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn read_lines(path: &Path) -> Vec<LineText> {
        lines_of(&read(path).unwrap())
    }
}
