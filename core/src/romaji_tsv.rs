//! `romaji.tsv`: the character table as plain text (see docs/romaji.md).
//!
//! The text is converted into the Lua source of the table `romaji.lua` returns
//! (`{romaji = {...}, final = {...}, symbols = {...}, brackets = {...}}`), so both formats share one
//! loader and one set of checks; this module only reads the notation and reports the line of a mistake.
use std::collections::HashSet;
use std::fmt::Write as _;

const MAX_BYTES: usize = 1024 * 1024;
// Rules one line can expand to (`s(a,i,u,e,o)` is 5).
const MAX_EXPANSION: usize = 1000;

/// Converts the text of a `romaji.tsv` into Lua source (`return {...}`).
pub(crate) fn to_lua(source: &str, name: &str) -> Result<String, String> {
    if source.len() > MAX_BYTES {
        return Err(format!("{name}: file exceeds 1 MiB"));
    }
    let mut table = Table::default();
    let mut section = Section::Romaji;
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |message: String| format!("{name}:{}: {message}", index + 1);
        if let Some(title) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            section = match title.trim().to_ascii_lowercase().as_str() {
                "romaji" => Section::Romaji,
                "final" => Section::Final,
                "symbols" => Section::Symbols,
                "brackets" => Section::Brackets,
                other => {
                    return Err(at(format!(
                        "unknown section [{other}]; use [romaji], [final], [symbols] or [brackets]"
                    )))
                }
            };
            continue;
        }
        table.add_line(section, line).map_err(at)?;
    }
    Ok(table.into_lua())
}

#[derive(Clone, Copy)]
enum Section {
    Romaji,
    Final,
    Symbols,
    Brackets,
}

#[derive(Default)]
struct Table {
    romaji: Vec<(String, String)>,
    finals: Vec<(String, String)>,
    romaji_keys: HashSet<String>,
    final_keys: HashSet<String>,
    symbols: Vec<Vec<String>>,
    brackets: Vec<Vec<(String, String)>>,
}

impl Table {
    fn add_line(&mut self, section: Section, line: &str) -> Result<(), String> {
        let fields: Vec<&str> = line.split_whitespace().collect();
        match section {
            Section::Romaji | Section::Final => self.add_rules(section, &fields),
            Section::Symbols => {
                if fields.len() < 2 {
                    return Err("a symbols group needs at least 2 symbols on its line".into());
                }
                let mut group = Vec::new();
                for field in fields {
                    group.push(plain(field, None)?.remove(0));
                }
                self.symbols.push(group);
                Ok(())
            }
            Section::Brackets => {
                let mut group = Vec::new();
                for field in fields {
                    let mut pair = plain(field, Some(','))?;
                    if pair.len() != 2 {
                        return Err(format!("a bracket pair is written open,close: {field}"));
                    }
                    let close = pair.remove(1);
                    group.push((pair.remove(0), close));
                }
                self.brackets.push(group);
                Ok(())
            }
        }
    }

    fn add_rules(&mut self, section: Section, fields: &[&str]) -> Result<(), String> {
        let is_final = matches!(section, Section::Final);
        if fields.len() < 2 {
            return Err("write a key and its output on a line, separated by a TAB or spaces".into());
        }
        if is_final && fields.len() > 2 {
            return Err("[final] takes only a key and its output".into());
        }
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut parsed = Vec::new();
        for (index, field) in fields.iter().enumerate() {
            // Only the output of a [romaji] rule may list alternatives (a|b).
            parsed.push(parse_field(field, &mut groups, index == 1 && !is_final)?);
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
        for item in 0..count {
            let mut rendered = Vec::new();
            for pieces in &parsed {
                rendered.push(render(pieces, item, &groups)?);
            }
            let [key] = rendered[0].as_slice() else {
                return Err("a key cannot contain |".into());
            };
            if key.is_empty() {
                return Err("empty key".into());
            }
            let key = normalize_key(key);
            let seen = if is_final { &mut self.final_keys } else { &mut self.romaji_keys };
            if !seen.insert(key.clone()) {
                return Err(format!("duplicate key: {key}"));
            }
            let value = if is_final {
                lua_string(&rendered[1][0])
            } else {
                rule_value(&rendered[1], &rendered[2..])?
            };
            if is_final { &mut self.finals } else { &mut self.romaji }.push((key, value));
        }
        Ok(())
    }

    fn into_lua(self) -> String {
        let mut out = String::from("return {\n");
        let mut write_rules = |name: &str, rules: &[(String, String)]| {
            let _ = writeln!(out, "  {name} = {{");
            for (key, value) in rules {
                let _ = writeln!(out, "    [{}] = {value},", lua_string(key));
            }
            out.push_str("  },\n");
        };
        write_rules("romaji", &self.romaji);
        if !self.finals.is_empty() {
            write_rules("final", &self.finals);
        }
        if !self.symbols.is_empty() {
            let groups: Vec<String> = self
                .symbols
                .iter()
                .map(|group| list(group.iter().map(|symbol| lua_string(symbol))))
                .collect();
            let _ = writeln!(out, "  symbols = {},", list(groups.into_iter()));
        }
        if !self.brackets.is_empty() {
            let groups: Vec<String> = self
                .brackets
                .iter()
                .map(|group| {
                    list(group.iter().map(|(open, close)| {
                        list([lua_string(open), lua_string(close)].into_iter())
                    }))
                })
                .collect();
            let _ = writeln!(out, "  brackets = {},", list(groups.into_iter()));
        }
        out.push_str("}\n");
        out
    }
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("{{{}}}", items.collect::<Vec<_>>().join(", "))
}

// The Lua value of one [romaji] rule: a plain output, `{output, carried}`, `{text = ...}` or `{alternatives = ...}`.
fn rule_value(output: &[String], options: &[Vec<String>]) -> Result<String, String> {
    let mut carry = None;
    let mut fields: Vec<(&str, String)> = Vec::new();
    let mut convert = None;
    for segments in options {
        let [option] = segments.as_slice() else {
            return Err("an option cannot contain |".into());
        };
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
            "carry" => carry = Some(value.filter(|v| !v.is_empty()).ok_or("carry needs the input to keep: carry=k")?),
            "fixed" => {
                if value.is_some() {
                    return Err("fixed takes no value".into());
                }
                if convert.is_some() {
                    return Err("use only one of fixed and convert".into());
                }
                convert = Some("false");
            }
            "convert" => {
                if convert.is_some() {
                    return Err("use only one of fixed and convert".into());
                }
                convert = Some(flag(name)?);
            }
            "reading" => {
                let reading = value.filter(|v| !v.is_empty()).ok_or("reading needs a value: reading=かんじ")?;
                fields.push(("reading", lua_string(reading)));
            }
            "restruct" | "split" | "merge" => {
                let key = ["restruct", "split", "merge"].into_iter().find(|key| *key == name).unwrap();
                fields.push((key, flag(name)?.to_owned()));
            }
            other => {
                return Err(format!(
                    "unknown option {other:?}; use carry=, fixed, convert, reading=, restruct, split or merge"
                ))
            }
        }
    }
    let has_options = carry.is_some() || convert.is_some() || !fields.is_empty();
    if output.len() > 1 {
        if has_options {
            return Err("an output with alternatives (a|b) takes no options".into());
        }
        let items: Vec<String> = output.iter().map(|text| lua_string(text)).collect();
        return Ok(format!("{{alternatives = {}}}", list(items.into_iter())));
    }
    let text = lua_string(&output[0]);
    if let Some(pending) = carry {
        if convert.is_some() || !fields.is_empty() {
            return Err("carry cannot be combined with the other options".into());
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

// ---- notation of one field ----

enum Piece {
    Text(String),
    // The group's index in the line's list of groups.
    Group(usize),
    // `\1`: the item of the first group that this rule uses.
    Reference(usize),
    // `|` in an output: the next alternative.
    Bar,
}

fn escaped(next: Option<char>) -> Result<char, String> {
    Ok(match next {
        Some(c @ ('\\' | '(' | ')' | ',' | '|' | '#')) => c,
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
            '\\' => match chars.peek().copied() {
                Some(digit @ '1'..='9') => {
                    chars.next();
                    flush!();
                    pieces.push(Piece::Reference(digit as usize - '0' as usize));
                }
                _ => text.push(escaped(chars.next())?),
            },
            '(' => {
                flush!();
                let mut items = vec![String::new()];
                loop {
                    match chars.next() {
                        Some(')') => break,
                        Some(',') => items.push(String::new()),
                        Some('(') => return Err("groups cannot be nested".into()),
                        Some('\\') => items.last_mut().unwrap().push(escaped(chars.next())?),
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
            Piece::Reference(number) => {
                let group = groups
                    .get(number - 1)
                    .ok_or_else(|| format!("\\{number} refers to a group that the line does not have"))?;
                segments.last_mut().unwrap().push_str(&group[item]);
            }
            Piece::Bar => segments.push(String::new()),
        }
    }
    Ok(segments)
}

// A field of [symbols] / [brackets]: escapes only (no groups), optionally split at a separator.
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

// Key names are the ones of romaji.lua (`KA`, `Exclam`, `F12`, `L>D`); a lowercase letter or a digit
// outside a name is a key of its own: `ka` is `KA`, `1` is `N1`.
fn normalize_key(text: &str) -> String {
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
    fn groups_expand_in_step_and_references_repeat_an_item() {
        let settings = load(
            "s(a,i,u,e,o)\t(さ,し,す,せ,そ)\n(k,t)\\1\tっ\tcarry=\\1\n1\t1\nnMinus\tん\tcarry=-\n",
        )
        .unwrap();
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
        let settings = load("# comment\n\n  ka   か  \n[final]\nn ん\n").unwrap();
        assert_eq!(settings.romaji["ka"], RomajiRule::Output("か".into()));
        assert_eq!(settings.romaji["n"], RomajiRule::Final("ん".into()));
    }

    #[test]
    fn symbols_and_brackets() {
        let settings = load("[symbols]\n！ ‼ ❗\n[brackets]\n（,） ｟,｠\n\\(,\\) （,）\n").unwrap();
        assert_eq!(settings.symbols, vec![vec!["！".to_owned(), "‼".into(), "❗".into()]]);
        assert_eq!(settings.brackets[0][0], ("（".to_owned(), "）".to_owned()));
        assert_eq!(settings.brackets[1][0], ("(".to_owned(), ")".to_owned()));
    }

    #[test]
    fn text_rules_and_alternatives() {
        let settings = load(
            "l>d\tない\tfixed\nl>k\t感じ\treading=かんじ\nzz\tない\tconvert=false restruct\nl>r\tかえりたい|かえたい\n",
        )
        .unwrap();
        assert_eq!(settings.chords.len(), 3); // zz is a key sequence, the others are combinations.
        assert!(matches!(settings.romaji["zz"], RomajiRule::Text(ref t) if !t.convert && t.merge));
    }

    #[test]
    fn mistakes_name_the_line() {
        for (source, expected) in [
            ("ka\tか\nka\tこ\n", "t.tsv:2: duplicate key: KA"),
            ("(a,i)\t(あ,い,う)\n", "t.tsv:1: the groups on a line need the same number"),
            ("ka\n", "t.tsv:1: write a key"),
            ("[kana]\n", "t.tsv:1: unknown section"),
            ("ka\tか\tcolor=red\n", "t.tsv:1: unknown option"),
            ("ka\tか|き\tfixed\n", "t.tsv:1: an output with alternatives"),
            ("a\t\\2\n", "t.tsv:1: \\2 refers to a group"),
            ("a\t(あ\n", "t.tsv:1: missing )"),
            ("a|b\tあ\n", "t.tsv:1: | is only for alternatives"),
            ("[final]\nn\tん\tfixed\n", "t.tsv:2: [final] takes only"),
        ] {
            let error = to_lua(source, "t.tsv").unwrap_err();
            assert!(error.starts_with(expected), "{source:?}: {error}");
        }
    }

    #[test]
    fn the_shipped_table_loads() {
        let settings = load(include_str!("../../examples/romaji.tsv")).unwrap();
        assert_eq!(settings.romaji.len(), 270);
        assert_eq!(settings.romaji["shi"], RomajiRule::Output("し".into()));
        assert_eq!(settings.romaji["xtsu"], RomajiRule::Output("っ".into()));
        assert_eq!(settings.romaji["n"], RomajiRule::Final("ん".into()));
        assert_eq!(settings.symbols.len(), 12);
        assert_eq!(settings.brackets.len(), 2);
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
