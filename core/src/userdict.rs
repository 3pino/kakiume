//! User dictionary: words the user registers (with the kakiume tool), kept in a
//! TSV file next to settings.jsonc. Every process re-reads the file when a new
//! input session starts and it has changed. The words join the dictionary
//! lattice with the context IDs of their part of speech.
use crate::dictionary::{Dictionary, Word};
use crate::learning::{escape, unescape};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const HEADER: &str = "# kakiume-user-dictionary 1";
/// Cost of a word whose reading the dictionary does not know.
const BASE_COST: i32 = 4000;
/// A registered word beats the cheapest dictionary word of the same reading.
const LEAD: i32 = 500;
/// An abbreviation reading is a shortcut: it wins by far.
const ABBREVIATION_COST: i32 = 1000;
const ABBREVIATION_LEAD: i32 = 2000;
/// A word that follows its registered first part beats the cheapest dictionary
/// word of the same reading by this much, and a dictionary word of the same
/// surface gets this bonus.
const PAIR_LEAD: i32 = 2000;
/// How sure zenz must be to replace a registered word in a conversion draft
/// (see `Guard`). The model does not know the word, so even a wrong draft can
/// differ from it by 8 or more: the default is above that.
pub(crate) const DEFAULT_GUARD_MARGIN: f32 = 10.0;
/// A marked part of a registered word ranks this far behind the dictionary's
/// cheapest word of the same reading.
const PART_LAG: i32 = 1000;
/// Marks where a registered word splits into its parts (reading and surface).
pub const SPLIT: char = '|';

/// Parts of speech of a user word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pos {
    Noun,
    ProperNoun,
    PersonName,
    PlaceName,
    /// A noun that takes する (勉強, 設定, 実行).
    SahenNoun,
    /// A short reading for a longer text (よろ → よろしくお願いします).
    Abbreviation,
}
impl Pos {
    pub const ALL: [Pos; 6] = [
        Pos::Noun,
        Pos::SahenNoun,
        Pos::ProperNoun,
        Pos::PersonName,
        Pos::PlaceName,
        Pos::Abbreviation,
    ];
    /// Japanese name, also used in the file.
    pub fn label(self) -> &'static str {
        match self {
            Pos::Noun => "名詞",
            Pos::ProperNoun => "固有名詞",
            Pos::PersonName => "人名",
            Pos::PlaceName => "地名",
            Pos::SahenNoun => "名詞サ変",
            Pos::Abbreviation => "短縮よみ",
        }
    }
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pos| pos.label() == label)
    }
    // Index into dictionary::POS_FEATURES.
    fn class(self) -> usize {
        match self {
            Pos::Noun | Pos::Abbreviation => 0,
            Pos::ProperNoun => 1,
            Pos::PersonName => 2,
            Pos::PlaceName => 3,
            Pos::SahenNoun => 4,
        }
    }
}

/// One registered word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub reading: String,
    pub surface: String,
    pub pos: Pos,
    pub comment: String,
}
impl Entry {
    /// The reading without split marks.
    pub fn plain_reading(&self) -> String {
        self.reading.replace(SPLIT, "")
    }
    /// The surface without split marks.
    pub fn plain_surface(&self) -> String {
        self.surface.replace(SPLIT, "")
    }
    /// The parts given by the split marks in both fields, if any.
    fn marked_parts(&self) -> Option<Vec<(String, String)>> {
        if !self.reading.contains(SPLIT) && !self.surface.contains(SPLIT) {
            return None;
        }
        let readings = self.reading.split(SPLIT);
        let surfaces = self.surface.split(SPLIT);
        Some(
            readings
                .map(str::to_owned)
                .zip(surfaces.map(str::to_owned))
                .collect(),
        )
    }
    /// Why this entry cannot be saved, if it cannot.
    pub fn problem(&self) -> Option<&'static str> {
        let invalid = |text: &str| text.chars().any(|ch| ch.is_control());
        if self.reading.is_empty() {
            Some("読みが空です")
        } else if self.reading.chars().any(char::is_whitespace) || invalid(&self.reading) {
            Some("読みに空白や制御文字は使えません")
        } else if self.surface.is_empty() {
            Some("表記が空です")
        } else if invalid(&self.surface) || invalid(&self.comment) {
            Some("改行やタブなどの制御文字は使えません")
        } else if self.reading.matches(SPLIT).count() != self.surface.matches(SPLIT).count() {
            Some("区切り「|」の数が読みと表記で違います")
        } else if self.reading.split(SPLIT).any(str::is_empty)
            || self.surface.split(SPLIT).any(str::is_empty)
        {
            Some("区切り「|」の前後は空にできません")
        } else if self.reading.len() > 4096 || self.surface.len() > 4096 {
            Some("長すぎます")
        } else {
            None
        }
    }
}

/// Reads a user dictionary file. A missing file is empty; damaged lines are
/// skipped and counted.
pub fn read(path: &Path) -> Result<(Vec<Entry>, usize), String> {
    match fs::read(path) {
        Ok(bytes) => Ok(parse(&String::from_utf8_lossy(&bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), 0)),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Whether the file starts with the line Kakiume writes first: it is not missing, empty, broken or half written.
/// Pinohub Sync sends only such a file.
pub fn is_complete(path: &Path) -> bool {
    fs::read(path).is_ok_and(|bytes| {
        let text = bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(&bytes);
        let first = text.split(|&byte| byte == b'\n').next().unwrap_or_default();
        first.strip_suffix(b"\r").unwrap_or(first) == HEADER.as_bytes()
    })
}

fn parse(text: &str) -> (Vec<Entry>, usize) {
    let mut entries = Vec::new();
    let mut skipped = 0;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let entry = (|| {
            let fields = line.split('\t').map(unescape).collect::<Option<Vec<_>>>()?;
            if !(3..=4).contains(&fields.len()) {
                return None;
            }
            let entry = Entry {
                reading: fields[0].clone(),
                surface: fields[1].clone(),
                pos: Pos::from_label(&fields[2])?,
                comment: fields.get(3).cloned().unwrap_or_default(),
            };
            entry.problem().is_none().then_some(entry)
        })();
        match entry {
            Some(entry) => entries.push(entry),
            None => skipped += 1,
        }
    }
    (entries, skipped)
}

/// Replaces the file atomically, so a reading process sees the old or the new list.
pub fn write(path: &Path, entries: &[Entry]) -> Result<(), String> {
    if let Some(problem) = entries.iter().find_map(Entry::problem) {
        return Err(problem.into());
    }
    let mut text = String::from(HEADER);
    text.push('\n');
    for entry in entries {
        let fields = [
            entry.reading.as_str(),
            &entry.surface,
            entry.pos.label(),
            &entry.comment,
        ];
        text.push_str(&fields.map(escape).join("\t"));
        text.push('\n');
    }
    let error = |error: std::io::Error| format!("{}: {error}", path.display());
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(error)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(temporary);
    fs::write(&temporary, text).map_err(error)?;
    fs::rename(&temporary, path).map_err(|e| {
        let _ = fs::remove_file(&temporary);
        error(e)
    })
}

/// User words as lattice arcs, resolved against one dictionary.
#[derive(Debug, Default)]
pub(crate) struct Words {
    entries: HashMap<String, Vec<Word>>,
    // Second parts of registered words, by the first part (reading, surface).
    following: HashMap<(String, String), Vec<Follower>>,
    pub(crate) max_reading: usize,
    /// `user_dictionary.zenz_margin`.
    pub(crate) guard_margin: f32,
}

/// The rest of a registered word, applied when its first part is the clause
/// right before the searched reading.
#[derive(Debug)]
pub(crate) struct Follower {
    pub(crate) reading: String,
    pub(crate) word: Word,
}

impl Words {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn get(&self, reading: &str) -> &[Word] {
        self.entries.get(reading).map_or(&[], Vec::as_slice)
    }

    /// `get`, and for kanji typed without a reading, the words registered under
    /// a kana reading of them that keep the kanji.
    pub(crate) fn lookup(&self, dict: &Dictionary, reading: &str) -> Cow<'_, [Word]> {
        let typed = self.get(reading);
        if self.entries.is_empty() || !crate::kanji::has_kanji(reading) {
            return Cow::Borrowed(typed);
        }
        let mut registered: Vec<_> = self.entries.iter().collect();
        registered.sort_unstable_by(|a, b| a.0.cmp(b.0));
        let mut words = typed.to_vec();
        for (spoken, found) in registered {
            words.extend(
                found
                    .iter()
                    .filter(|word| dict.kanji_reads(reading, spoken, &word.surface))
                    .cloned(),
            );
        }
        Cow::Owned(words)
    }

    /// Second parts of registered words whose first part is this clause.
    pub(crate) fn following(&self, reading: &str, surface: &str) -> &[Follower] {
        self.following
            .get(&(reading.to_owned(), surface.to_owned()))
            .map_or(&[], Vec::as_slice)
    }

    /// Bonus subtracted from the cost of a word right after its registered first part.
    pub(crate) const PAIR_BONUS: i64 = PAIR_LEAD as i64 - LEAD as i64;

    // Splits one registered word into its first part and the rest. The marks
    // the user wrote win; otherwise the first part is the longest dictionary
    // (or other registered) word that starts both the reading and the surface.
    fn split(
        dict: &Dictionary,
        entries: &[Entry],
        index: usize,
    ) -> Option<((String, String), (String, String))> {
        let entry = &entries[index];
        if let Some(mut parts) = entry.marked_parts() {
            if parts.len() < 2 {
                return None;
            }
            let first = parts.remove(0);
            let rest = parts
                .iter()
                .fold((String::new(), String::new()), |mut acc, part| {
                    acc.0.push_str(&part.0);
                    acc.1.push_str(&part.1);
                    acc
                });
            return Some((first, rest));
        }
        let reading = &entry.reading;
        let surface = &entry.surface;
        let known = |part_reading: &str, part_surface: &str| {
            dict.get_words(part_reading)
                .iter()
                .any(|word| word.surface == part_surface)
                || entries.iter().enumerate().any(|(other, entry)| {
                    other != index && entry.reading == part_reading && entry.surface == part_surface
                })
        };
        // The first part must be at least two characters long.
        let cuts: Vec<usize> = reading.char_indices().map(|(at, _)| at).collect();
        for &cut in cuts.iter().skip(2).rev() {
            if reading[cut..].chars().count() < 1 {
                continue;
            }
            let first_reading = &reading[..cut];
            let dict_words = dict.get_words(first_reading);
            if dict_words.is_empty() {
                // The first part may also be another registered word.
                for other in entries {
                    if other.reading == first_reading
                        && surface.len() > other.surface.len()
                        && surface.starts_with(&other.surface)
                        && known(first_reading, &other.surface)
                    {
                        return Some((
                            (first_reading.to_owned(), other.surface.clone()),
                            (
                                reading[cut..].to_owned(),
                                surface[other.surface.len()..].to_owned(),
                            ),
                        ));
                    }
                }
                continue;
            }
            let mut found: Option<&str> = None;
            for word in dict_words.iter() {
                if surface.len() > word.surface.len()
                    && surface.starts_with(&word.surface)
                    && found.is_none_or(|best| word.surface.len() > best.len())
                {
                    found = Some(&word.surface);
                }
            }
            if let Some(first_surface) = found {
                return Some((
                    (first_reading.to_owned(), first_surface.to_owned()),
                    (
                        reading[cut..].to_owned(),
                        surface[first_surface.len()..].to_owned(),
                    ),
                ));
            }
        }
        None
    }

    // Words whose part of speech the dictionary lacks are left out, with a warning.
    fn build(dict: &Dictionary, entries: &[Entry]) -> (Self, Option<String>) {
        let mut words = Self::default();
        let mut missing = false;
        for (index, entry) in entries.iter().enumerate() {
            // Tables built before 名詞サ変 existed lack it: the word is a plain
            // noun until the table is rebuilt (`kakiume-dict add-pos`).
            let ids = dict.pos_ids(entry.pos.class()).or_else(|| {
                (entry.pos == Pos::SahenNoun)
                    .then(|| dict.pos_ids(Pos::Noun.class()))
                    .flatten()
            });
            let Some((left, right)) = ids else {
                missing = true;
                continue;
            };
            let reading = entry.plain_reading();
            let surface = entry.plain_surface();
            let (base, lead) = if entry.pos == Pos::Abbreviation {
                (ABBREVIATION_COST, ABBREVIATION_LEAD)
            } else {
                (BASE_COST, LEAD)
            };
            let cheapest = |reading: &str| {
                dict.get_words(reading)
                    .iter()
                    .map(|word| word.cost)
                    .min()
            };
            let cost =
                cheapest(&reading).map_or(base, |known| base.min(known.saturating_sub(lead)));
            let list = words.entries.entry(reading.clone()).or_default();
            if !list.iter().any(|word| word.surface == surface) {
                words.max_reading = words.max_reading.max(reading.len());
                list.push(Word {
                    surface: surface.clone(),
                    left,
                    right,
                    cost,
                });
            }
            // Every marked part is a word of its own (互変|異性|体): offered for
            // its reading, though after the dictionary's own best word.
            if let Some(parts) = entry.marked_parts().filter(|parts| parts.len() > 1) {
                for (part_reading, part_surface) in parts {
                    let known = dict
                        .get_words(&part_reading)
                        .iter()
                        .any(|word| word.surface == part_surface);
                    let list = words.entries.entry(part_reading.clone()).or_default();
                    if known || list.iter().any(|word| word.surface == part_surface) {
                        continue;
                    }
                    let cost = cheapest(&part_reading)
                        .map_or(base, |known| base.min(known.saturating_add(PART_LAG)));
                    words.max_reading = words.max_reading.max(part_reading.len());
                    list.push(Word {
                        surface: part_surface,
                        left,
                        right,
                        cost,
                    });
                }
            }
            // The second part ranks first right after the first part.
            if entry.pos != Pos::Abbreviation {
                if let Some((first, rest)) = Self::split(dict, entries, index) {
                    let cost = cheapest(&rest.0)
                        .map_or(base, |known| base.min(known.saturating_sub(PAIR_LEAD)));
                    words.max_reading = words.max_reading.max(rest.0.len());
                    let list = words.following.entry(first).or_default();
                    if !list
                        .iter()
                        .any(|f| f.reading == rest.0 && f.word.surface == rest.1)
                    {
                        list.push(Follower {
                            reading: rest.0,
                            word: Word {
                                surface: rest.1,
                                left,
                                right,
                                cost,
                            },
                        });
                    }
                }
            }
        }
        let warning = missing.then(|| {
            "user dictionary: the dictionary has no part-of-speech table for some words; \
             add it with `kakiume-dict add-pos` (docs/tool.md)"
                .to_owned()
        });
        (words, warning)
    }
}

#[derive(Default)]
struct State {
    // Size and modification time of the file last read.
    stamp: Option<(u64, Option<SystemTime>)>,
    words: Arc<Words>,
}

pub struct Store {
    path: PathBuf,
    /// The settings folder, when the file may move in it while this process runs.
    folder: Option<PathBuf>,
    guard_margin: f32,
    state: Mutex<State>,
}
impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}
impl Store {
    /// The file is read by the first `refresh`.
    pub(crate) fn new(path: PathBuf, guard_margin: f32) -> Self {
        Self {
            path,
            folder: None,
            guard_margin,
            state: Mutex::default(),
        }
    }

    /// Follows the file when it moves within the settings folder `folder`.
    pub(crate) fn in_folder(mut self, folder: &Path) -> Self {
        self.folder = Some(folder.to_owned());
        self
    }

    /// Whether `other` reads the same file in the same way.
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        (&self.path, &self.folder, self.guard_margin)
            == (&other.path, &other.folder, other.guard_margin)
    }

    pub(crate) fn words(&self) -> Arc<Words> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .words
            .clone()
    }

    /// Re-reads the file if it changed since the last read.
    pub(crate) fn refresh(&self, dict: Option<&Dictionary>) -> Result<(), String> {
        let path = match &self.folder {
            Some(folder) => crate::layout::current(&self.path, folder),
            None => self.path.clone(),
        };
        let stamp = match fs::metadata(&path) {
            Ok(meta) => Some((meta.len(), meta.modified().ok())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.stamp == stamp && stamp.is_some() {
            return Ok(());
        }
        state.stamp = stamp;
        let (entries, _) = read(&path)?;
        let (mut words, warning) = match dict {
            Some(dict) if !entries.is_empty() => Words::build(dict, &entries),
            _ => (Words::default(), None),
        };
        words.guard_margin = self.guard_margin;
        state.words = Arc::new(words);
        warning.map_or(Ok(()), Err)
    }
}
