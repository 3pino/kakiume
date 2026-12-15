//! `bindings.tsv`: which key runs which command, one assignment per line:
//! `context<TAB>keys<TAB>command` (docs/keyevent.md).
use crate::config::{self, Chord, Command, Context};
use std::collections::HashMap;

pub(crate) type Bindings = HashMap<(Chord, Context), Command>;

/// Reads the text of a `bindings.tsv`. Blank lines and lines starting with `#` are skipped; the
/// columns are separated by TAB (or spaces: key and command names have none), and a fourth column
/// that starts with `#` is a comment.
pub(crate) fn parse(source: &str, name: &str) -> Result<Bindings, String> {
    let mut out = Bindings::new();
    for (index, line) in source.lines().enumerate() {
        let line = line.strip_prefix('\u{feff}').unwrap_or(line).trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |message: String| format!("{name}:{}: {message}", index + 1);
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 3 || fields.len() > 3 && !fields[3].starts_with('#') {
            return Err(at(format!(
                "expected `context<TAB>keys<TAB>command`, got {line:?}"
            )));
        }
        let context = match fields[0] {
            "input" => Context::Input,
            "conversion" => Context::Conversion,
            "imeoff" => Context::ImeOff,
            other => {
                return Err(at(format!(
                    "unknown context {other:?} (input, conversion or imeoff)"
                )))
            }
        };
        let command = Command::parse(fields[2]).map_err(&at)?;
        let chord = config::parse_chord(fields[1]).map_err(&at)?;
        if out.insert((chord, context), command).is_some() {
            return Err(at(format!("duplicate binding: {} {}", fields[0], fields[1])));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_three_columns() {
        let table = parse(
            "# comment\n\ninput\tSpace\tconvert\nconversion\tShift>Left\tsegment_shorter\t# note\nimeoff Henkan ime_on\n",
            "t",
        )
        .unwrap();
        assert_eq!(table.len(), 3);
        let chord = config::parse_chord("Shift>Left").unwrap();
        assert_eq!(table[&(chord, Context::Conversion)], Command::SegmentShorter);
    }

    #[test]
    fn rejects_bad_lines_with_the_line_number() {
        for (source, part) in [
            ("input\tSpace\n", "t:1:"),
            ("\ninput\tSpace\tconvert\textra\n", "t:2:"),
            ("typing\tSpace\tconvert\n", "unknown context"),
            ("input\tSpace\tfly\n", "t:1:"),
            ("input\tNoSuchKey\tconvert\n", "t:1:"),
            ("input\tY>W|E\time_on\n", "removed"),
            ("input\tSpace\tconvert\ninput\tSpace\tcommit\n", "duplicate"),
            ("input\tA+B\tconvert\ninput\tB+A\tcommit\n", "duplicate"),
        ] {
            let error = parse(source, "t").unwrap_err();
            assert!(error.contains(part), "{source:?}: {error}");
        }
    }
}
