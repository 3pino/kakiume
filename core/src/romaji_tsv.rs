//! `romaji.tsv` (the character table, with the rules for the end of the input under `[[final]]`),
//! `final.tsv` (those rules in a file of their own, the earlier way) and `symbols.tsv` (the symbol
//! and bracket groups) as text; see docs/romaji.md.
//!
//! A `romaji.tsv` is read into a [`Document`]: its lines as written (blank, comment, heading, rule
//! line) with the rules each line stands for. A line may stand for several rules (`KA,KI,KU  か,き,く`:
//! the items of its fields, separated by commas, go together); the tool edits such a line as it is.
//! The loader turns a document into the Lua source of the table `config::apply_romaji` reads, so the
//! rules go through one set of checks.
use std::collections::HashSet;
use std::fmt::Write as _;

const MAX_BYTES: usize = 1024 * 1024;
// Rules one line can stand for.
const MAX_EXPANSION: usize = 1000;
// The item that is nothing: an empty column, or an empty item among several.
const NOTHING: &str = "\\0";

/// Text written as already converted: a line of four columns, or of five with its reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmed {
    pub text: String,
    pub reading: Option<String>,
}

/// One rule: the keys, what they produce, and the input to keep after producing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The keys as written (`ka`, `Exclam`, `l>d`).
    pub key: String,
    /// Confirmed text, written before the output.
    pub confirmed: Option<Confirmed>,
    /// The output; several are alternative readings (`a|b`). With confirmed text, the text to
    /// convert, which may be empty.
    pub output: Vec<String>,
    /// The input that stays for the next rule (`bb っ b`).
    pub pending: Option<String>,
    /// `fixed`, `reading=かんじ`, ... (written with a leading `@`).
    pub options: Vec<String>,
}

impl Rule {
    /// The line that writes this rule (one rule, no groups).
    pub fn to_text(&self) -> String {
        let output: Vec<String> = self.output.iter().map(|text| escape(text)).collect();
        if let Some(confirmed) = &self.confirmed {
            let column = |text: String| if text.is_empty() { NOTHING.to_owned() } else { text };
            let mut columns = vec![escape(&self.key), escape(&confirmed.text)];
            columns.extend(confirmed.reading.as_deref().map(escape));
            columns.push(column(output.join("|")));
            columns.push(column(self.pending.as_deref().map(escape).unwrap_or_default()));
            return columns.join("\t");
        }
        let mut line = format!("{}\t{}", escape(&self.key), output.join("|"));
        if let Some(pending) = &self.pending {
            let _ = write!(line, "\t{}", escape(pending));
        }
        for option in &self.options {
            let _ = write!(line, "\t@{}", escape(option));
        }
        line
    }
}

/// The cells of a rule line as written: the items of each field (cut at commas; escapes kept).
/// The tool shows and edits them; `to_text` writes the line back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    pub keys: Vec<String>,
    /// The confirmed text (four and five columns): none, one for all the keys, or one for each
    /// (`\0`: that key has none).
    pub confirmed: Vec<String>,
    /// The reading of the confirmed text (five columns).
    pub readings: Vec<String>,
    pub outputs: Vec<String>,
    /// The input to keep: none, one for all the keys, or one for each (`\0` keeps nothing).
    pub pendings: Vec<String>,
    /// `@fixed`, `@reading=かんじ`, ... as written (with the `@`).
    pub options: Vec<String>,
    /// A trailing comment as written (`# note`); empty for none.
    pub comment: String,
}

impl Cells {
    pub fn to_text(&self) -> String {
        let mut line = self.keys.join(",");
        // The number of columns tells the form, so those of confirmed text are all written.
        let confirmed = !self.confirmed.is_empty();
        for items in [&self.confirmed, &self.readings, &self.outputs] {
            if !items.is_empty() {
                let _ = write!(line, "\t{}", items.join(","));
            }
        }
        if !self.pendings.is_empty() {
            let _ = write!(line, "\t{}", self.pendings.join(","));
        } else if confirmed {
            let _ = write!(line, "\t{NOTHING}");
        }
        for option in &self.options {
            let _ = write!(line, "\t{option}");
        }
        if !self.comment.is_empty() {
            let _ = write!(line, "\t{}", self.comment);
        }
        line
    }
}

/// Which section of a `romaji.tsv` follows: the rules, or those of the end of the input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RomajiSection {
    #[default]
    Romaji,
    Final,
}

impl RomajiSection {
    pub fn heading(self) -> &'static str {
        match self {
            Self::Romaji => "[[romaji]]",
            Self::Final => "[[final]]",
        }
    }
}

/// Which file a document is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// `romaji.tsv`
    #[default]
    Romaji,
    /// `final.tsv`
    Final,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Blank,
    /// A whole-line comment, as written (starts with `#`). In a `romaji.tsv` it is also the title of
    /// the group of rules that follow it (the tool shows the groups).
    Comment(String),
    /// The `[romaji]` heading (a romaji.tsv may have one; the rules do not depend on it).
    Heading,
    /// `[[romaji]]` or `[[final]]` in a romaji.tsv: the rules after it are of that section.
    Section(RomajiSection),
    /// A setting of the table (`shiftMode=fallback`), as written, under the `[romaji]` heading.
    Setting { text: String, name: String, value: String },
    /// A rule line as written (with any trailing comment), its cells and the rules it stands for.
    Rules { text: String, cells: Cells, rules: Vec<Rule> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    pub kind: Kind,
    pub lines: Vec<Line>,
}

impl Document {
    /// The file text.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            match line {
                Line::Blank => {}
                Line::Comment(text) | Line::Rules { text, .. } | Line::Setting { text, .. } => {
                    out.push_str(text)
                }
                Line::Heading => out.push_str("[romaji]"),
                Line::Section(section) => out.push_str(section.heading()),
            }
            out.push('\n');
        }
        out
    }

    /// Whether a romaji.tsv says what applies at the end of the input (it has `[[final]]`, with rules
    /// or without).
    pub fn has_final_section(&self) -> bool {
        self.lines.contains(&Line::Section(RomajiSection::Final))
    }

    /// The Lua source of the table `config::apply_romaji` reads (a `final.tsv` gives only `final`).
    /// `final` is there, empty if need be, for a romaji.tsv with `[[final]]`.
    pub(crate) fn to_lua(&self) -> Result<String, String> {
        let mut romaji = Vec::new();
        let mut finals = Vec::new();
        let mut settings = Vec::new();
        let mut section = RomajiSection::Romaji;
        for line in &self.lines {
            if let Line::Setting { name, value, .. } = line {
                settings.push(format!("  {name} = {},\n", lua_string(value)));
            }
            if let Line::Section(next) = line {
                section = *next;
            }
            let Line::Rules { rules, .. } = line else { continue };
            for rule in rules {
                let key = normalize_key(&rule.key);
                match (self.kind, section) {
                    (Kind::Romaji, RomajiSection::Romaji) => romaji.push((key, rule_value(rule)?)),
                    _ => finals.push((key, lua_string(&rule.output[0]))),
                }
            }
        }
        let mut out = String::from("return {\n");
        out.extend(settings);
        let mut write_rules = |name: &str, rules: &[(String, String)]| {
            let _ = writeln!(out, "  {name} = {{");
            for (key, value) in rules {
                let _ = writeln!(out, "    [{}] = {value},", lua_string(key));
            }
            out.push_str("  },\n");
        };
        write_rules("romaji", &romaji);
        if !finals.is_empty() || self.has_final_section() {
            write_rules("final", &finals);
        }
        out.push_str("}\n");
        Ok(out)
    }
}

/// Reads a `romaji.tsv`.
pub fn parse(source: &str, name: &str) -> Result<Document, String> {
    parse_as(source, name, Kind::Romaji)
}

/// Reads a `final.tsv`: every line is a rule of the end of the input; there are no headings.
/// (In a `romaji.tsv` the same lines go under `[[final]]`.)
pub fn parse_final(source: &str, name: &str) -> Result<Document, String> {
    parse_as(source, name, Kind::Final)
}

fn parse_as(source: &str, name: &str, kind: Kind) -> Result<Document, String> {
    if source.len() > MAX_BYTES {
        return Err(format!("{name}: file exceeds 1 MiB"));
    }
    let mut document = Document { kind, lines: Vec::new() };
    let mut keys = HashSet::new();
    let mut section = RomajiSection::Romaji;
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let text = raw.trim();
        let at = |message: String| format!("{name}:{}: {message}", index + 1);
        if text.is_empty() {
            document.lines.push(Line::Blank);
        } else if text.starts_with('#') {
            document.lines.push(Line::Comment(text.to_owned()));
        } else if let Some(title) = text
            .strip_prefix("[[")
            .and_then(|rest| rest.strip_suffix("]]"))
            .filter(|_| kind == Kind::Romaji)
        {
            section = match title.trim().to_ascii_lowercase().as_str() {
                "romaji" => RomajiSection::Romaji,
                "final" => RomajiSection::Final,
                other => return Err(at(format!("unknown section [[{other}]]; use [[romaji]] or [[final]]"))),
            };
            document.lines.push(Line::Section(section));
        } else if let Some(title) = text.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            let title = title.trim().to_ascii_lowercase();
            if kind == Kind::Romaji && title == "romaji" {
                if document.lines.contains(&Line::Heading) {
                    return Err(at("[romaji] is written once".into()));
                }
                document.lines.push(Line::Heading);
                continue;
            }
            return Err(at(match (kind, title.as_str()) {
                (Kind::Final, _) => "a final.tsv has no headings: write one rule on each line".into(),
                (_, "final") => "unknown section [final]; write [[final]]".into(),
                (_, "symbols" | "brackets") => {
                    "[symbols] and [brackets] are in symbols.tsv (settings.jsonc: \"symbols\": \"symbols.tsv\")".into()
                }
                _ => "a romaji.tsv has only the [romaji] heading: title a group of rules with a # line".into(),
            }));
        } else if let Some((name, value)) = setting_of(text).filter(|_| kind == Kind::Romaji) {
            if !document.lines.contains(&Line::Heading) {
                return Err(at(format!("write {name} under the [romaji] heading")));
            }
            if document.lines.iter().any(|line| matches!(line, Line::Setting { name: seen, .. } if *seen == name)) {
                return Err(at(format!("{name} is written once")));
            }
            match name.as_str() {
                "shiftMode" => {
                    if crate::config::ShiftMode::parse(&value).is_none() {
                        return Err(at(format!("shiftMode is ignore, fallback or strict, not {value:?}")));
                    }
                }
                _ => return Err(at(format!("unknown setting {name}; the setting of a table is shiftMode"))),
            }
            document.lines.push(Line::Setting { text: text.to_owned(), name, value });
        } else {
            let tabs = raw[raw.trim_end().len()..].matches('\t').count();
            // The rules under [[final]] are written like those of a final.tsv.
            let end = match (kind, section) {
                (Kind::Final, _) => Some("a final.tsv"),
                (Kind::Romaji, RomajiSection::Final) => Some("a [[final]]"),
                (Kind::Romaji, RomajiSection::Romaji) => None,
            };
            let (cells, rules) = rules_of_line(text, end, tabs).map_err(&at)?;
            for rule in &rules {
                if end.is_none() {
                    rule_value(rule).map_err(&at)?;
                }
                let normalized = normalize_key(&rule.key);
                if !keys.insert(normalized) {
                    return Err(at(format!("duplicate key: {}", rule.key)));
                }
            }
            document.lines.push(Line::Rules { text: text.to_owned(), cells, rules });
        }
    }
    Ok(document)
}

/// `name=value` on a line of its own: a setting of the table, not a rule.
fn setting_of(text: &str) -> Option<(String, String)> {
    let (name, value) = text.split_once('=')?;
    let word = |text: &str| !text.is_empty() && !text.contains(char::is_whitespace);
    (word(name) && word(value) && name.chars().all(|ch| ch.is_ascii_alphabetic()))
        .then(|| (name.to_owned(), value.to_owned()))
}

/// Converts the text of a `romaji.tsv` into Lua source.
pub(crate) fn to_lua(source: &str, name: &str) -> Result<String, String> {
    parse(source, name)?.to_lua().map_err(|error| format!("{name}: {error}"))
}

/// Converts the text of a `final.tsv` into Lua source (`return {romaji = {}, final = {...}}`).
pub(crate) fn final_to_lua(source: &str, name: &str) -> Result<String, String> {
    parse_final(source, name)?.to_lua().map_err(|error| format!("{name}: {error}"))
}

/// The cells of a rule line, and the rules they stand for: item *n* of each column make rule *n*.
/// `tabs` counts the TABs the line ends with; `end` names where a rule of the end of the input is
/// (`None`: any other rule).
fn rules_of_line(line: &str, end: Option<&str>, tabs: usize) -> Result<(Cells, Vec<Rule>), String> {
    let (fields, comment, gap) = split_fields(line);
    let is_final = end.is_some();
    if fields.len() < 2 {
        return Err("write a key and its output on a line, separated by a TAB or spaces".into());
    }
    if let Some(end) = end.filter(|_| fields.len() > 2) {
        return Err(format!("{end} rule takes only a key and its output"));
    }
    let columns = columns_of(&fields);
    // An empty column made with TABs alone would be skipped, and the line would mean something
    // else. Lines of two and three columns line up with several TABs; one of four cannot, as it
    // may be a line of five with an empty column.
    let ends_with_tab = comment.is_empty() && tabs > 0;
    if !is_final && (ends_with_tab && tabs > 1 || columns == 4 && (gap || ends_with_tab)) {
        return Err(
            "an empty column is written \\0, not left between TABs or at the end of the line".into(),
        );
    }
    if columns > 5 {
        return Err("a line has at most five columns: key, confirmed text, its reading, text to convert, input to keep".into());
    }
    // After the columns: the options (@...).
    if let Some(field) = fields.iter().skip(columns).find(|field| !field.starts_with('@')) {
        return Err(format!(
            "unexpected {field}: after the output come the input to keep, then options that start with @"
        ));
    }
    let confirmed_line = columns >= 4;
    if confirmed_line && fields.len() > columns {
        return Err("a line with confirmed text takes no options".into());
    }
    let cells = cells_of_fields(&fields, comment);
    let count = cells.keys.len();
    if confirmed_line && ![1, count].contains(&cells.confirmed.len()) {
        return Err(format!(
            "the confirmed text is one for all the keys, or one for each: {count} keys and {} texts",
            cells.confirmed.len()
        ));
    }
    if ![0, 1, count].contains(&cells.readings.len()) {
        return Err(format!(
            "the reading is one for all the keys, or one for each: {count} keys and {} readings",
            cells.readings.len()
        ));
    }
    if ![1, count].contains(&cells.outputs.len()) {
        return Err(format!(
            "the output is one for all the keys, or one for each (separated by commas): {count} keys and {} outputs",
            cells.outputs.len()
        ));
    }
    if ![0, 1, count].contains(&cells.pendings.len()) {
        return Err(format!(
            "the input to keep is one for all the keys, or one for each: {count} keys and {} inputs",
            cells.pendings.len()
        ));
    }
    if count > MAX_EXPANSION {
        return Err(format!("a line stands for {count} rules (at most {MAX_EXPANSION})"));
    }
    let mut options = Vec::new();
    for option in &cells.options {
        match unescape(option, false)?.remove(0).strip_prefix('@') {
            Some(name) if !name.is_empty() => options.push(name.to_owned()),
            _ => return Err("empty option after @".into()),
        }
    }
    let mut rules = Vec::new();
    for item in 0..count {
        let key = unescape(&cells.keys[item], false)?.remove(0);
        if key.is_empty() {
            return Err("empty key".into());
        }
        // This key's item of a column (`None`: the line has no such column).
        let column = |items: &[String], bar: bool| -> Result<Option<Vec<String>>, String> {
            match items {
                [] => Ok(None),
                [one] => unescape(one, bar).map(Some),
                many => unescape(&many[item], bar).map(Some),
            }
        };
        let one = |items: &[String]| -> Result<String, String> {
            Ok(column(items, false)?.map_or_else(String::new, |mut text| text.remove(0)))
        };
        let text = one(&cells.confirmed)?;
        // One for each of several keys may be empty: that key has no confirmed text.
        if confirmed_line && text.is_empty() && !(count > 1 && cells.confirmed.len() == count) {
            return Err("empty confirmed text".into());
        }
        let reading = Some(one(&cells.readings)?).filter(|reading| !reading.is_empty());
        if text.is_empty() && reading.is_some() {
            return Err("a reading without confirmed text".into());
        }
        let confirmed = (!text.is_empty()).then_some(Confirmed { text, reading });
        // Only the output of a [romaji] rule without confirmed text may list alternatives (a|b).
        let output = column(&cells.outputs, !is_final && !confirmed_line)?.unwrap_or_default();
        if confirmed.is_none() && output.iter().any(String::is_empty) {
            return Err("empty output".into());
        }
        // One for each of several keys may be empty: that key keeps nothing (`BB,CC,SA  っ,っ,さ  B,C,\0`).
        let each = count > 1 && cells.pendings.len() == count;
        let pending = match column(&cells.pendings, false)? {
            Some(mut text) => match text.remove(0) {
                text if text.is_empty() && (each || confirmed_line) => None,
                text if text.is_empty() => return Err("empty input to keep".into()),
                text => Some(text),
            },
            None => None,
        };
        // Checked here to name the line (`config::apply_romaji` checks the other rules).
        let romaji = |text: &str| text.chars().all(|c| c.is_ascii_alphabetic() || c == '-' || c == '\'');
        if confirmed.is_some()
            && pending.as_deref().is_some_and(|pending| {
                !romaji(pending) || pending.len() >= normalize_key(&key).len()
            })
        {
            return Err("the input to keep is romaji shorter than the key; an empty column is written \\0".into());
        }
        rules.push(Rule { key, confirmed, output, pending, options: options.clone() });
    }
    Ok((cells, rules))
}

// The Lua value of one [romaji] rule: a plain output, `{output, kept}`, `{text = ...}`,
// `{alternatives = ...}` or `{confirmed = ...}`.
fn rule_value(rule: &Rule) -> Result<String, String> {
    if let Some(confirmed) = &rule.confirmed {
        let mut parts = vec![format!("confirmed = {}", lua_string(&confirmed.text))];
        let output = rule.output.first().filter(|output| !output.is_empty());
        parts.extend(confirmed.reading.as_deref().map(|text| format!("reading = {}", lua_string(text))));
        parts.extend(output.map(|text| format!("output = {}", lua_string(text))));
        // The input to keep is typed text: `B` is `b`, like the keys of the file.
        parts.extend(rule.pending.as_deref().map(|text| format!("pending = {}", lua_string(&text.to_ascii_lowercase()))));
        return Ok(format!("{{{}}}", parts.join(", ")));
    }
    let mut fields: Vec<(&str, String)> = Vec::new();
    let mut convert = None;
    for option in &rule.options {
        let (name, value) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (option.as_str(), None),
        };
        let flag = |name: &str| match value {
            None | Some("true") => Ok("true"),
            Some("false") => Ok("false"),
            Some(other) => Err(format!("{name} is true or false, not {other:?}")),
        };
        match name {
            "fixed" => {
                if value.is_some() {
                    return Err("@fixed takes no value".into());
                }
                if convert.is_some() {
                    return Err("use only one of @fixed and @convert".into());
                }
                convert = Some("false");
            }
            "convert" => {
                if convert.is_some() {
                    return Err("use only one of @fixed and @convert".into());
                }
                convert = Some(flag(name)?);
            }
            "reading" => {
                let reading = value
                    .filter(|value| !value.is_empty())
                    .ok_or("@reading needs a value: @reading=かんじ")?;
                fields.push(("reading", lua_string(reading)));
            }
            "restruct" | "split" | "merge" => {
                let name = ["restruct", "split", "merge"].into_iter().find(|n| *n == name).unwrap();
                fields.push((name, flag(name)?.to_owned()));
            }
            other => {
                return Err(format!(
                    "unknown option @{other}; use @fixed, @convert, @reading=, @restruct, @split or @merge"
                ))
            }
        }
    }
    let has_options = convert.is_some() || !fields.is_empty();
    if rule.output.len() > 1 {
        if has_options || rule.pending.is_some() {
            return Err("an output with alternatives (a|b) takes no options and no kept input".into());
        }
        return Ok(format!("{{alternatives = {}}}", list(rule.output.iter().map(|text| lua_string(text)))));
    }
    let text = lua_string(&rule.output[0]);
    if let Some(pending) = &rule.pending {
        if has_options {
            return Err("a rule that keeps input cannot have options".into());
        }
        // The input to keep is typed text: `B` is `b`, like the keys of the file.
        return Ok(format!("{{{text}, {}}}", lua_string(&pending.to_ascii_lowercase())));
    }
    if !has_options {
        return Ok(text);
    }
    let mut parts = vec![format!("text = {text}")];
    if let Some(convert) = convert {
        parts.push(format!("convert = {convert}"));
    }
    parts.extend(fields.into_iter().map(|(name, value)| format!("{name} = {value}")));
    Ok(format!("{{{}}}", parts.join(", ")))
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("{{{}}}", items.collect::<Vec<_>>().join(", "))
}

// ---- notation of one field ----

// Splits a line into fields at whitespace, except next to a comma (`KA, KI` is one field). A field that
// starts with `#` begins a comment that runs to the end of the line (returned as written).
// Escapes are kept as written. The last value: two TABs or more are between two of the fields.
fn split_fields(line: &str) -> (Vec<String>, String, bool) {
    let chars: Vec<char> = line.chars().collect();
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut comment = String::new();
    let mut gap = false;
    let mut ends_with_comma = false;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        at += 1;
        match c {
            '\\' => {
                field.push(c);
                field.extend(chars.get(at));
                at += 1;
                ends_with_comma = false;
            }
            c if c.is_whitespace() => {
                let next = chars[at..].iter().find(|c| !c.is_whitespace());
                if !field.is_empty() && !ends_with_comma && next != Some(&',') {
                    fields.push(std::mem::take(&mut field));
                    let space = chars[at - 1..].iter().take_while(|c| c.is_whitespace());
                    gap |= space.filter(|c| **c == '\t').count() > 1 && next.is_some_and(|c| *c != '#');
                }
            }
            '#' if field.is_empty() => {
                comment = chars[at - 1..].iter().collect();
                break;
            }
            c => {
                field.push(c);
                ends_with_comma = c == ',';
            }
        }
    }
    if !field.is_empty() {
        fields.push(field);
    }
    (fields, comment, gap)
}

// The columns of a line: the key and the output, then what comes before the options.
fn columns_of(fields: &[String]) -> usize {
    fields.len().min(2) + fields.iter().skip(2).take_while(|field| !field.starts_with('@')).count()
}

/// The cells of a rule line as written: `fields` are those of `split_fields`.
fn cells_of_fields(fields: &[String], comment: String) -> Cells {
    let items = |index: Option<usize>| index.and_then(|at| fields.get(at)).map_or_else(Vec::new, |field| split_items(field));
    let columns = columns_of(fields);
    // Key, output, input to keep; with confirmed text: key, confirmed, (reading), output, input to keep.
    let [confirmed, reading, output, pending] = match columns {
        4 => [Some(1), None, Some(2), Some(3)],
        5 => [Some(1), Some(2), Some(3), Some(4)],
        _ => [None, None, Some(1), (columns > 2).then_some(2)],
    };
    Cells {
        keys: items(Some(0)),
        confirmed: items(confirmed),
        readings: items(reading),
        outputs: items(output),
        pendings: items(pending),
        options: fields.iter().skip(columns).cloned().collect(),
        comment,
    }
}

/// The cells of a rule line (one that `parse` accepted), as written.
pub fn cells_of(line: &str) -> Cells {
    let (fields, comment, _) = split_fields(line);
    cells_of_fields(&fields, comment)
}

// A field cut at its commas (`\,` is a comma of the text); escapes are kept.
fn split_items(field: &str) -> Vec<String> {
    let mut items = vec![String::new()];
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                items.last_mut().unwrap().push(c);
                items.last_mut().unwrap().extend(chars.next());
            }
            ',' => items.push(String::new()),
            c => items.last_mut().unwrap().push(c),
        }
    }
    items
}

fn escaped(next: Option<char>) -> Result<char, String> {
    Ok(match next {
        Some(c @ ('\\' | '(' | ')' | ',' | '|' | '#' | '@')) => c,
        Some('s') => ' ',
        Some('t') => '\t',
        Some(c) => return Err(format!("unknown escape \\{c}")),
        None => return Err("a field cannot end with \\".into()),
    })
}

// The text of one item with its escapes resolved, split at `|` into the alternatives (when allowed).
fn unescape(item: &str, allow_bar: bool) -> Result<Vec<String>, String> {
    let mut segments = vec![String::new()];
    let mut chars = item.chars();
    while let Some(c) = chars.next() {
        match c {
            // `\0` is nothing: an item that is empty (`BB,CC,SA  っ,っ,さ  B,C,\0`), which a bare empty item
            // cannot be (a TAB beside a comma does not end a field).
            '\\' => match chars.next() {
                Some('0') => {}
                next => segments.last_mut().unwrap().push(escaped(next)?),
            },
            '|' if allow_bar => segments.push(String::new()),
            '|' => return Err("| is only for alternatives in the output (write \\| for the character)".into()),
            c => segments.last_mut().unwrap().push(c),
        }
    }
    Ok(segments)
}

// The text of an item that writes `text` literally.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for (index, c) in text.chars().enumerate() {
        match c {
            '\\' | ',' | '|' => {
                out.push('\\');
                out.push(c);
            }
            '#' | '@' if index == 0 => {
                out.push('\\');
                out.push(c);
            }
            ' ' => out.push_str("\\s"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

// Key names are the ones of the Lua table (`KA`, `Exclam`, `F12`, `L>D`); a lowercase letter or a digit
// outside a name is a key of its own: `ka` is `KA`, `1` is `N1`.
pub fn normalize_key(text: &str) -> String {
    let mut out = String::new();
    // Inside a name (`Exclam`, `F12`): the rest of its letters and digits belong to it.
    let mut in_name = false;
    let mut after_digit = false;
    for c in text.chars() {
        match c {
            'A'..='Z' => {
                in_name = true;
                after_digit = false;
                out.push(c);
            }
            'a'..='z' if in_name && !after_digit => out.push(c),
            'a'..='z' => {
                in_name = false;
                after_digit = false;
                out.push(c.to_ascii_uppercase());
            }
            '0'..='9' if in_name => {
                after_digit = true;
                out.push(c);
            }
            '0'..='9' => {
                out.push('N');
                out.push(c);
            }
            c => {
                in_name = false;
                after_digit = false;
                out.push(c);
            }
        }
    }
    out
}

fn lua_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {
                let mut bytes = [0; 4];
                for byte in c.encode_utf8(&mut bytes).bytes() {
                    let _ = write!(out, "\\{byte:03}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---- symbols.tsv ----

/// Which section of `symbols.tsv` a line belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SymbolSection {
    #[default]
    Candidates,
    Autocursor,
    Pairs,
}

impl SymbolSection {
    pub fn heading(self) -> &'static str {
        match self {
            Self::Candidates => "[[candidates]]",
            Self::Autocursor => "[[autocursor]]",
            Self::Pairs => "[[pairs]]",
        }
    }
}

/// One line of `symbols.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SymbolLine {
    Blank,
    /// A whole-line `#` comment.
    Comment(String),
    /// The `[symbols]` heading.
    Heading,
    /// `[[candidates]]`, `[[autocursor]]`, or `[[pairs]]`.
    Section(SymbolSection),
    /// A data line of whitespace-separated symbol items.
    Items {
        section: SymbolSection,
        text: String,
        items: Vec<String>,
    },
}

/// Parsed `symbols.tsv` preserving comments, blank lines, and untouched lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SymbolsDocument {
    pub lines: Vec<SymbolLine>,
}

impl SymbolsDocument {
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            match line {
                SymbolLine::Blank => {}
                SymbolLine::Comment(text) | SymbolLine::Items { text, .. } => out.push_str(text),
                SymbolLine::Heading => out.push_str("[symbols]"),
                SymbolLine::Section(section) => out.push_str(section.heading()),
            }
            out.push('\n');
        }
        out
    }

    pub(crate) fn to_lua(&self) -> String {
        let mut candidates: Vec<String> = Vec::new();
        let mut autocursor: Vec<String> = Vec::new();
        let mut pairs: Vec<String> = Vec::new();
        for line in &self.lines {
            let SymbolLine::Items { section, items, .. } = line else {
                continue;
            };
            match section {
                SymbolSection::Candidates => {
                    candidates.push(list(items.iter().map(|s| lua_string(s))));
                }
                SymbolSection::Autocursor => {
                    for item in items {
                        autocursor.push(lua_string(item));
                    }
                }
                SymbolSection::Pairs => {
                    pairs.push(list(items.iter().map(|s| lua_string(s))));
                }
            }
        }
        let mut out = String::from("return {");
        if !candidates.is_empty() {
            let _ = write!(out, "symbols = {},", list(candidates.into_iter()));
        }
        if !autocursor.is_empty() {
            let _ = write!(out, "autocursor = {},", list(autocursor.into_iter()));
        }
        if !pairs.is_empty() {
            let _ = write!(out, "pairs = {},", list(pairs.into_iter()));
        }
        out.push('}');
        out
    }
}

/// Formats one item of `symbols.tsv` for writing.
pub fn escape_symbol(item: &str) -> String {
    let mut out = String::with_capacity(item.len());
    let mut chars = item.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' => out.push_str("\\s"),
            '\t' => out.push_str("\\t"),
            '\\' if matches!(chars.peek(), Some('s' | 't' | '\\')) => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out
}

/// Reads a `symbols.tsv`.
pub fn parse_symbols(source: &str, name: &str) -> Result<SymbolsDocument, String> {
    if source.len() > MAX_BYTES {
        return Err(format!("{name}: file exceeds 1 MiB"));
    }
    let mut document = SymbolsDocument::default();
    let mut section = SymbolSection::Candidates;
    let mut has_heading = false;
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let at = |message: String| format!("{name}:{}: {message}", index + 1);
        let line = raw.trim();
        if line.is_empty() {
            document.lines.push(SymbolLine::Blank);
            continue;
        }
        if line.starts_with('#') {
            document.lines.push(SymbolLine::Comment(line.to_owned()));
            continue;
        }
        if let Some(title) = line.strip_prefix("[[").and_then(|rest| rest.strip_suffix("]]")) {
            section = match title.trim().to_ascii_lowercase().as_str() {
                "candidates" => SymbolSection::Candidates,
                "autocursor" => SymbolSection::Autocursor,
                "pairs" => SymbolSection::Pairs,
                other => {
                    return Err(at(format!(
                        "unknown section [[{other}]]; use [[candidates]], [[autocursor]], or [[pairs]]"
                    )));
                }
            };
            document.lines.push(SymbolLine::Section(section));
            continue;
        }
        if let Some(title) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            match title.trim().to_ascii_lowercase().as_str() {
                "symbols" => {
                    if has_heading {
                        return Err(at("[symbols] is written once".into()));
                    }
                    has_heading = true;
                    document.lines.push(SymbolLine::Heading);
                }
                other => {
                    return Err(at(format!(
                        "unknown section [{other}]; use [symbols], [[candidates]], [[autocursor]], or [[pairs]]"
                    )));
                }
            }
            continue;
        }
        let items: Vec<String> = line.split_whitespace().map(unescape_symbol).collect();
        document.lines.push(SymbolLine::Items {
            section,
            text: line.to_owned(),
            items,
        });
    }
    Ok(document)
}

/// Converts the text of a `symbols.tsv` into the Lua source that `config` reads.
pub(crate) fn symbols_to_lua(source: &str, name: &str) -> Result<String, String> {
    Ok(parse_symbols(source, name)?.to_lua())
}

// A field of symbols.tsv: literal symbols, with only `\s`, `\t`, and `\\` unescaped so a bare `\`
// (like in `￥ ＼ \`) or `#` works directly without extra escaping.
fn unescape_symbol(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('s') => out.push(' '),
                Some('t') => out.push('\t'),
                Some('\\') | None => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Chord;
    use crate::config::{self, RomajiRule};

    fn load(source: &str) -> Result<crate::config::Settings, String> {
        let mut settings = config::defaults()?;
        let lua = config::execute_source(to_lua(source, "t.tsv")?.as_bytes(), "t.tsv")?;
        config::apply_romaji(&mut settings, &config::returned_table(&lua)?, "t.tsv")?;
        Ok(settings)
    }

    #[test]
    fn the_items_of_a_line_go_together() {
        let settings = load(
            "sa,si,su,se,so\tさ, し, す, せ, そ\nKK,TT\tっ\tK,T\n1\t1\nnMinus\tん\t-\nBB,CC\tっ\tB\nQ,W\tx,y\nGG,HH,JJ\tu,v,w\ta,\\0,c\n",
        )
        .unwrap();
        // An empty item of the kept inputs: that key keeps nothing.
        assert_eq!(settings.romaji_rule("gg"), Some(&RomajiRule::Carry { output: "u".into(), pending: Chord::tokens_from_str("a") }));
        assert_eq!(settings.romaji_rule("hh"), Some(&RomajiRule::Output("v".into())));
        assert_eq!(settings.romaji_rule("jj"), Some(&RomajiRule::Carry { output: "w".into(), pending: Chord::tokens_from_str("c") }));
        // The 1st item of each field goes with the 1st of the others (no combinations).
        assert_eq!(settings.romaji_rule("kt"), None);
        assert_eq!(settings.romaji_rule("q"), Some(&RomajiRule::Output("x".into())));
        assert_eq!(settings.romaji_rule("w"), Some(&RomajiRule::Output("y".into())));
        // One output or one kept input stands for all the keys (`B` is typed text: `b`).
        assert_eq!(settings.romaji_rule("cc"), Some(&RomajiRule::Carry { output: "っ".into(), pending: Chord::tokens_from_str("b") }));
        assert_eq!(settings.romaji_rule("sa"), Some(&RomajiRule::Output("さ".into())));
        assert_eq!(settings.romaji_rule("so"), Some(&RomajiRule::Output("そ".into())));
        assert_eq!(
            settings.romaji_rule("kk"),
            Some(&RomajiRule::Carry { output: "っ".into(), pending: Chord::tokens_from_str("k") })
        );
        assert_eq!(settings.romaji_rule("tt"), Some(&RomajiRule::Carry { output: "っ".into(), pending: Chord::tokens_from_str("t") }));
        assert_eq!(settings.romaji_rule("1"), Some(&RomajiRule::Output("1".into())));
        assert_eq!(settings.romaji_rule("n-"), Some(&RomajiRule::Carry { output: "ん".into(), pending: Chord::tokens_from_str("-") }));
    }

    #[test]
    fn spaces_separate_fields_like_tabs_and_comments_are_skipped() {
        let settings = load("# comment\n\n  ka   か  # trailing\n").unwrap();
        assert_eq!(settings.romaji_rule("ka"), Some(&RomajiRule::Output("か".into())));
        // A # that is the output itself is written \#.
        let settings = load("ka\t\\#\n").unwrap();
        assert_eq!(settings.romaji_rule("ka"), Some(&RomajiRule::Output("#".into())));
    }

    #[test]
    fn text_rules_and_alternatives() {
        let settings = load(
            "l>d\tない\t@fixed\nl>k\t感じ\t@reading=かんじ\nzz\tない\t@convert=false @restruct\nl>r\tかえりたい|かえたい\nzx\t漢字\t@reading=かんじ\n",
        )
        .unwrap();
        assert_eq!(settings.romaji.len(), 5);
        assert!(matches!(settings.romaji_rule("zz"), Some(RomajiRule::Text(ref t)) if !t.convert && t.merge));
    }

    #[test]
    fn a_key_string_that_starts_with_the_keys_of_a_rule_is_left_out() {
        let settings = load("Space>F\tあ\nSpace>FS\t☆\nSpace>JS\t★\n").unwrap();
        assert_eq!(settings.romaji_sequences.len(), 1);
        assert!(settings.romaji_sequences.contains_key(&config::parse_rule_key("Space>JS").unwrap()));
    }

    #[test]
    fn mistakes_name_the_line() {
        for (source, expected) in [
            ("ka\tか\nka\tこ\n", "t.tsv:2: duplicate key: ka"),
            ("a,i\tあ,い,う\n", "t.tsv:1: the output is one for all the keys, or one for each"),
            ("a,i,u\tあ\tx,y\n", "t.tsv:1: the input to keep is one for all the keys, or one for each"),
            ("a,,i\tあ\n", "t.tsv:1: empty key"),
            ("a,i\tあ,\n", "t.tsv:1: empty output"),
            ("a\tあ\t\\s,\n", "t.tsv:1: the input to keep is one for all the keys, or one for each"),
            ("a,i,u\tあ\tk,k\n", "t.tsv:1: the input to keep is one for all the keys, or one for each"),
            ("ka\n", "t.tsv:1: write a key"),
            ("[kana]\n", "t.tsv:1: a romaji.tsv has only the [romaji] heading"),
            ("[romaji]\nka\tか\n[romaji]\n", "t.tsv:3: [romaji] is written once"),
            ("[final]\n", "t.tsv:1: unknown section [final]; write [[final]]"),
            ("[[kana]]\n", "t.tsv:1: unknown section [[kana]]; use [[romaji]] or [[final]]"),
            ("[[final]]\nn\tん\tk\n", "t.tsv:2: a [[final]] rule takes only a key and its output"),
            ("[[final]]\nn\ta|b\n", "t.tsv:2: | is only for alternatives"),
            ("n\tん\n[[final]]\nN\tん\n", "t.tsv:3: duplicate key: N"),
            ("k\\1\tっ\tk\n", "t.tsv:1: unknown escape \\1"),
            ("[symbols]\n", "t.tsv:1: [symbols] and [brackets] are in symbols.tsv"),
            ("ka\tか\t@color=red\n", "t.tsv:1: unknown option @color"),
            ("ka\tか|き\t@fixed\n", "t.tsv:1: an output with alternatives"),
            ("ka\tか\tk\tx\ty\tz\n", "t.tsv:1: a line has at most five columns"),
            ("ka\tか\t@fixed k\n", "t.tsv:1: unexpected k"),
            ("a|b\tあ\n", "t.tsv:1: | is only for alternatives"),
            ("[final]\nn\tん\n", "t.tsv:1: unknown section [final]"),
        ] {
            let error = to_lua(source, "t.tsv").unwrap_err();
            assert!(error.starts_with(expected), "{source:?}: {error}");
        }
    }

    fn confirmed(text: &str, reading: Option<&str>, output: &str, pending: &str) -> RomajiRule {
        RomajiRule::Confirmed {
            confirmed: config::TextOutput::confirmed(text.into(), reading.map(str::to_owned)),
            output: output.into(),
            pending: Chord::tokens_from_str(pending),
        }
    }

    #[test]
    fn four_and_five_columns_write_confirmed_text() {
        let settings = load(
            "CN\t感\t\\0\t\\0\nCM\t動\tうご\t\\0\tk\nCC\t公\tこう\tえん\t\\0\nCS\t公\tこう\tえん\tS\nxa 感動 \\0 した \\0 # spaces\nxb\t公\t\\0\tえん\ts\n",
        )
        .unwrap();
        assert_eq!(settings.romaji_rule("cn"), Some(&confirmed("感", None, "", "")));
        assert_eq!(settings.romaji_rule("cm"), Some(&confirmed("動", Some("うご"), "", "k")));
        assert_eq!(settings.romaji_rule("cc"), Some(&confirmed("公", Some("こう"), "えん", "")));
        assert_eq!(settings.romaji_rule("cs"), Some(&confirmed("公", Some("こう"), "えん", "s")));
        assert_eq!(settings.romaji_rule("xa"), Some(&confirmed("感動", None, "した", "")));
        assert_eq!(settings.romaji_rule("xb"), Some(&confirmed("公", None, "えん", "s")));
        // Each column goes with the keys item by item; `\0` gives a key no confirmed text.
        let settings = load("ya,yb,yc\t感,動,\\0\t\\0,\\0,か\t\\0,\\0,k\n").unwrap();
        assert_eq!(settings.romaji_rule("ya"), Some(&confirmed("感", None, "", "")));
        assert_eq!(settings.romaji_rule("yb"), Some(&confirmed("動", None, "", "")));
        assert_eq!(settings.romaji_rule("yc"), Some(&RomajiRule::Carry { output: "か".into(), pending: Chord::tokens_from_str("k") }));
    }

    #[test]
    fn confirmed_text_is_the_text_of_insert() {
        let text = |text: &str, reading: Option<&str>| config::TextOutput::confirmed(text.into(), reading.map(str::to_owned));
        // Kanji alone without a reading: `insert("感動")`.
        assert_eq!(text("感動", None), config::TextOutput::from("感動"));
        // With a reading, or with kana and symbols, it stays as written and may join its neighbours.
        for output in [text("公", Some("こう")), text("動き", None), text("ください", None), text("→", None)] {
            assert!(!output.convert && output.split && output.merge, "{output:?}");
        }
    }

    #[test]
    fn columns_left_empty_with_tabs_are_mistakes() {
        let empty = "t.tsv:2: an empty column is written \\0";
        for (line, expected) in [
            ("CN\t感\t\t", empty),
            ("CN\t感\tかん\t\t", empty),
            ("CM\t動\tうご\t\tk", empty),
            ("CC\t公\tこう\tえん\t", empty),
            ("CC\t\t公\tえん\t\\0", empty),
            // An editor took the TABs at the end away.
            ("CC\t公\tこう\tえん", "t.tsv:2: the input to keep is romaji shorter than the key"),
            ("CS\t公\tこう\tえん\tsu", "t.tsv:2: the input to keep is romaji shorter than the key"),
            ("CC\t公\tえん\t\\0\t@fixed", "t.tsv:2: a line with confirmed text takes no options"),
            ("CC\t\\0\tえん\t\\0", "t.tsv:2: empty confirmed text"),
            ("CC,CD\t公\tえん\ts\t\\0\t\\0", "t.tsv:2: a line has at most five columns"),
            ("CC,CD\t公,\\0\tこう\tえ,え\t\\0", "t.tsv:2: a reading without confirmed text"),
            ("CC\t公\tえん|かい\t\\0", "t.tsv:2: | is only for alternatives"),
        ] {
            let error = to_lua(&format!("# table\n{line}\n"), "t.tsv").unwrap_err();
            assert!(error.starts_with(expected), "{line:?}: {error}");
        }
        // `CN<TAB>感<TAB>かん` is a line of three columns, which the loader refuses.
        assert!(load("CN\t感\tかん\n").is_err());
    }

    #[test]
    fn lines_of_two_and_three_columns_may_line_up_with_tabs() {
        let settings = load("ka\t\t\tか\nbb\t\tっ\t\tb # x\nl>d\t\tない\t\t@fixed\nsa\tさ\t\nsi\tし\t\t# y\nCN\t感\n").unwrap();
        assert_eq!(settings.romaji_rule("ka"), Some(&RomajiRule::Output("か".into())));
        assert_eq!(settings.romaji_rule("bb"), Some(&RomajiRule::Carry { output: "っ".into(), pending: Chord::tokens_from_str("b") }));
        assert_eq!(settings.romaji_rule("sa"), Some(&RomajiRule::Output("さ".into())));
        assert_eq!(settings.romaji_rule("cn"), Some(&RomajiRule::Output("感".into())));
        // Five columns have no room for an empty one: TABs there only line them up.
        assert!(load("CS\t\t公\t\tこう\t\tえん\ts\n").is_ok());
        // The end-of-input rules are as they were.
        assert!(final_to_lua("n\tん\t\t\n", "f.tsv").is_ok());
    }

    #[test]
    fn the_romaji_heading_is_optional_and_kept() {
        let source = "# head\n\n[romaji]\n# group\nka\tか\n";
        let document = parse(source, "t.tsv").unwrap();
        assert_eq!(document.lines[2], Line::Heading);
        assert_eq!(document.to_text(), source);
        assert_eq!(load(source).unwrap().romaji_rule("ka"), Some(&RomajiRule::Output("か".into())));
        assert!(parse_final("[romaji]\nn\tん\n", "f.tsv").is_err());
    }

    #[test]
    fn the_end_of_input_rules_are_their_own_file() {
        let mut settings = config::defaults().unwrap();
        let source = "# the end of the input\nn  ん  # trailing\nNMinus\tー\n";
        let lua = config::execute_source(final_to_lua(source, "f.tsv").unwrap().as_bytes(), "f.tsv").unwrap();
        config::apply_final(&mut settings, &config::returned_table(&lua).unwrap(), "f.tsv").unwrap();
        assert_eq!(settings.romaji_rule("n"), Some(&RomajiRule::Final("ん".into())));
        assert_eq!(settings.romaji_rule("n-"), Some(&RomajiRule::Final("ー".into())));
        for (source, expected) in [
            ("n\tん\nN\tん\n", "f.tsv:2: duplicate key"),
            ("n\tん\tk\n", "f.tsv:1: a final.tsv rule takes only"),
            ("[final]\nn\tん\n", "f.tsv:1: a final.tsv has no headings"),
            ("n\ta|b\n", "f.tsv:1:"),
            ("n\n", "f.tsv:1: write a key"),
        ] {
            let error = final_to_lua(source, "f.tsv").unwrap_err();
            assert!(error.starts_with(expected), "{source:?}: {error}");
        }
    }

    #[test]
    fn the_table_has_the_rules_of_the_end_of_the_input_under_final() {
        // Sections may repeat; the lines before the first one are rules as [[romaji]] has them.
        let source = "[romaji]\nka\tか\n[[final]]\n# end\nn  ん  # trailing\n[[romaji]]\nki\tき\n[[ Final ]]\nNMinus\tー\n";
        let settings = load(source).unwrap();
        assert_eq!(settings.romaji_rule("ka"), Some(&RomajiRule::Output("か".into())));
        assert_eq!(settings.romaji_rule("ki"), Some(&RomajiRule::Output("き".into())));
        assert_eq!(settings.romaji_rule("n"), Some(&RomajiRule::Final("ん".into())));
        assert_eq!(settings.romaji_rule("n-"), Some(&RomajiRule::Final("ー".into())));
        let document = parse(source, "t.tsv").unwrap();
        assert!(document.has_final_section());
        assert_eq!(document.to_text(), source.replace("[[ Final ]]", "[[final]]"));
        // A section without rules says there are none; a table without the section says nothing.
        assert!(to_lua("ka\tか\n[[final]]\n", "t.tsv").unwrap().contains("final = {"));
        assert!(!to_lua("ka\tか\n", "t.tsv").unwrap().contains("final = {"));
        assert!(parse_final("[[final]]\nn\tん\n", "f.tsv").unwrap_err().starts_with("f.tsv:1: a final.tsv has no headings"));
    }

    #[test]
    fn the_shipped_table_loads() {
        let settings = load(include_str!("../../examples/romaji.tsv")).unwrap();
        assert!(settings.romaji.len() > 250, "{}", settings.romaji.len());
        assert_eq!(settings.romaji_rule("shi"), Some(&RomajiRule::Output("し".into())));
        assert_eq!(settings.romaji_rule("xtsu"), Some(&RomajiRule::Output("っ".into())));
        assert_eq!(settings.romaji_rule("N"), Some(&RomajiRule::Final("ん".into())));
        assert_eq!(
            settings.romaji_rule("kk"),
            Some(&RomajiRule::Carry { output: "っ".into(), pending: Chord::tokens_from_str("k") })
        );
    }

    #[test]
    fn a_document_keeps_its_lines_and_writes_a_rule_on_one_line() {
        let source = "# head\nsa, si  さ, し  # group\nbb\tっ\tb\nl>d\tない\t@fixed\n";
        let document = parse(source, "t.tsv").unwrap();
        assert_eq!(document.to_text(), source);
        let Line::Rules { cells, rules, .. } = &document.lines[1] else { panic!() };
        assert_eq!(cells.keys, ["sa", "si"]);
        assert_eq!(cells.outputs, ["さ", "し"]);
        assert_eq!(cells.comment, "# group");
        assert_eq!(cells.to_text(), "sa,si\tさ,し\t# group");
        assert_eq!(cells_of("bb っ b @fixed").to_text(), "bb\tっ\tb\t@fixed");
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[1].to_text(), "si\tし");
        let Line::Rules { rules, .. } = &document.lines[2] else { panic!() };
        assert_eq!(rules[0].to_text(), "bb\tっ\tb");
        let Line::Rules { rules, .. } = &document.lines[3] else { panic!() };
        assert_eq!(rules[0].to_text(), "l>d\tない\t@fixed");
        // What the tool writes reads back as the same rule.
        for rule in [
            Rule { key: "ka".into(), confirmed: None, output: vec!["# ( ) | , \\ x".into()], pending: None, options: vec![] },
            Rule { key: "ka".into(), confirmed: None, output: vec!["a".into(), "b".into()], pending: None, options: vec![] },
            Rule { key: "cn".into(), confirmed: Some(Confirmed { text: "感".into(), reading: None }), output: vec![String::new()], pending: None, options: vec![] },
            Rule { key: "cs".into(), confirmed: Some(Confirmed { text: "公".into(), reading: Some("こう".into()) }), output: vec!["えん".into()], pending: Some("s".into()), options: vec![] },
        ] {
            let again = parse(&rule.to_text(), "t.tsv").unwrap();
            let Line::Rules { rules, .. } = &again.lines[0] else { panic!() };
            assert_eq!(rules, &vec![rule]);
        }
    }

    #[test]
    fn symbols_sections_and_escaping() {
        let source = "# c\n[symbols]\n[[candidates]]\n＃\t#\n￥\t＼\t\\\n[[autocursor]]\n（c）\t{C}\n[[pairs]]\n（\t）\n";
        let lua = symbols_to_lua(source, "s.tsv").unwrap();
        let lua = config::execute_source(lua.as_bytes(), "s.tsv").unwrap();
        let table = config::returned_table(&lua).unwrap();
        let (symbols, autocursor, pairs) = config::parse_symbol_groups(&table, "s.tsv").unwrap();
        assert_eq!(symbols, vec![vec!["＃".to_owned(), "#".into()], vec!["￥".to_owned(), "＼".into(), "\\".into()]]);
        assert_eq!(autocursor.len(), 2);
        assert_eq!((autocursor[0].text.as_str(), autocursor[0].chars_after), ("（）", 1));
        assert_eq!((autocursor[1].text.as_str(), autocursor[1].chars_after), ("{}", 1));
        assert_eq!(pairs, vec![vec!["（".to_owned(), "）".into()]]);
        assert_eq!(parse_symbols(source, "s.tsv").unwrap().to_text(), source);
        assert!(symbols_to_lua("！\n", "s.tsv").is_ok()); // the group size is checked by the loader
        assert!(symbols_to_lua("[[unknown]]\n", "s.tsv").unwrap_err().starts_with("s.tsv:1:"));
        assert!(symbols_to_lua("[romaji]\n", "s.tsv").unwrap_err().contains("unknown section"));
    }

    #[test]
    fn key_names() {
        for (text, expected) in [
            ("ka", "KA"),
            ("KA", "KA"),
            ("Exclam", "Exclam"),
            ("nQuote", "NQuote"),
            ("F12", "F12"),
            ("F1N2", "F1N2"),
            ("f1", "FN1"),
            ("l>d", "L>D"),
            ("Shift>Left", "Shift>Left"),
            ("a+b", "A+B"),
            ("Ctrl>KCtrl>S", "Ctrl>KCtrl>S"),
            ("Space>fs", "Space>FS"),
        ] {
            assert_eq!(normalize_key(text), expected, "{text}");
        }
    }
}
