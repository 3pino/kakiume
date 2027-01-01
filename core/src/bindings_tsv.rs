//! `bindings.tsv`: which key runs which command, one assignment per line:
//! `context<TAB>keys<TAB>command` (docs/keyevent.md).
use crate::config::{self, Chord, Command, Context};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

pub(crate) type Bindings = HashMap<(Chord, Context), Command>;
/// The assignments of several strokes (`GG`, `Ctrl>KCtrl>S`).
pub(crate) type Sequences = HashMap<(Vec<Chord>, Context), Command>;

/// Starts a line which versions before 0.11.27 skip as a comment, and which is read as an
/// assignment since: a file shared with them goes on working there. The tool writes `candidate_n`
/// this way.
const LATER: &str = "#+";
/// The keys of a `#+` line which says that this place of the candidates has no key.
const NO_KEY: &str = "-";

/// The keys which pick a candidate unless the file says otherwise about its place.
pub(crate) const STANDARD_CANDIDATES: &str = include_str!("../../examples/candidate-bindings.tsv");

#[derive(Default)]
pub(crate) struct Table {
    pub bindings: Bindings,
    pub sequences: Sequences,
    /// The lines which do nothing: a command this version does not have, or a `#+` line it cannot take.
    pub ignored: Vec<usize>,
    /// What is wrong with the first `#+` line which cannot be taken. Loading goes on; `check` refuses it.
    pub problem: Option<String>,
    /// The places of `candidate_n` the text says something about in `conversion`.
    places: HashSet<u8>,
}

impl Table {
    fn place(&mut self, context: Context, command: Command) -> bool {
        match (context, command) {
            (Context::Conversion, Command::Candidate(place)) => {
                self.places.insert(place);
                true
            }
            _ => false,
        }
    }

    // False when the keys have an assignment already.
    fn add(&mut self, context: Context, mut keys: Vec<Chord>, command: Command) -> bool {
        self.place(context, command);
        fn put<K: std::hash::Hash + Eq>(table: &mut HashMap<K, Command>, key: K, command: Command) -> bool {
            match table.entry(key) {
                Entry::Vacant(entry) => {
                    entry.insert(command);
                    true
                }
                Entry::Occupied(_) => false,
            }
        }
        if keys.len() == 1 {
            put(&mut self.bindings, (keys.remove(0), context), command)
        } else {
            put(&mut self.sequences, (keys, context), command)
        }
    }

    /// Gives each place the text says nothing about its standard key, where that key is free.
    fn add_standard_candidates(&mut self) -> Result<(), String> {
        for ((chord, context), command) in read(STANDARD_CANDIDATES, "examples/candidate-bindings.tsv")?.bindings {
            let taken = matches!(command, Command::Candidate(place) if self.places.contains(&place))
                || self.bindings.contains_key(&(chord.clone(), context))
                || self.sequences.keys().any(|(keys, at)| *at == context && keys.first() == Some(&chord));
            if !taken {
                self.bindings.insert((chord, context), command);
            }
        }
        Ok(())
    }
}

/// The columns of an assignment; `None` when its command is one this version does not have, so that
/// a file from a later version goes on working, the line aside.
fn columns(line: &str) -> Result<Option<(Context, &str, Command)>, String> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 3 || fields.len() > 3 && !fields[3].starts_with('#') {
        return Err(format!("expected `context<TAB>keys<TAB>command`, got {line:?}"));
    }
    let context = match fields[0] {
        "input" => Context::Input,
        "conversion" => Context::Conversion,
        "imeoff" => Context::ImeOff,
        other => return Err(format!("unknown context {other:?} (input, conversion or imeoff)")),
    };
    if !Command::known(fields[2]) {
        return Ok(None);
    }
    Ok(Some((context, fields[1], Command::parse(fields[2])?)))
}

/// Reads the text of a `bindings.tsv`. Blank lines and lines starting with `#` are skipped, but for
/// those starting with `#+` (above); the columns are separated by TAB (or spaces: key and command
/// names have none), and a fourth column that starts with `#` is a comment.
fn read(source: &str, name: &str) -> Result<Table, String> {
    let mut out = Table::default();
    let mut later = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let line = line.strip_prefix('\u{feff}').unwrap_or(line).trim();
        if let Some(rest) = line.strip_prefix(LATER) {
            later.push((index + 1, rest.trim()));
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |message: String| format!("{name}:{}: {message}", index + 1);
        let Some((context, keys, command)) = columns(line).map_err(&at)? else {
            out.ignored.push(index + 1);
            continue;
        };
        if !out.add(context, config::parse_binding_keys(keys).map_err(&at)?, command) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            return Err(at(format!("duplicate binding: {} {}", fields[0], fields[1])));
        }
    }
    // After the others: where both name a key, the line every version reads wins. Nothing here
    // stops the input: to a version before, these are comments.
    for (number, line) in later {
        let (context, keys, command) = match columns(line) {
            Ok(Some(columns)) => columns,
            Ok(None) => {
                out.ignored.push(number);
                continue;
            }
            // A comment which happens to start with `#+`.
            Err(_) => continue,
        };
        let taken = if keys == NO_KEY {
            out.place(context, command)
                .then_some(())
                .ok_or_else(|| format!("only a candidate_n of conversion can have no key: {line:?}"))
        } else {
            config::parse_binding_keys(keys).and_then(|parsed| {
                out.add(context, parsed, command)
                    .then_some(())
                    .ok_or_else(|| format!("duplicate binding: {} {keys}", context.name()))
            })
        };
        if let Err(problem) = taken {
            out.ignored.push(number);
            out.problem.get_or_insert(format!("{name}:{number}: {problem}"));
        }
    }
    Ok(out)
}

/// `read`, with the standard key of each candidate place the text says nothing about.
pub(crate) fn load(source: &str, name: &str) -> Result<Table, String> {
    let mut table = read(source, name)?;
    table.add_standard_candidates()?;
    Ok(table)
}

/// For text about to be saved: every assignment of it must be one which works.
pub(crate) fn check(source: &str, name: &str) -> Result<(), String> {
    read(source, name)?.problem.map_or(Ok(()), Err)
}

/// The lines whose command this version does not have, as (line, command). The input method goes on without them.
pub(crate) fn unknown_commands(source: &str) -> Vec<(usize, String)> {
    let lines = source.lines().enumerate().filter_map(|(index, line)| {
        let line = line.strip_prefix('\u{feff}').unwrap_or(line).trim();
        let line = match line.strip_prefix(LATER) {
            Some(rest) => rest.trim(),
            None if line.starts_with('#') => return None,
            None => line,
        };
        // `None`: the line is well formed, but for a command which is not known.
        matches!(columns(line), Ok(None))
            .then(|| (index + 1, line.split_whitespace().nth(2).unwrap_or_default().to_owned()))
    });
    lines.collect()
}

/// The assignments the text itself makes.
pub(crate) fn parse(source: &str, name: &str) -> Result<(Bindings, Sequences), String> {
    let table = read(source, name)?;
    Ok((table.bindings, table.sequences))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_three_columns() {
        let (table, sequences) = parse(
            "# comment\n\ninput\tSpace\tconvert\nconversion\tShift>Left\tsegment_shorter\t# note\nimeoff Henkan ime_on\n",
            "t",
        )
        .unwrap();
        assert_eq!(table.len(), 3);
        assert!(sequences.is_empty());
        let chord = config::parse_chord("Shift>Left").unwrap();
        assert_eq!(table[&(chord, Context::Conversion)], Command::SegmentShorter);
    }

    #[test]
    fn keys_written_next_to_each_other_are_typed_one_after_another() {
        let (table, sequences) = parse(
            "input\tG\tconvert\ninput\tGG\tcommit\nconversion\tCtrl>KCtrl>S\tcommit\n",
            "t",
        )
        .unwrap();
        assert_eq!(table.len(), 1);
        assert_eq!(sequences.len(), 2);
        let keys = config::parse_rule_key("Ctrl>KCtrl>S").unwrap();
        assert_eq!(sequences[&(keys, Context::Conversion)], Command::Commit);
    }

    #[test]
    fn rejects_bad_lines_with_the_line_number() {
        for (source, part) in [
            ("input\tSpace\n", "t:1:"),
            ("\ninput\tSpace\tconvert\textra\n", "t:2:"),
            ("typing\tSpace\tconvert\n", "unknown context"),
            ("typing\tSpace\tfly\n", "unknown context"),
            ("input\tSpace\tmode:\n", "t:1:"),
            ("input\tNoSuchKey\tconvert\n", "t:1:"),
            ("input\tY>W|E\time_on\n", "removed"),
            ("input\tSpace\tconvert\ninput\tSpace\tcommit\n", "duplicate"),
            ("input\tA+B\tconvert\ninput\tB+A\tcommit\n", "duplicate"),
            ("input\tGA+B\tconvert\ninput\tGB+A\tcommit\n", "duplicate"),
        ] {
            let error = parse(source, "t").unwrap_err();
            assert!(error.contains(part), "{source:?}: {error}");
        }
    }

    // What `key` does in `conversion`.
    fn of(table: &Table, key: &str) -> Option<Command> {
        table.bindings.get(&(config::parse_chord(key).unwrap(), Context::Conversion)).copied()
    }

    #[test]
    fn an_unknown_command_leaves_out_its_line_alone() {
        let table = load("conversion\tTab\tfly\nconversion\tSpace\tcandidate_next\ninput NoSuchKey teleport:x\n", "t").unwrap();
        assert_eq!(table.ignored, [1, 3]);
        assert_eq!(of(&table, "Tab"), None);
        assert_eq!(of(&table, "Space"), Some(Command::CandidateNext));
    }

    #[test]
    fn the_candidate_keys_work_without_being_written() {
        let table = load("conversion\tSpace\tcandidate_next\n", "t").unwrap();
        for place in 1..=10 {
            assert_eq!(of(&table, &format!("N{}", place % 10)), Some(Command::Candidate(place)));
        }
        // They are not the text's own.
        assert_eq!(parse("conversion\tSpace\tcandidate_next\n", "t").unwrap().0.len(), 1);
    }

    #[test]
    fn a_written_place_takes_the_place_of_its_standard_key() {
        let table = load(
            "conversion\tN1\tkatakana\n#+\tconversion\tS\tcandidate_2\n#+ conversion - candidate_3\n\
             conversion\tF\tcandidate_4\ninput\tF1\tcandidate_5\nconversion\tN6N6\tcommit\n",
            "t",
        )
        .unwrap();
        assert!(table.ignored.is_empty());
        // N1 has another use; candidate_2 and 4 have their own keys, 3 has none; N6 starts a sequence.
        assert_eq!(of(&table, "N1"), Some(Command::Katakana));
        assert_eq!(of(&table, "S"), Some(Command::Candidate(2)));
        assert_eq!(of(&table, "F"), Some(Command::Candidate(4)));
        for key in ["N2", "N3", "N4", "N6"] {
            assert_eq!(of(&table, key), None, "{key}");
        }
        // An `input` key is not one of the list's.
        assert_eq!(of(&table, "N5"), Some(Command::Candidate(5)));
        assert_eq!(of(&table, "N0"), Some(Command::Candidate(10)));
    }

    #[test]
    fn later_lines_never_stop_the_input() {
        let table = load(
            "#+ a note\n#+ conversion NoSuchKey candidate_1\n#+ conversion N9 candidate_1\n\
             #+ conversion N9 candidate_2\n#+ conversion - convert\n#+ conversion Space candidate_3\n\
             conversion Space candidate_next\n#+\n",
            "t",
        )
        .unwrap();
        assert_eq!(table.ignored, [2, 4, 5, 6]);
        assert_eq!(of(&table, "N9"), Some(Command::Candidate(1)));
        // The line every version reads wins.
        assert_eq!(of(&table, "Space"), Some(Command::CandidateNext));
        // The tool does not save such lines, and does save notes and commands of a later version.
        assert!(check("#+ conversion N9 candidate_1\n#+ conversion N9 candidate_2\n", "t")
            .unwrap_err()
            .contains("t:2: duplicate"));
        assert!(check("#+ a note\n#+ conversion N9 fly\nconversion Tab fly\n#+ conversion - candidate_1\n", "t").is_ok());
    }

    #[test]
    fn the_files_kakiume_ships_have_only_what_every_version_reads() {
        for source in [
            include_str!("../../examples/bindings.tsv"),
            include_str!("../../examples/mejiro-bindings.tsv"),
        ] {
            assert!(!source.lines().any(|line| !line.starts_with('#') && line.contains("candidate_1")));
        }
    }
}
