//! User dictionary: words the user registers (with the kakiume tool), kept in a
//! TSV file next to settings.lua. Every process re-reads the file when a new
//! input session starts and it has changed. The words join the dictionary
//! lattice with the context IDs of their part of speech.
use crate::dictionary::{Dictionary, Word};
use crate::learning::{escape, unescape};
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

/// Parts of speech of a user word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pos {
    Noun,
    ProperNoun,
    PersonName,
    PlaceName,
    /// A short reading for a longer text (よろ → よろしくお願いします).
    Abbreviation,
}
impl Pos {
    pub const ALL: [Pos; 5] = [
        Pos::Noun,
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
    pub(crate) max_reading: usize,
}
impl Words {
    pub(crate) fn get(&self, reading: &str) -> &[Word] {
        self.entries.get(reading).map_or(&[], Vec::as_slice)
    }

    // Words whose part of speech the dictionary lacks are left out, with a warning.
    fn build(dict: &Dictionary, entries: &[Entry]) -> (Self, Option<String>) {
        let mut words = Self::default();
        let mut missing = false;
        for entry in entries {
            let Some((left, right)) = dict.pos_ids(entry.pos.class()) else {
                missing = true;
                continue;
            };
            let known = dict
                .words
                .get(&entry.reading)
                .and_then(|known| known.iter().map(|word| word.cost).min());
            let (base, lead) = if entry.pos == Pos::Abbreviation {
                (ABBREVIATION_COST, ABBREVIATION_LEAD)
            } else {
                (BASE_COST, LEAD)
            };
            let cost = known.map_or(base, |known| base.min(known.saturating_sub(lead)));
            let list = words.entries.entry(entry.reading.clone()).or_default();
            if list.iter().any(|word| word.surface == entry.surface) {
                continue;
            }
            words.max_reading = words.max_reading.max(entry.reading.len());
            list.push(Word {
                surface: entry.surface.clone(),
                left,
                right,
                cost,
            });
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
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            state: Mutex::default(),
        }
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
        let stamp = match fs::metadata(&self.path) {
            Ok(meta) => Some((meta.len(), meta.modified().ok())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("{}: {error}", self.path.display())),
        };
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.stamp == stamp && stamp.is_some() {
            return Ok(());
        }
        state.stamp = stamp;
        let (entries, _) = read(&self.path)?;
        let (words, warning) = match dict {
            Some(dict) if !entries.is_empty() => Words::build(dict, &entries),
            _ => (Words::default(), None),
        };
        state.words = Arc::new(words);
        warning.map_or(Ok(()), Err)
    }
}
