//! Conversion history. Committed clauses are appended to a journal that every
//! process using the same settings shares (Windows loads the IME into each
//! application). Learned costs enter the common dictionary search, so the live
//! draft already prefers them; zenz may still replace a learned choice, but
//! only when its logit margin exceeds the guard derived from the history.
//!
//! Besides single clauses, adjacent clause pairs are learned (父の + おもい→想い).
//! A pair only applies when the previous clause is exactly the learned one:
//! inside one search it is a lattice node spanning both clauses, and at the
//! start of a search it applies when the caller knows the previous clause.
use crate::dictionary::Dictionary;
use crate::kanji;
use crate::neural::Guard;
use crate::search::{self, Piece};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// Cost bonus of the first manual choice; repeated choices grow logarithmically.
pub(crate) const MANUAL_BONUS: i64 = 2000;
const MANUAL_STEP: f64 = 1000.0;
/// Committing a conversion unchanged is weak evidence and capped, so the
/// model's own choices cannot reinforce themselves without bound.
pub(crate) const ACCEPTED_BONUS: i64 = 300;
pub(crate) const ACCEPTED_CAP: u32 = 3;
/// Longest learned clause span checked as a zenz guard, in path pieces.
const GUARD_PIECES: usize = 8;
const HEADER: &str = "# kakiume-learning 1";

/// Lattice node data for a learned surface that is not one dictionary word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub left: usize,
    pub right: usize,
    pub cost: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct Learned {
    /// Subtracted from the word (or clause node) cost.
    pub bonus: i64,
    /// Logit margin zenz needs before it may replace this choice.
    pub margin: f32,
    // Computed on first use: loading a long history in every process must not
    // run a dictionary search per clause. Shared by index snapshots.
    shape: Arc<OnceLock<Option<Shape>>>,
}
impl Learned {
    /// Lattice node data, for a surface that is not one dictionary word.
    pub(crate) fn shape(&self, dict: &Dictionary, reading: &str, surface: &str) -> Option<Shape> {
        *self.shape.get_or_init(|| shape(dict, reading, surface))
    }
}

/// A clause learned together with the clause right before it.
#[derive(Clone, Debug)]
pub(crate) struct Pair {
    pub before_reading: String,
    pub before_surface: String,
    pub reading: String,
    pub surface: String,
    /// Added on top of the two clauses' own bonuses.
    pub bonus: i64,
    pub margin: f32,
    shapes: Arc<OnceLock<Option<(Shape, Shape)>>>,
}
impl Pair {
    /// Node data of the previous clause and of this clause.
    pub(crate) fn shapes(&self, dict: &Dictionary) -> Option<(Shape, Shape)> {
        *self.shapes.get_or_init(|| {
            Some((
                clause_shape(dict, &self.before_reading, &self.before_surface)?,
                clause_shape(dict, &self.reading, &self.surface)?,
            ))
        })
    }
}

/// Immutable snapshot used by searches; a commit replaces it copy-on-write.
#[derive(Clone, Debug, Default)]
pub(crate) struct Index {
    // Surfaces are kept sorted so lattice construction is deterministic.
    entries: HashMap<String, Vec<(String, Learned)>>,
    // Pairs by the reading of both clauses, and by the previous clause.
    spans: HashMap<String, Vec<Pair>>,
    following: HashMap<(String, String), Vec<Pair>>,
    pub(crate) max_reading: usize,
}
impl Index {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.spans.is_empty()
    }
    /// Pairs whose two clauses together read `reading`.
    pub(crate) fn pairs(&self, reading: &str) -> &[Pair] {
        self.spans.get(reading).map_or(&[], Vec::as_slice)
    }
    /// Pairs whose previous clause is this one.
    pub(crate) fn following(&self, reading: &str, surface: &str) -> &[Pair] {
        self.following
            .get(&(reading.to_owned(), surface.to_owned()))
            .map_or(&[], Vec::as_slice)
    }
    /// The pair whose two clauses read `reading` and write `surface`.
    pub(crate) fn pair(&self, reading: &str, surface: &str) -> Option<&Pair> {
        self.pairs(reading).iter().find(|pair| {
            surface
                .strip_prefix(pair.before_surface.as_str())
                .is_some_and(|rest| rest == pair.surface)
        })
    }
    pub(crate) fn bonus(&self, reading: &str, surface: &str) -> i64 {
        self.get(reading, surface)
            .map_or(0, |learned| learned.bonus)
    }
    fn set_pair(&mut self, key: &PairKey, learned: Option<(i64, f32)>) {
        let (before_reading, before_surface, reading, surface) = key;
        let span = format!("{before_reading}{reading}");
        let same = |pair: &Pair| {
            &pair.before_reading == before_reading
                && &pair.before_surface == before_surface
                && &pair.reading == reading
                && &pair.surface == surface
        };
        let shapes = self
            .pairs(&span)
            .iter()
            .find(|pair| same(pair))
            .map_or_else(Arc::default, |pair| pair.shapes.clone());
        let previous = (before_reading.clone(), before_surface.clone());
        if let Some(list) = self.spans.get_mut(&span) {
            list.retain(|pair| !same(pair));
            if list.is_empty() {
                self.spans.remove(&span);
            }
        }
        if let Some(list) = self.following.get_mut(&previous) {
            list.retain(|pair| !same(pair));
            if list.is_empty() {
                self.following.remove(&previous);
            }
        }
        let Some((bonus, margin)) = learned else {
            return;
        };
        let pair = Pair {
            before_reading: before_reading.clone(),
            before_surface: before_surface.clone(),
            reading: reading.clone(),
            surface: surface.clone(),
            bonus,
            margin,
            shapes,
        };
        self.max_reading = self.max_reading.max(span.len());
        let order = |pair: &Pair| (pair.before_surface.clone(), pair.surface.clone());
        for list in [
            self.spans.entry(span).or_default(),
            self.following.entry(previous).or_default(),
        ] {
            let at = list.partition_point(|known| order(known) < order(&pair));
            list.insert(at, pair.clone());
        }
    }
    pub(crate) fn surfaces(&self, reading: &str) -> &[(String, Learned)] {
        self.entries.get(reading).map_or(&[], Vec::as_slice)
    }
    pub(crate) fn get(&self, reading: &str, surface: &str) -> Option<Learned> {
        self.surfaces(reading)
            .iter()
            .find(|(learned, _)| learned == surface)
            .map(|(_, learned)| learned.clone())
    }
    fn set(&mut self, reading: &str, surface: &str, learned: Option<Learned>) {
        let Some(learned) = learned else {
            if let Some(list) = self.entries.get_mut(reading) {
                list.retain(|(known, _)| known != surface);
                if list.is_empty() {
                    self.entries.remove(reading);
                }
            }
            return;
        };
        self.max_reading = self.max_reading.max(reading.len());
        let list = self.entries.entry(reading.to_owned()).or_default();
        match list.binary_search_by(|(known, _)| known.as_str().cmp(surface)) {
            Ok(at) => list[at].1 = learned,
            Err(at) => list.insert(at, (surface.to_owned(), learned)),
        }
    }
}

/// One committed clause: its reading, the committed surface, and whether the
/// user picked it (candidate selection, katakana/hiragana) or accepted it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Clause {
    pub reading: String,
    pub surface: String,
    pub manual: bool,
    /// Directly follows the previous clause of the same commit: the two are
    /// also learned as a pair.
    pub joined: bool,
    /// Learned on its own. `false` for text the user inserted rather than
    /// converted: it is only context for the pair with the clause after it.
    pub learn: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    manual: bool,
    /// The previous clause (reading, surface) of a pair entry.
    before: Option<(String, String)>,
    reading: String,
    surface: String,
}

type PairKey = (String, String, String, String);

/// One learned clause (or clause pair) as shown in the history editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The previous clause (reading, surface) of a pair.
    pub before: Option<(String, String)>,
    pub reading: String,
    pub surface: String,
    /// Commits where the user picked it.
    pub manual: u32,
    /// Commits that accepted it unchanged.
    pub accepted: u32,
}

/// One commit as shown in the history editor: the learned text as a whole, and
/// what it was learned as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    /// The whole committed text, including what was not learned (fixed text, short clauses).
    pub reading: String,
    pub surface: String,
    /// The clauses of it in order; those the user picked are marked.
    pub parts: Vec<CommitPart>,
    /// Everything learned from it: clauses, pairs and words.
    pub entries: Vec<CommitEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitPart {
    pub reading: String,
    pub surface: String,
    /// Picked again or converted to kana by the user (not accepted as it was).
    pub manual: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitEntry {
    /// The previous clause's surface of a pair.
    pub before: Option<String>,
    pub reading: String,
    pub surface: String,
    pub manual: bool,
}

struct Record {
    id: String,
    entries: Vec<Entry>,
    /// Every clause of the committed text for the history editor (`T` line);
    /// absent in records written before it existed.
    shown: Vec<Shown>,
}

#[derive(Clone)]
struct Shown {
    reading: String,
    surface: String,
    manual: bool,
    learned: bool,
}

impl Record {
    // The clauses of the commit in order. A clause's own words are stored after
    // it (and its pair with the clause before it): they are not clauses.
    // Repeats within a commit are stored once, so a repeated clause shows once.
    fn clauses(&self) -> Vec<&Entry> {
        let plain: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| entry.before.is_none())
            .collect();
        let mut clauses = Vec::new();
        let mut at = 0;
        while at < plain.len() {
            let clause = plain[at];
            clauses.push(clause);
            at += 1;
            // The entries that follow and lie inside the clause, in order, are its
            // words. Short words (`min_length`) are not stored, so they need not
            // spell the whole clause out.
            let (mut reading, mut surface) = (0, 0);
            while let Some(word) = plain.get(at) {
                let (Some(r), Some(s)) = (
                    clause.reading[reading..].find(&word.reading),
                    clause.surface[surface..].find(&word.surface),
                ) else {
                    break;
                };
                if word.reading.len() >= clause.reading.len() {
                    break;
                }
                reading += r + word.reading.len();
                surface += s + word.surface.len();
                at += 1;
            }
        }
        clauses
    }
}

#[derive(Clone, Copy, Default)]
struct Count {
    manual: u32,
    accepted: u32,
}

#[derive(Default)]
struct State {
    // Commit order; forgetting removes the latest record containing a surface.
    records: Vec<Record>,
    seen: HashSet<String>,
    counts: HashMap<(String, String), Count>,
    pair_counts: HashMap<PairKey, Count>,
    index: Arc<Index>,
    // Learning is paused (shared through the journal, like the history).
    paused: bool,
    // Bytes of the journal already applied. Records are idempotent by ID, so
    // reading back our own appended lines is harmless.
    offset: u64,
    // The file that was read: after a move (`layout`), the offset says nothing about another one.
    read_from: Option<PathBuf>,
    next_id: u64,
    // The time of the newest line applied, and of the newest one which changes what lines before
    // it taught (clear, delete, pause). Lines joined from another device can be older.
    latest: u128,
    barrier: u128,
}

/// When the line with this ID was written (nanoseconds).
fn time_of(id: &str) -> Option<u128> {
    u128::from_str_radix(id.split('-').nth(1)?, 16).ok()
}

/// The lines of `data` in the order they were written: the file is in the order they arrived,
/// which differs once the lines of another device were joined to it. A line with an ID of another
/// form stays behind the one before it; a forgetting is at the time of what it forgets.
fn in_time_order(data: &[u8], mut time: u128) -> Vec<(u128, Line)> {
    let mut lines: Vec<(u128, Line)> = data
        .split(|&byte| byte == b'\n')
        .filter_map(|line| parse_line(std::str::from_utf8(line).ok()?.trim_end_matches('\r')))
        .map(|line| {
            time = time_of(line.id()).unwrap_or(time);
            (time, line)
        })
        .collect();
    lines.sort_by_key(|(time, _)| *time);
    lines
}

pub struct Store {
    path: Option<PathBuf>,
    /// The settings folder, when the journal may move in it while this process runs.
    folder: Option<PathBuf>,
    zenz_margin: f32,
    /// Readings shorter than this many characters are not learned (a short
    /// stretch is likely a typo being fixed). They stay context for a pair.
    min_length: usize,
    state: Mutex<State>,
}
impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("path", &self.path)
            .field("zenz_margin", &self.zenz_margin)
            .finish_non_exhaustive()
    }
}

fn chars(text: &str, start: usize, end: usize) -> Option<&str> {
    let mut positions = text
        .char_indices()
        .map(|(at, _)| at)
        .chain(std::iter::once(text.len()));
    let from = positions.nth(start)?;
    let to = if end == start {
        from
    } else {
        positions.nth(end - start - 1)?
    };
    Some(&text[from..to])
}

/// Longest stretch of katakana learned as one clause when the dictionary does
/// not know its words.
const KATAKANA_CLAUSE: usize = 12;

/// Katakana the user typed as such, cut into words: the pieces are dictionary
/// words written in katakana (アメリカ), and what lies between them stays one
/// piece. Each is (reading, surface, learn); a piece of one character, or a
/// long unknown stretch, is only context for its neighbours.
pub(crate) fn katakana_words(
    dict: Option<&Dictionary>,
    reading: &str,
    text: &str,
) -> Vec<(String, String, bool)> {
    let reading: Vec<char> = reading.chars().collect();
    let text: Vec<char> = text.chars().collect();
    if reading.len() != text.len() {
        return Vec::new();
    }
    let piece = |from: usize, to: usize| {
        (
            reading[from..to].iter().collect::<String>(),
            text[from..to].iter().collect::<String>(),
        )
    };
    let len = text.len();
    // best[i]: the cheapest cut of the first i characters; a dictionary word
    // costs one, an unknown character three.
    let mut best: Vec<(usize, Option<usize>)> = vec![(usize::MAX, None); len + 1];
    best[0] = (0, None);
    for to in 1..=len {
        best[to] = (best[to - 1].0 + 3, None);
        let Some(dict) = dict else {
            continue;
        };
        for from in (0..to.saturating_sub(1)).rev() {
            if dict.max_reading > 0 && (to - from) * 3 > dict.max_reading {
                break;
            }
            let (word_reading, surface) = piece(from, to);
            let cost = best[from].0 + 1;
            if cost < best[to].0 && is_word(dict, &word_reading, &surface) {
                best[to] = (cost, Some(from));
            }
        }
    }
    let mut cuts = Vec::new();
    let mut at = len;
    while at > 0 {
        match best[at].1 {
            Some(from) => {
                cuts.push((from, at, true));
                at = from;
            }
            None => {
                // Unknown characters join the unknown piece before them.
                match cuts.last_mut() {
                    Some((from, _, false)) if *from == at => *from = at - 1,
                    _ => cuts.push((at - 1, at, false)),
                }
                at -= 1;
            }
        }
    }
    cuts.reverse();
    cuts.into_iter()
        .map(|(from, to, known)| {
            let (reading, surface) = piece(from, to);
            let learn = to - from > 1 && (known || to - from <= KATAKANA_CLAUSE);
            (reading, surface, learn)
        })
        .collect()
}

fn is_word(dict: &Dictionary, reading: &str, surface: &str) -> bool {
    dict.get_words(reading)
        .iter()
        .any(|word| word.surface == surface)
}

// The whole clause carries the evidence. Its dictionary words are also learned,
// but only as accepted (weak, capped): a manual 来た must not turn every き into 来.
fn entries(dict: Option<&Dictionary>, clauses: &[Clause], min_length: usize) -> Vec<Entry> {
    let mut result: Vec<Entry> = Vec::new();
    let mut add = |manual: bool, before: Option<&Clause>, reading: &str, surface: &str| {
        let before = before.map(|clause| (clause.reading.clone(), clause.surface.clone()));
        if let Some(entry) = result.iter_mut().find(|entry| {
            entry.before == before && entry.reading == reading && entry.surface == surface
        }) {
            entry.manual |= manual;
        } else {
            result.push(Entry {
                manual,
                before,
                reading: reading.to_owned(),
                surface: surface.to_owned(),
            });
        }
    };
    let valid = |clause: &Clause| !clause.reading.is_empty() && !clause.surface.is_empty();
    for (index, clause) in clauses.iter().enumerate() {
        if !valid(clause) || !clause.learn {
            continue;
        }
        add(clause.manual, None, &clause.reading, &clause.surface);
        // The pair is a choice the user made or accepted in this context.
        if let Some(before) = index
            .checked_sub(1)
            .map(|at| &clauses[at])
            .filter(|before| clause.joined && valid(before))
        {
            add(
                clause.manual || before.manual,
                Some(before),
                &clause.reading,
                &clause.surface,
            );
        }
        let Some(dict) = dict else {
            continue;
        };
        let Some(path) = search::exact_path(dict, &clause.reading, &clause.surface) else {
            continue;
        };
        let words: Option<Vec<_>> = path
            .pieces
            .iter()
            .map(|piece| {
                chars(&clause.reading, piece.start, piece.end)
                    .filter(|reading| is_word(dict, reading, &piece.text))
                    .map(|reading| (reading, piece.text.as_str()))
            })
            .collect();
        if let Some(words) = words.filter(|words| words.len() > 1) {
            // In a clause with kanji typed without a reading, only the words with
            // the kanji are learned: the kana words were picked next to it.
            let kanji = kanji::has_kanji(&clause.reading);
            for (reading, surface) in words {
                if reading.chars().count() >= min_length && (!kanji || kanji::has_kanji(reading)) {
                    add(false, None, reading, surface);
                }
            }
        }
    }
    result
}

// Node data of a clause: a dictionary word's own, or its learned shape.
fn clause_shape(dict: &Dictionary, reading: &str, surface: &str) -> Option<Shape> {
    if let Some(word) = dict
        .get_words(reading)
        .iter()
        .filter(|word| word.surface == surface)
        .min_by_key(|word| word.cost)
    {
        return Some(Shape {
            left: word.left,
            right: word.right,
            cost: i64::from(word.cost),
        });
    }
    shape(dict, reading, surface)
}

// A clause node replaces the dictionary path it was built from: same outer
// context IDs and the same internal cost, before the learned bonus.
fn shape(dict: &Dictionary, reading: &str, surface: &str) -> Option<Shape> {
    if is_word(dict, reading, surface) {
        return None;
    }
    let path = search::exact_path(dict, reading, surface)
        .filter(|path| {
            path.pieces.iter().all(|piece| {
                chars(reading, piece.start, piece.end)
                    .is_some_and(|reading| is_word(dict, reading, &piece.text))
            })
        })
        // Katakana, kana and other non-dictionary choices take the shape of
        // the best dictionary path for the same reading.
        .or_else(|| search::paths(dict, reading, 2).into_iter().next())?;
    let mut cost = 0;
    for (index, piece) in path.pieces.iter().enumerate() {
        cost += piece.cost;
        if index > 0 {
            let previous = &path.pieces[index - 1];
            cost += i64::from(dict.matrix[previous.right * dict.left_count + piece.left]);
        }
    }
    Some(Shape {
        left: path.pieces.first()?.left,
        right: path.pieces.last()?.right,
        cost,
    })
}

pub(crate) fn escape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => result.push_str("\\\\"),
            '\t' => result.push_str("\\t"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            _ => result.push(ch),
        }
    }
    result
}

pub(crate) fn unescape(text: &str) -> Option<String> {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        result.push(match chars.next()? {
            '\\' => '\\',
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            _ => return None,
        });
    }
    Some(result)
}

// The `T` line follows its record in the same write and is optional: readers
// that do not know it skip it.
fn record_line(record: &Record) -> String {
    let mut line = format!("R\t{}", escape(&record.id));
    for entry in &record.entries {
        entry_fields(entry, &mut line);
    }
    if !record.shown.is_empty() {
        line.push_str(&format!("\nT\t{}", escape(&record.id)));
        for part in &record.shown {
            let kind = match (part.learned, part.manual) {
                (false, _) => "N",
                (true, true) => "M",
                (true, false) => "A",
            };
            line.push_str(&format!(
                "\t{kind}\t{}\t{}",
                escape(&part.reading),
                escape(&part.surface)
            ));
        }
    }
    line
}

fn parse_shown(mut rest: &[String]) -> Option<Vec<Shown>> {
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let [kind, reading, surface, tail @ ..] = rest else {
            return None;
        };
        if reading.is_empty() || surface.is_empty() || !matches!(kind.as_str(), "M" | "A" | "N") {
            return None;
        }
        parts.push(Shown {
            reading: reading.clone(),
            surface: surface.clone(),
            manual: kind == "M",
            learned: kind != "N",
        });
        rest = tail;
    }
    Some(parts)
}

enum Line {
    Record(Record),
    Forget(String),
    /// The whole text of a record.
    Shown(String, Vec<Shown>),
    /// Removes every contribution of these entries (the history editor).
    Delete(String, Vec<Entry>),
    /// Removes the whole history.
    Clear(String),
    /// Pauses (true) or resumes learning for every process.
    Pause(String, bool),
}

impl Line {
    fn id(&self) -> &str {
        match self {
            Self::Record(record) => &record.id,
            Self::Forget(id)
            | Self::Shown(id, _)
            | Self::Delete(id, _)
            | Self::Clear(id)
            | Self::Pause(id, _) => id,
        }
    }
}

fn entry_fields(entry: &Entry, line: &mut String) {
    let kind = match (&entry.before, entry.manual) {
        (None, true) => "M",
        (None, false) => "A",
        (Some(_), true) => "PM",
        (Some(_), false) => "PA",
    };
    line.push('\t');
    line.push_str(kind);
    if let Some((reading, surface)) = &entry.before {
        for field in [reading, surface] {
            line.push('\t');
            line.push_str(&escape(field));
        }
    }
    line.push('\t');
    line.push_str(&escape(&entry.reading));
    line.push('\t');
    line.push_str(&escape(&entry.surface));
}

// Entries: M|A reading surface, or PM|PA before-reading before-surface
// reading surface (a clause after a clause).
fn parse_entries(mut rest: &[String]) -> Option<Vec<Entry>> {
    let mut entries = Vec::new();
    while let Some(kind) = rest.first() {
        let (manual, pair) = match kind.as_str() {
            "M" => (true, false),
            "A" => (false, false),
            "PM" => (true, true),
            "PA" => (false, true),
            _ => return None,
        };
        let width = if pair { 5 } else { 3 };
        let entry = rest.get(..width)?;
        if entry[1..].iter().any(String::is_empty) {
            return None;
        }
        entries.push(Entry {
            manual,
            before: pair.then(|| (entry[1].clone(), entry[2].clone())),
            reading: entry[width - 2].clone(),
            surface: entry[width - 1].clone(),
        });
        rest = &rest[width..];
    }
    (!entries.is_empty()).then_some(entries)
}

// Damaged or unknown lines are skipped; history must never block input.
fn parse_line(line: &str) -> Option<Line> {
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let fields = line.split('\t').map(unescape).collect::<Option<Vec<_>>>()?;
    match fields[0].as_str() {
        "F" if fields.len() == 2 && !fields[1].is_empty() => Some(Line::Forget(fields[1].clone())),
        "R" if fields.len() >= 5 && !fields[1].is_empty() => Some(Line::Record(Record {
            id: fields[1].clone(),
            entries: parse_entries(&fields[2..])?,
            shown: Vec::new(),
        })),
        "T" if fields.len() >= 5 && !fields[1].is_empty() => {
            Some(Line::Shown(fields[1].clone(), parse_shown(&fields[2..])?))
        }
        "D" if fields.len() >= 5 && !fields[1].is_empty() => Some(Line::Delete(
            fields[1].clone(),
            parse_entries(&fields[2..])?,
        )),
        "C" if fields.len() == 2 && !fields[1].is_empty() => Some(Line::Clear(fields[1].clone())),
        "P" if fields.len() == 3
            && !fields[1].is_empty()
            && matches!(fields[2].as_str(), "0" | "1") =>
        {
            Some(Line::Pause(fields[1].clone(), fields[2] == "1"))
        }
        _ => None,
    }
}

impl State {
    fn new_id(&mut self) -> String {
        self.next_id += 1;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        // After the newest clear, deletion or pause which was read, also when the clock of the computer it came from
        // is ahead of this one: what is written now was not there to be taken back.
        let nanos = now.max(self.barrier.saturating_add(1));
        format!("{:x}-{nanos:x}-{:x}", std::process::id(), self.next_id)
    }
    // A clear, a deletion or a pause: lines older than it must be applied before it.
    fn bar(&mut self, id: &str) {
        let time = time_of(id).unwrap_or(0);
        self.latest = self.latest.max(time);
        self.barrier = self.barrier.max(time);
    }

    fn count(&mut self, entry: &Entry) -> &mut Count {
        match &entry.before {
            None => self
                .counts
                .entry((entry.reading.clone(), entry.surface.clone()))
                .or_default(),
            Some((reading, surface)) => self
                .pair_counts
                .entry((
                    reading.clone(),
                    surface.clone(),
                    entry.reading.clone(),
                    entry.surface.clone(),
                ))
                .or_default(),
        }
    }
}

impl Store {
    /// Reads the journal if it exists; the file is created on the first commit.
    pub fn open(path: PathBuf, zenz_margin: f32) -> Result<Self, String> {
        let store = Self::open_lazy(path, zenz_margin);
        store.sync(&mut store.lock())?;
        Ok(store)
    }

    /// Defers reading the journal until the first `refresh`, query, or commit.
    pub(crate) fn open_lazy(path: PathBuf, zenz_margin: f32) -> Self {
        Self {
            path: Some(path),
            folder: None,
            zenz_margin,
            min_length: 1,
            state: Mutex::default(),
        }
    }

    /// Follows the journal when it moves within the settings folder `folder`.
    #[must_use]
    pub fn in_folder(mut self, folder: &Path) -> Self {
        self.folder = Some(folder.to_owned());
        self
    }

    /// Whether `other` reads the same journal in the same way.
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        (&self.path, &self.folder, self.zenz_margin, self.min_length)
            == (&other.path, &other.folder, other.zenz_margin, other.min_length)
    }

    // Where the journal is now.
    fn path(&self) -> Option<PathBuf> {
        let path = self.path.as_deref()?;
        Some(match &self.folder {
            Some(folder) => crate::layout::current(path, folder),
            None => path.to_owned(),
        })
    }

    /// Does not learn readings shorter than `min_length` characters.
    #[must_use]
    pub fn with_min_length(mut self, min_length: usize) -> Self {
        self.min_length = min_length;
        self
    }

    #[cfg(test)]
    pub(crate) fn memory(zenz_margin: f32) -> Self {
        Self {
            path: None,
            folder: None,
            zenz_margin,
            min_length: 1,
            state: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn index(&self) -> Arc<Index> {
        self.lock().index.clone()
    }

    /// Applies records appended by other processes since the last read.
    pub(crate) fn refresh(&self) -> Result<(), String> {
        self.sync(&mut self.lock())
    }

    /// The in-memory history is updated even if the journal cannot be written.
    pub(crate) fn learn(
        &self,
        dict: Option<&Dictionary>,
        clauses: &[Clause],
    ) -> Result<(), String> {
        let shown: Vec<Shown> = clauses
            .iter()
            .filter(|clause| !clause.reading.is_empty() && !clause.surface.is_empty())
            .map(|clause| Shown {
                reading: clause.reading.clone(),
                surface: clause.surface.clone(),
                manual: clause.manual,
                learned: clause.learn && clause.reading.chars().count() >= self.min_length,
            })
            .collect();
        let clauses: Vec<Clause> = clauses
            .iter()
            .map(|clause| Clause {
                learn: clause.learn && clause.reading.chars().count() >= self.min_length,
                ..clause.clone()
            })
            .collect();
        let entries = entries(dict, &clauses, self.min_length);
        if entries.is_empty() {
            return Ok(());
        }
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        if state.paused {
            return synced;
        }
        let record = Record {
            id: state.new_id(),
            entries,
            shown,
        };
        let written = self.append(&mut state, &record_line(&record));
        self.apply_record(&mut state, record);
        synced.and(written)
    }

    /// Every learned clause and pair, the most recently committed first.
    pub fn items(&self) -> Result<Vec<Item>, String> {
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        // Rank by the latest commit that contains the entry; entries of one commit
        // stay in the order they were written (the sentence's order).
        type Key = (Option<(String, String)>, String, String);
        let mut ranks: HashMap<Key, usize> = HashMap::new();
        let mut rank = 0;
        for record in state.records.iter().rev() {
            for entry in &record.entries {
                ranks
                    .entry((
                        entry.before.clone(),
                        entry.reading.clone(),
                        entry.surface.clone(),
                    ))
                    .or_insert(rank);
                rank += 1;
            }
        }
        let mut items: Vec<Item> = state
            .counts
            .iter()
            .map(|((reading, surface), count)| (None, reading, surface, count))
            .chain(
                state
                    .pair_counts
                    .iter()
                    .map(|((br, bs, reading, surface), count)| {
                        (Some((br.clone(), bs.clone())), reading, surface, count)
                    }),
            )
            .filter(|(_, _, _, count)| count.manual + count.accepted > 0)
            .map(|(before, reading, surface, count)| Item {
                before,
                reading: reading.clone(),
                surface: surface.clone(),
                manual: count.manual,
                accepted: count.accepted,
            })
            .collect();
        let rank = |item: &Item| {
            ranks
                .get(&(
                    item.before.clone(),
                    item.reading.clone(),
                    item.surface.clone(),
                ))
                .copied()
                .unwrap_or(usize::MAX)
        };
        items.sort_by(|a, b| {
            rank(a).cmp(&rank(b)).then_with(|| {
                (&a.reading, &a.before, &a.surface).cmp(&(&b.reading, &b.before, &b.surface))
            })
        });
        synced.map(|()| items)
    }

    /// Every commit that taught something, the latest first.
    pub fn commits(&self) -> Result<Vec<Commit>, String> {
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        let commits = state
            .records
            .iter()
            .rev()
            .filter(|record| !record.entries.is_empty())
            .map(|record| {
                // Records written before the whole text was kept: only what was learned.
                let parts: Vec<CommitPart> = if record.shown.is_empty() {
                    record
                        .clauses()
                        .iter()
                        .map(|entry| CommitPart {
                            reading: entry.reading.clone(),
                            surface: entry.surface.clone(),
                            manual: entry.manual,
                        })
                        .collect()
                } else {
                    record
                        .shown
                        .iter()
                        .map(|part| CommitPart {
                            reading: part.reading.clone(),
                            surface: part.surface.clone(),
                            manual: part.manual && part.learned,
                        })
                        .collect()
                };
                Commit {
                    id: record.id.clone(),
                    reading: parts.iter().map(|part| part.reading.as_str()).collect(),
                    surface: parts.iter().map(|part| part.surface.as_str()).collect(),
                    parts,
                    entries: record
                        .entries
                        .iter()
                        .map(|entry| CommitEntry {
                            before: entry.before.as_ref().map(|(_, surface)| surface.clone()),
                            reading: entry.reading.clone(),
                            surface: entry.surface.clone(),
                            manual: entry.manual,
                        })
                        .collect(),
                }
            })
            .collect();
        synced.map(|()| commits)
    }

    /// The latest commit that taught something.
    pub fn last_commit(&self) -> Result<Option<Commit>, String> {
        self.commits().map(|commits| commits.into_iter().next())
    }

    /// Removes one commit and what it taught, for every process.
    pub fn forget_commit(&self, id: &str) -> Result<(), String> {
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        if !state.records.iter().any(|record| record.id == id) {
            return synced;
        }
        let written = self.append(&mut state, &format!("F\t{}", escape(id)));
        self.apply_forget(&mut state, id);
        synced.and(written)
    }

    /// Removes these clauses or pairs from every commit, for every process.
    pub fn delete(&self, items: &[Item]) -> Result<(), String> {
        let entries: Vec<Entry> = items
            .iter()
            .map(|item| Entry {
                manual: false,
                before: item.before.clone(),
                reading: item.reading.clone(),
                surface: item.surface.clone(),
            })
            .filter(|entry| !entry.reading.is_empty() && !entry.surface.is_empty())
            .collect();
        if entries.is_empty() {
            return Ok(());
        }
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        let id = state.new_id();
        let mut line = format!("D\t{}", escape(&id));
        for entry in &entries {
            entry_fields(entry, &mut line);
        }
        let written = self.append(&mut state, &line);
        self.apply_delete(&mut state, &id, &entries);
        synced.and(written)
    }

    /// Whether learning is paused (by any process).
    pub fn paused(&self) -> bool {
        let mut state = self.lock();
        let _ = self.sync(&mut state);
        state.paused
    }

    /// Pauses or resumes learning, for every process. The history is kept and
    /// still used for conversion.
    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        if state.paused == paused {
            return synced;
        }
        let id = state.new_id();
        let written = self.append(
            &mut state,
            &format!("P\t{}\t{}", escape(&id), u8::from(paused)),
        );
        Self::apply_pause(&mut state, &id, paused);
        synced.and(written)
    }

    /// Removes the whole history, for every process.
    pub fn clear(&self) -> Result<(), String> {
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        let id = state.new_id();
        let written = self.append(&mut state, &format!("C\t{}", escape(&id)));
        Self::apply_clear(&mut state, &id);
        synced.and(written)
    }

    /// Removes only the latest record that contains this reading and surface.
    /// Returns whether a record was found.
    pub(crate) fn forget(&self, reading: &str, surface: &str) -> Result<bool, String> {
        let mut state = self.lock();
        let synced = self.sync(&mut state);
        let Some(id) = state
            .records
            .iter()
            .rev()
            .find(|record| {
                record.entries.iter().any(|entry| {
                    entry.before.is_none() && entry.reading == reading && entry.surface == surface
                })
            })
            .map(|record| record.id.clone())
        else {
            return synced.map(|()| false);
        };
        let written = self.append(&mut state, &format!("F\t{}", escape(&id)));
        self.apply_forget(&mut state, &id);
        synced.and(written).map(|()| true)
    }

    // Our own line is already applied: skip it when the journal was read up
    // to where it was written, so replaying it cannot undo later changes.
    fn append(&self, state: &mut State, line: &str) -> Result<(), String> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        let error = |error: std::io::Error| format!("{}: {error}", path.display());
        let mut options = OpenOptions::new();
        options.read(true).append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path).map_err(error)?;
        let mut data = String::new();
        let length = file.metadata().map_err(error)?.len();
        if length == 0 {
            data.push_str(HEADER);
            data.push('\n');
        } else {
            // Keep a torn line from an interrupted writer separate from this one.
            let mut last = [0];
            file.seek(SeekFrom::End(-1)).map_err(error)?;
            file.read_exact(&mut last).map_err(error)?;
            if last[0] != b'\n' {
                data.push('\n');
            }
        }
        data.push_str(line);
        data.push('\n');
        // One append-mode write per record; concurrent processes do not interleave.
        file.write_all(data.as_bytes()).map_err(error)?;
        if length == state.offset && state.read_from.as_ref().is_none_or(|read| *read == path) {
            let end = file.stream_position().map_err(error)?;
            if end == length + data.len() as u64 {
                state.offset = end;
                state.read_from = Some(path.clone());
            }
        }
        Ok(())
    }

    fn sync(&self, state: &mut State) -> Result<(), String> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        let error = |error: std::io::Error| format!("{}: {error}", path.display());
        let mut file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let length = file.metadata().map_err(error)?.len();
        let moved = state.read_from.as_ref().is_some_and(|read| *read != path);
        if length < state.offset || moved {
            // Replaced, truncated or moved: rebuild from the beginning.
            let next_id = state.next_id;
            *state = State {
                next_id,
                ..State::default()
            };
        }
        state.read_from = Some(path.clone());
        if length == state.offset {
            return Ok(());
        }
        file.seek(SeekFrom::Start(state.offset)).map_err(error)?;
        let mut data = Vec::new();
        file.take(length - state.offset)
            .read_to_end(&mut data)
            .map_err(error)?;
        // A trailing line without a newline is still being written.
        let Some(end) = data.iter().rposition(|&byte| byte == b'\n') else {
            return Ok(());
        };
        let newest = state.latest;
        let lines = in_time_order(&data[..end], if state.offset == 0 { 0 } else { newest });
        // A line from another device which came in behind a clear, a deletion or a pause that
        // follows it, or one of those behind records that follow it: everything is read again in
        // order.
        let out_of_order = |(time, line): &(u128, Line)| {
            let before = match line {
                Line::Record(_) => state.barrier,
                Line::Delete(..) | Line::Clear(_) | Line::Pause(..) => state.latest,
                Line::Forget(_) | Line::Shown(..) => return false,
            };
            *time < before && !state.seen.contains(line.id())
        };
        if state.offset > 0 && lines.iter().any(out_of_order) {
            let next_id = state.next_id;
            *state = State {
                next_id,
                ..State::default()
            };
            return self.sync(state);
        }
        state.offset += end as u64 + 1;
        let behind = lines.first().is_some_and(|(time, _)| *time < newest);
        for (_, line) in lines {
            match line {
                Line::Record(record) => self.apply_record(state, record),
                Line::Forget(id) => self.apply_forget(state, &id),
                Line::Shown(id, shown) => {
                    if let Some(record) = state.records.iter_mut().rev().find(|r| r.id == id) {
                        record.shown = shown;
                    }
                }
                Line::Delete(id, entries) => self.apply_delete(state, &id, &entries),
                Line::Clear(id) => Self::apply_clear(state, &id),
                Line::Pause(id, paused) => Self::apply_pause(state, &id, paused),
            }
        }
        // The history shows the latest first.
        if behind {
            state
                .records
                .sort_by_cached_key(|record| time_of(&record.id).unwrap_or(0));
        }
        Ok(())
    }

    fn apply_record(&self, state: &mut State, record: Record) {
        if !state.seen.insert(record.id.clone()) {
            return;
        }
        state.latest = state.latest.max(time_of(&record.id).unwrap_or(0));
        for entry in &record.entries {
            let count = state.count(entry);
            if entry.manual {
                count.manual += 1;
            } else {
                count.accepted += 1;
            }
            self.update(state, entry);
        }
        state.records.push(record);
    }

    fn apply_forget(&self, state: &mut State, id: &str) {
        state.seen.insert(id.to_owned());
        let Some(at) = state.records.iter().rposition(|record| record.id == id) else {
            return;
        };
        let record = state.records.remove(at);
        for entry in &record.entries {
            let count = state.count(entry);
            if entry.manual {
                count.manual = count.manual.saturating_sub(1);
            } else {
                count.accepted = count.accepted.saturating_sub(1);
            }
            self.update(state, entry);
        }
    }

    fn apply_delete(&self, state: &mut State, id: &str, entries: &[Entry]) {
        if !state.seen.insert(id.to_owned()) {
            return;
        }
        state.bar(id);
        let same = |a: &Entry, b: &Entry| {
            a.before == b.before && a.reading == b.reading && a.surface == b.surface
        };
        for record in &mut state.records {
            record
                .entries
                .retain(|entry| !entries.iter().any(|deleted| same(entry, deleted)));
        }
        state.records.retain(|record| !record.entries.is_empty());
        for entry in entries {
            *state.count(entry) = Count::default();
            self.update(state, entry);
        }
    }

    fn apply_clear(state: &mut State, id: &str) {
        let mut seen = std::mem::take(&mut state.seen);
        seen.insert(id.to_owned());
        *state = State {
            seen,
            offset: state.offset,
            read_from: state.read_from.take(),
            next_id: state.next_id,
            paused: state.paused,
            latest: state.latest,
            barrier: state.barrier,
            ..State::default()
        };
        state.bar(id);
    }

    fn apply_pause(state: &mut State, id: &str, paused: bool) {
        if state.seen.insert(id.to_owned()) {
            state.paused = paused;
            state.bar(id);
        }
    }

    fn weigh(&self, count: Count) -> Option<(i64, f32)> {
        let mut bonus = ACCEPTED_BONUS * i64::from(count.accepted.min(ACCEPTED_CAP));
        if count.manual > 0 {
            bonus += MANUAL_BONUS + (MANUAL_STEP * f64::from(count.manual).ln()) as i64;
        }
        (bonus > 0).then(|| (bonus, self.zenz_margin * bonus as f32 / MANUAL_BONUS as f32))
    }

    fn update(&self, state: &mut State, entry: &Entry) {
        let (reading, surface) = (entry.reading.as_str(), entry.surface.as_str());
        if let Some((before_reading, before_surface)) = &entry.before {
            let key = (
                before_reading.clone(),
                before_surface.clone(),
                entry.reading.clone(),
                entry.surface.clone(),
            );
            let count = state.pair_counts.get(&key).copied().unwrap_or_default();
            let learned = self.weigh(count);
            if learned.is_none() {
                state.pair_counts.remove(&key);
            }
            Arc::make_mut(&mut state.index).set_pair(&key, learned);
            return;
        }
        let key = (reading.to_owned(), surface.to_owned());
        let count = state.counts.get(&key).copied().unwrap_or_default();
        let learned = self.weigh(count).map(|(bonus, margin)| Learned {
            bonus,
            margin,
            // The shape depends only on the dictionary; keep a computed one.
            shape: state
                .index
                .get(reading, surface)
                .map_or_else(Arc::default, |known| known.shape),
        });
        if learned.is_none() {
            state.counts.remove(&key);
        }
        Arc::make_mut(&mut state.index).set(reading, surface, learned);
    }
}

/// Byte ranges of `text` (the concatenated piece surfaces) that reproduce a
/// learned clause or word, with the margin zenz needs to replace each.
pub(crate) fn guards(
    index: Option<&Index>,
    user: Option<(&crate::userdict::Words, &Dictionary)>,
    reading: &str,
    pieces: &[Piece],
) -> Vec<Guard> {
    let index = index.filter(|index| !index.is_empty());
    let user = user.filter(|(user, _)| !user.is_empty());
    if index.is_none() && user.is_none() {
        return Vec::new();
    }
    let positions: Vec<usize> = reading
        .char_indices()
        .map(|(at, _)| at)
        .chain(std::iter::once(reading.len()))
        .collect();
    let mut offsets = vec![0];
    for piece in pieces {
        offsets.push(offsets.last().unwrap() + piece.text.len());
    }
    let mut guards = Vec::new();
    for first in 0..pieces.len() {
        let mut surface = String::new();
        for last in first..pieces.len().min(first + GUARD_PIECES) {
            if last > first && pieces[last].start != pieces[last - 1].end {
                break;
            }
            surface.push_str(&pieces[last].text);
            let (Some(&start), Some(&end)) = (
                positions.get(pieces[first].start),
                positions.get(pieces[last].end),
            ) else {
                break;
            };
            let reading = &reading[start..end];
            let learned = index
                .and_then(|index| index.get(reading, &surface))
                .map(|learned| learned.margin);
            let pair = index
                .and_then(|index| index.pair(reading, &surface))
                .map(|pair| pair.margin);
            // A word the user registered is meant: zenz must be quite sure.
            let registered = user
                .filter(|(user, dict)| {
                    user.lookup(dict, reading)
                        .iter()
                        .any(|word| word.surface == surface)
                })
                .map(|(user, _)| user.guard_margin);
            for margin in [learned, pair, registered].into_iter().flatten() {
                guards.push(Guard {
                    bytes: offsets[first]..offsets[last + 1],
                    min_margin: margin,
                });
            }
        }
    }
    guards
}
