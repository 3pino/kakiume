//! `romaji.tsv` (the character table), `final.tsv` (the rules for the end of the input) and
//! `symbols.tsv` (the symbol and bracket groups) as text; see docs/romaji.md.
//!
//! A `romaji.tsv` is read into a [`Document`]: its lines as written (blank, comment, section, rule
//! line) with the rules each line stands for. A line may stand for several rules (`s(a, i, u, e, o)`),
//! which is what the tool shows expanded. The loader turns a document into the Lua source of the table
//! `config::apply_romaji` reads, so the rules go through one set of checks.
use std::collections::HashSet;
use std::fmt::Write as _;

const MAX_BYTES: usize = 1024 * 1024;
// Rules one line can expand to (`s(a,i,u,e,o)` is 5).
const MAX_EXPANSION: usize = 1000;

/// One rule: the keys, what they produce, and the input to keep after producing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The keys as written (`ka`, `Exclam`, `l>d`).
    pub key: String,
    /// The output; several are alternative readings (`a|b`).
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
    /// A rule line as written (with any trailing comment) and the rules it stands for.
    Rules { text: String, rules: Vec<Rule> },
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
                Line::Comment(text) | Line::Rules { text, .. } => out.push_str(text),
                Line::Heading => out.push_str("[romaji]"),
            }
            out.push('\n');
        }
        out
    }

    /// The Lua source of the table `config::apply_romaji` reads (a `final.tsv` gives only `final`).
    pub(crate) fn to_lua(&self) -> Result<String, String> {
        let mut romaji = Vec::new();
        let mut finals = Vec::new();
        for line in &self.lines {
            let Line::Rules { rules, .. } = line else { continue };
            for rule in rules {
                let key = normalize_key(&rule.key);
                match self.kind {
                    Kind::Romaji => romaji.push((key, rule_value(rule)?)),
                    Kind::Final => finals.push((key, lua_string(&rule.output[0]))),
                }
            }
        }
        let mut out = String::from("return {\n");
        let mut write_rules = |name: &str, rules: &[(String, String)]| {
            let _ = writeln!(out, "  {name} = {{");
            for (key, value) in rules {
                let _ = writeln!(out, "    [{}] = {value},", lua_string(key));
            }
            out.push_str("  },\n");
        };
        write_rules("romaji", &romaji);
        if !finals.is_empty() {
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
pub fn parse_final(source: &str, name: &str) -> Result<Document, String> {
    parse_as(source, name, Kind::Final)
}

fn parse_as(source: &str, name: &str, kind: Kind) -> Result<Document, String> {
    if source.len() > MAX_BYTES {
        return Err(format!("{name}: file exceeds 1 MiB"));
    }
    let mut document = Document { kind, lines: Vec::new() };
    let mut keys = HashSet::new();
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let text = raw.trim();
        let at = |message: String| format!("{name}:{}: {message}", index + 1);
        if text.is_empty() {
            document.lines.push(Line::Blank);
        } else if text.starts_with('#') {
            document.lines.push(Line::Comment(text.to_owned()));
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
                (_, "final") => "[final] is in final.tsv (settings.lua: final = \"final.tsv\")".into(),
                (_, "symbols" | "brackets") => {
                    "[symbols] and [brackets] are in symbols.tsv (settings.lua: symbols = \"symbols.tsv\")".into()
                }
                _ => "a romaji.tsv has only the [romaji] heading: title a group of rules with a # line".into(),
            }));
        } else {
            let rules = rules_of_line(text, kind).map_err(&at)?;
            for rule in &rules {
                if kind == Kind::Romaji {
                    rule_value(rule).map_err(&at)?;
                }
                let normalized = normalize_key(&rule.key);
                if !keys.insert(normalized) {
                    return Err(at(format!("duplicate key: {}", rule.key)));
                }
            }
            document.lines.push(Line::Rules { text: text.to_owned(), rules });
        }
    }
    Ok(document)
}

/// Converts the text of a `romaji.tsv` into Lua source.
pub(crate) fn to_lua(source: &str, name: &str) -> Result<String, String> {
    parse(source, name)?.to_lua().map_err(|error| format!("{name}: {error}"))
}

/// Converts the text of a `final.tsv` into Lua source (`return {romaji = {}, final = {...}}`).
pub(crate) fn final_to_lua(source: &str, name: &str) -> Result<String, String> {
    parse_final(source, name)?.to_lua().map_err(|error| format!("{name}: {error}"))
}

fn rules_of_line(line: &str, kind: Kind) -> Result<Vec<Rule>, String> {
    let fields = split_fields(line);
    let is_final = kind == Kind::Final;
    if fields.len() < 2 {
        return Err("write a key and its output on a line, separated by a TAB or spaces".into());
    }
    if is_final && fields.len() > 2 {
        return Err("a final.tsv rule takes only a key and its output".into());
    }
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut parsed = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        // Only the output of a [romaji] rule may list alternatives (a|b).
        parsed.push(parse_field(field, &mut groups, index == 1 && !is_final)?);
    }
    // After the output: the input to keep, then the options (@...).
    for (index, field) in fields.iter().enumerate().skip(2) {
        if index > 2 && !field.starts_with('@') {
            return Err(format!(
                "unexpected {field}: after the output come the input to keep, then options that start with @"
            ));
        }
    }
    let count = groups.first().map_or(1, Vec::len);
    if let Some(group) = groups.iter().find(|group| group.len() != count) {
        return Err(format!(
            "the groups on a line need the same number of items: {count} and {}",
            group.len()
        ));
    }
    if count > MAX_EXPANSION {
        return Err(format!("a line expands to {count} rules (at most {MAX_EXPANSION})"));
    }
    let mut rules = Vec::new();
    for item in 0..count {
        let mut rendered = Vec::new();
        for pieces in &parsed {
            rendered.push(render(pieces, item, &groups)?);
        }
        let single = |segments: &Vec<String>| -> Result<String, String> {
            match segments.as_slice() {
                [one] => Ok(one.clone()),
                _ => Err("only the output can contain |".into()),
            }
        };
        let key = single(&rendered[0])?;
        if key.is_empty() {
            return Err("empty key".into());
        }
        let mut pending = None;
        let mut options = Vec::new();
        for (index, segments) in rendered.iter().enumerate().skip(2) {
            let text = single(segments)?;
            match text.strip_prefix('@') {
                Some(option) if !option.is_empty() => options.push(option.to_owned()),
                Some(_) => return Err("empty option after @".into()),
                None if index == 2 => pending = Some(text),
                None => unreachable!("checked above"),
            }
        }
        rules.push(Rule { key, output: rendered[1].clone(), pending, options });
    }
    Ok(rules)
}

// The Lua value of one [romaji] rule: a plain output, `{output, kept}`, `{text = ...}` or `{alternatives = ...}`.
fn rule_value(rule: &Rule) -> Result<String, String> {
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
        return Ok(format!("{{{text}, {}}}", lua_string(pending)));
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

// Splits a line into fields at whitespace, except inside ( ) (`s(a, i, u)` is one field). A field that
// starts with `#` begins a comment that runs to the end of the line.
fn split_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut depth = 0usize;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                field.push(c);
                field.extend(chars.next());
            }
            '(' => {
                depth += 1;
                field.push(c);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                field.push(c);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !field.is_empty() {
                    fields.push(std::mem::take(&mut field));
                }
            }
            '#' if depth == 0 && field.is_empty() => break,
            c => field.push(c),
        }
    }
    if !field.is_empty() {
        fields.push(field);
    }
    fields
}

enum Piece {
    Text(String),
    // The group's index in the line's list of groups.
    Group(usize),
    // `|` in an output: the next alternative.
    Bar,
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

fn parse_field(
    field: &str,
    groups: &mut Vec<Vec<String>>,
    allow_bar: bool,
) -> Result<Vec<Piece>, String> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = field.chars().peekable();
    macro_rules! flush {
        () => {
            if !text.is_empty() {
                pieces.push(Piece::Text(std::mem::take(&mut text)));
            }
        };
    }
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.push(escaped(chars.next())?),
            '(' => {
                flush!();
                let mut items = vec![String::new()];
                loop {
                    match chars.next() {
                        Some(')') => break,
                        Some(',') => items.push(String::new()),
                        Some('(') => return Err("groups cannot be nested".into()),
                        Some('\\') => items.last_mut().unwrap().push(escaped(chars.next())?),
                        // Spaces between the items (`(a, i, u)`) are only for reading.
                        Some(c) if c.is_whitespace() => {}
                        Some(c) => items.last_mut().unwrap().push(c),
                        None => return Err("missing ) in a group".into()),
                    }
                }
                groups.push(items);
                pieces.push(Piece::Group(groups.len() - 1));
            }
            ')' => return Err("unmatched ) (write \\) for the character)".into()),
            '|' if allow_bar => {
                flush!();
                pieces.push(Piece::Bar);
            }
            '|' => return Err("| is only for alternatives in the output (write \\| for the character)".into()),
            c => text.push(c),
        }
    }
    flush!();
    Ok(pieces)
}

// One expanded item of a field: its text, split at `|` into the alternatives.
fn render(pieces: &[Piece], item: usize, groups: &[Vec<String>]) -> Result<Vec<String>, String> {
    let mut segments = vec![String::new()];
    for piece in pieces {
        match piece {
            Piece::Text(text) => segments.last_mut().unwrap().push_str(text),
            Piece::Group(index) => segments.last_mut().unwrap().push_str(&groups[*index][item]),
            Piece::Bar => segments.push(String::new()),
        }
    }
    Ok(segments)
}

// The text of a field that writes `text` literally.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for (index, c) in text.chars().enumerate() {
        match c {
            '\\' | '(' | ')' | '|' => {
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
    fn single(token: &str) -> String {
        let mut chars = token.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_lowercase() => c.to_ascii_uppercase().to_string(),
            (Some(c), None) if c.is_ascii_digit() => format!("N{c}"),
            _ => token.to_owned(),
        }
    }
    if text.contains(['+', '>']) {
        let mut out = String::new();
        let mut token = String::new();
        for c in text.chars() {
            if c == '+' || c == '>' {
                out.push_str(&single(&token));
                token.clear();
                out.push(c);
            } else {
                token.push(c);
            }
        }
        out.push_str(&single(&token));
        return out;
    }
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

/// Converts the text of a `symbols.tsv` into the Lua source that `config` reads: `[symbols]` lines are
/// groups of symbols that replace each other, `[brackets]` lines groups of `open,close` pairs.
pub(crate) fn symbols_to_lua(source: &str, name: &str) -> Result<String, String> {
    if source.len() > MAX_BYTES {
        return Err(format!("{name}: file exceeds 1 MiB"));
    }
    let mut symbols: Vec<String> = Vec::new();
    let mut brackets: Vec<String> = Vec::new();
    let mut in_brackets = false;
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let at = |message: String| format!("{name}:{}: {message}", index + 1);
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(title) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            in_brackets = match title.trim().to_ascii_lowercase().as_str() {
                "symbols" => false,
                "brackets" => true,
                other => return Err(at(format!("unknown section [{other}]; use [symbols] or [brackets]"))),
            };
            continue;
        }
        let mut fields = Vec::new();
        for field in line.split_whitespace() {
            if field.starts_with('#') {
                break;
            }
            fields.push(field);
        }
        if in_brackets {
            let mut group = Vec::new();
            for field in fields {
                let pair = plain(field, Some(',')).map_err(&at)?;
                let [open, close] = pair.as_slice() else {
                    return Err(at(format!("a bracket pair is written open,close: {field}")));
                };
                group.push(list([lua_string(open), lua_string(close)].into_iter()));
            }
            brackets.push(list(group.into_iter()));
        } else {
            let mut group = Vec::new();
            for field in fields {
                group.push(lua_string(&plain(field, None).map_err(&at)?[0]));
            }
            symbols.push(list(group.into_iter()));
        }
    }
    // A file with only one of the two sections is fine.
    let mut out = String::from("return {");
    if !symbols.is_empty() {
        let _ = write!(out, "symbols = {},", list(symbols.into_iter()));
    }
    if !brackets.is_empty() {
        let _ = write!(out, "brackets = {},", list(brackets.into_iter()));
    }
    out.push('}');
    Ok(out)
}

// A field of symbols.tsv: escapes only (no groups), optionally split at a separator.
fn plain(field: &str, separator: Option<char>) -> Result<Vec<String>, String> {
    let mut items = vec![String::new()];
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => items.last_mut().unwrap().push(escaped(chars.next())?),
            c if Some(c) == separator => items.push(String::new()),
            c => items.last_mut().unwrap().push(c),
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{self, RomajiRule};

    fn load(source: &str) -> Result<crate::config::Settings, String> {
        let mut settings = config::defaults()?;
        let lua = config::execute_source(to_lua(source, "t.tsv")?.as_bytes(), "t.tsv")?;
        config::apply_romaji(&mut settings, &config::returned_table(&lua)?, "t.tsv")?;
        Ok(settings)
    }

    #[test]
    fn groups_expand_in_step() {
        let settings = load(
            "s(a, i, u, e, o)\t(さ, し, す, せ, そ)\n(k,t)(k,t)\tっ\t(k,t)\n1\t1\nnMinus\tん\t-\n",
        )
        .unwrap();
        // Each group steps on its own: the 2nd item of every group goes together.
        assert_eq!(settings.romaji.get("kt"), None);
        assert_eq!(settings.romaji["sa"], RomajiRule::Output("さ".into()));
        assert_eq!(settings.romaji["so"], RomajiRule::Output("そ".into()));
        assert_eq!(
            settings.romaji["kk"],
            RomajiRule::Carry { output: "っ".into(), pending: "k".into() }
        );
        assert_eq!(settings.romaji["tt"], RomajiRule::Carry { output: "っ".into(), pending: "t".into() });
        assert_eq!(settings.romaji["1"], RomajiRule::Output("1".into()));
        assert_eq!(settings.romaji["n-"], RomajiRule::Carry { output: "ん".into(), pending: "-".into() });
    }

    #[test]
    fn spaces_separate_fields_like_tabs_and_comments_are_skipped() {
        let settings = load("# comment\n\n  ka   か  # trailing\n").unwrap();
        assert_eq!(settings.romaji["ka"], RomajiRule::Output("か".into()));
        // A # that is the output itself is written \#.
        let settings = load("ka\t\\#\n").unwrap();
        assert_eq!(settings.romaji["ka"], RomajiRule::Output("#".into()));
    }

    #[test]
    fn text_rules_and_alternatives() {
        let settings = load(
            "l>d\tない\t@fixed\nl>k\t感じ\t@reading=かんじ\nzz\tない\t@convert=false @restruct\nl>r\tかえりたい|かえたい\nzx\t漢字\t@reading=かんじ\n",
        )
        .unwrap();
        assert_eq!(settings.chords.len(), 3); // zz and zx are key sequences, the others are combinations.
        assert!(matches!(settings.romaji["zz"], RomajiRule::Text(ref t) if !t.convert && t.merge));
    }

    #[test]
    fn mistakes_name_the_line() {
        for (source, expected) in [
            ("ka\tか\nka\tこ\n", "t.tsv:2: duplicate key: ka"),
            ("(a,i)\t(あ,い,う)\n", "t.tsv:1: the groups on a line need the same number"),
            ("ka\n", "t.tsv:1: write a key"),
            ("[kana]\n", "t.tsv:1: a romaji.tsv has only the [romaji] heading"),
            ("[romaji]\nka\tか\n[romaji]\n", "t.tsv:3: [romaji] is written once"),
            ("[final]\n", "t.tsv:1: [final] is in final.tsv"),
            ("(k,t)\\1\tっ\tk\n", "t.tsv:1: unknown escape \\1"),
            ("[symbols]\n", "t.tsv:1: [symbols] and [brackets] are in symbols.tsv"),
            ("ka\tか\t@color=red\n", "t.tsv:1: unknown option @color"),
            ("ka\tか|き\t@fixed\n", "t.tsv:1: an output with alternatives"),
            ("ka\tか\tk\tx\n", "t.tsv:1: unexpected x"),
            ("ka\tか\t@fixed k\n", "t.tsv:1: unexpected k"),
            ("a\t(あ\n", "t.tsv:1: missing )"),
            ("a|b\tあ\n", "t.tsv:1: | is only for alternatives"),
            ("[final]\nn\tん\n", "t.tsv:1: [final] is in final.tsv"),
        ] {
            let error = to_lua(source, "t.tsv").unwrap_err();
            assert!(error.starts_with(expected), "{source:?}: {error}");
        }
    }

    #[test]
    fn the_romaji_heading_is_optional_and_kept() {
        let source = "# head\n\n[romaji]\n# group\nka\tか\n";
        let document = parse(source, "t.tsv").unwrap();
        assert_eq!(document.lines[2], Line::Heading);
        assert_eq!(document.to_text(), source);
        assert_eq!(load(source).unwrap().romaji["ka"], RomajiRule::Output("か".into()));
        assert!(parse_final("[romaji]\nn\tん\n", "f.tsv").is_err());
    }

    #[test]
    fn the_end_of_input_rules_are_their_own_file() {
        let mut settings = config::defaults().unwrap();
        let source = "# the end of the input\nn  ん  # trailing\nNMinus\tー\n";
        let lua = config::execute_source(final_to_lua(source, "f.tsv").unwrap().as_bytes(), "f.tsv").unwrap();
        config::apply_final(&mut settings, &config::returned_table(&lua).unwrap(), "f.tsv").unwrap();
        assert_eq!(settings.romaji["n"], RomajiRule::Final("ん".into()));
        assert_eq!(settings.romaji["n-"], RomajiRule::Final("ー".into()));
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
    fn the_shipped_table_loads() {
        let settings = load(include_str!("../../examples/romaji.tsv")).unwrap();
        assert!(settings.romaji.len() > 250, "{}", settings.romaji.len());
        assert_eq!(settings.romaji["shi"], RomajiRule::Output("し".into()));
        assert_eq!(settings.romaji["xtsu"], RomajiRule::Output("っ".into()));
        assert!(!settings.romaji.contains_key("N"));
        assert_eq!(
            settings.romaji["kk"],
            RomajiRule::Carry { output: "っ".into(), pending: "k".into() }
        );
    }

    #[test]
    fn a_document_keeps_its_lines_and_writes_a_rule_on_one_line() {
        let source = "# head\ns(a, i) (さ, し)  # group\nbb\tっ\tb\nl>d\tない\t@fixed\n";
        let document = parse(source, "t.tsv").unwrap();
        assert_eq!(document.to_text(), source);
        let Line::Rules { rules, .. } = &document.lines[1] else { panic!() };
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[1].to_text(), "si\tし");
        let Line::Rules { rules, .. } = &document.lines[2] else { panic!() };
        assert_eq!(rules[0].to_text(), "bb\tっ\tb");
        let Line::Rules { rules, .. } = &document.lines[3] else { panic!() };
        assert_eq!(rules[0].to_text(), "l>d\tない\t@fixed");
        // What the tool writes reads back as the same rule.
        for rule in [
            Rule { key: "ka".into(), output: vec!["# ( ) | \\ x".into()], pending: None, options: vec![] },
            Rule { key: "ka".into(), output: vec!["a".into(), "b".into()], pending: None, options: vec![] },
        ] {
            let again = parse(&rule.to_text(), "t.tsv").unwrap();
            let Line::Rules { rules, .. } = &again.lines[0] else { panic!() };
            assert_eq!(rules, &vec![rule]);
        }
    }

    #[test]
    fn symbols_and_brackets() {
        let lua = symbols_to_lua(
            "# c\n！ ‼ ❗   # trailing\n[brackets]\n（,） ｟,｠\n\\(,\\) （,）\n",
            "s.tsv",
        )
        .unwrap();
        let lua = config::execute_source(lua.as_bytes(), "s.tsv").unwrap();
        let table = config::returned_table(&lua).unwrap();
        let (symbols, brackets) = config::parse_symbol_groups(&table, "s.tsv").unwrap();
        assert_eq!(symbols, vec![vec!["！".to_owned(), "‼".into(), "❗".into()]]);
        assert_eq!(brackets[0][0], ("（".to_owned(), "）".to_owned()));
        assert_eq!(brackets[1][0], ("(".to_owned(), ")".to_owned()));
        assert!(symbols_to_lua("！\n", "s.tsv").is_ok()); // the group size is checked by the loader
        assert!(symbols_to_lua("[brackets]\n「」\n", "s.tsv").unwrap_err().starts_with("s.tsv:2:"));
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
        ] {
            assert_eq!(normalize_key(text), expected, "{text}");
        }
    }
}
