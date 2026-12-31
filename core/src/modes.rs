//! Dictionary modes (`special-characters/*.tsv` and `modes` in settings.jsonc): while a mode is
//! on, only its dictionaries convert. A table whose readings are letters and symbols is typed as
//! it is and looked up here; other dictionaries (`.kdict`, kana readings) go through the normal
//! conversion with the mode's own settings (`config::mode_settings`). See docs/modes.md.
use crate::bundled_tables::{math_is_greek_math, GREEK_MATH, MATH};
use crate::config::{self, Command, Settings};
use crate::learning::{escape, unescape};
use crate::{last_error, layout, neural, KakiumeContext};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// The folder of the mode tables, beside settings.jsonc.
pub const MODE_TABLE_DIR: &str = "special-characters";
const LEARNING_FILE: &str = "mode_learning.tsv";
const LEARNING_HEADER: &str = "# kakiume-mode-learning 1";
/// How long after the last key the rest of an auto-committed reading is still expected.
const SWALLOW_TIME: Duration = Duration::from_secs(2);
/// Candidates listed while typing.
const TYPING_CANDIDATES: usize = 9;

/// How the case of a typed letter must match the reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaseRule {
    /// Either case matches.
    Ignore,
    /// A typed upper case letter matches only upper case; lower case matches either.
    Upper,
    #[default]
    Exact,
}

impl CaseRule {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "ignore" => Some(Self::Ignore),
            "upper" => Some(Self::Upper),
            "exact" => Some(Self::Exact),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ignore => "ignore",
            Self::Upper => "upper",
            Self::Exact => "exact",
        }
    }

    fn matches(self, typed: char, reading: char) -> bool {
        match self {
            Self::Exact => typed == reading,
            Self::Upper if typed.is_uppercase() => typed == reading,
            _ => typed.to_lowercase().eq(reading.to_lowercase()),
        }
    }

    // What is left of `reading` after `typed`, if the reading starts with it.
    fn rest<'a>(self, reading: &'a str, typed: &str) -> Option<&'a str> {
        let mut rest = reading.chars();
        for ch in typed.chars() {
            if !self.matches(ch, rest.next()?) {
                return None;
            }
        }
        Some(rest.as_str())
    }
}

/// The options every mode has (`mode_options`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeOptions {
    /// Commit as soon as one candidate is left.
    pub auto_commit: bool,
    pub case: CaseRule,
}

/// One entry of `modes`; `None` follows `mode_options`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModeEntry {
    /// Tables and dictionaries; `None`: `special-characters/<name>.tsv`.
    pub files: Option<Vec<String>>,
    pub auto_commit: Option<bool>,
    pub case: Option<CaseRule>,
}

/// `mode_options` and `modes` of a settings.jsonc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModesConfig {
    pub defaults: ModeOptions,
    pub modes: BTreeMap<String, ModeEntry>,
}

impl ModesConfig {
    fn options(&self, name: &str) -> ModeOptions {
        let entry = self.modes.get(name);
        ModeOptions {
            auto_commit: entry
                .and_then(|entry| entry.auto_commit)
                .unwrap_or(self.defaults.auto_commit),
            case: entry
                .and_then(|entry| entry.case)
                .unwrap_or(self.defaults.case),
        }
    }

    /// Once `math` is an old name of `greek_math` ([`crate::math_is_greek_math`]): what the settings say of `math`
    /// applies to `greek_math` where they say nothing of that.
    pub fn merge_math(&mut self) {
        let Some(math) = self.modes.remove(MATH) else {
            return;
        };
        if math.auto_commit.is_none() && math.case.is_none() {
            return;
        }
        let greek = self.modes.entry(GREEK_MATH.to_owned()).or_default();
        greek.auto_commit = greek.auto_commit.or(math.auto_commit);
        greek.case = greek.case.or(math.case);
    }
}

/// Why `name` cannot be a mode's name (it is also a file name), if it cannot.
pub fn mode_name_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("名前を入力してください")
    } else if name.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        Some("名前に空白は使えません")
    } else if name.chars().any(|ch| "<>:\"/\\|?*#".contains(ch)) {
        Some("名前に < > : \" / \\ | ? * # は使えません")
    } else if name.starts_with('.') {
        Some("名前の先頭に . は使えません")
    } else {
        None
    }
}

/// Reads `mode_options` and `modes` from the settings.
pub fn modes_config(settings: &serde_json::Value) -> Result<ModesConfig, String> {
    use serde_json::Value as Json;
    let options = |value: &serde_json::Map<String, Json>,
                   at: &str,
                   extra: Option<&str>|
     -> Result<(Option<bool>, Option<CaseRule>), String> {
        if let Some(key) = value
            .keys()
            .find(|key| *key != "auto_commit" && *key != "case" && Some(key.as_str()) != extra)
        {
            return Err(format!("unknown field {key:?} in {at}"));
        }
        let auto_commit = match value.get("auto_commit") {
            None | Some(Json::Null) => None,
            Some(Json::Bool(value)) => Some(*value),
            _ => return Err(format!("{at}.auto_commit must be a boolean")),
        };
        let case = match value.get("case") {
            None | Some(Json::Null) => None,
            Some(value) => Some(
                value
                    .as_str()
                    .and_then(CaseRule::parse)
                    .ok_or_else(|| format!("{at}.case must be ignore, upper or exact"))?,
            ),
        };
        Ok((auto_commit, case))
    };
    let mut config = ModesConfig::default();
    match settings.get("mode_options") {
        None | Some(Json::Null) => (),
        Some(Json::Object(value)) => {
            let (auto_commit, case) = options(value, "mode_options", None)?;
            config.defaults = ModeOptions {
                auto_commit: auto_commit.unwrap_or_default(),
                case: case.unwrap_or_default(),
            };
        }
        _ => return Err("mode_options must be an object".into()),
    }
    match settings.get("modes") {
        None | Some(Json::Null) => (),
        Some(Json::Object(modes)) => {
            for (name, value) in modes {
                if let Some(problem) = mode_name_problem(name) {
                    return Err(format!("modes: {name:?}: {problem}"));
                }
                let at = format!("modes.{name}");
                let Json::Object(value) = value else {
                    return Err(format!("{at} must be an object"));
                };
                let (auto_commit, case) = options(value, &at, Some("files"))?;
                let files = match value.get("files") {
                    None | Some(Json::Null) => None,
                    Some(Json::Array(items)) => Some(
                        items
                            .iter()
                            .map(|item| {
                                item.as_str()
                                    .filter(|path| !path.is_empty())
                                    .map(str::to_owned)
                                    .ok_or_else(|| format!("{at}.files must list paths"))
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                    ),
                    _ => return Err(format!("{at}.files must be a list")),
                };
                config.modes.insert(
                    name.clone(),
                    ModeEntry {
                        files,
                        auto_commit,
                        case,
                    },
                );
            }
        }
        _ => return Err("modes must be an object".into()),
    }
    Ok(config)
}

/// The rows `(reading, surface)` of a mode table and the numbers of the lines that are not rows.
/// Lines are `reading<TAB>surface`; without a TAB, the first blank separates them.
pub fn parse_mode_table(text: &str) -> (Vec<(String, String)>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.strip_prefix('\u{feff}').unwrap_or(line);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let fields = match line.split_once('\t') {
            Some((reading, rest)) => Some((
                reading.trim(),
                rest.split('\t').next().unwrap_or_default().trim(),
            )),
            None => trimmed
                .split_once(char::is_whitespace)
                .map(|(reading, surface)| (reading, surface.trim())),
        };
        match fields {
            Some((reading, surface))
                if !reading.is_empty()
                    && !surface.is_empty()
                    && !reading
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_control())
                    && !surface.chars().any(char::is_control) =>
            {
                rows.push((reading.to_owned(), surface.to_owned()));
            }
            _ => bad.push(number + 1),
        }
    }
    (rows, bad)
}

/// The bundled tables: the mode name and the text of its file.
pub fn default_mode_tables() -> &'static [(&'static str, &'static str)] {
    &[(
        GREEK_MATH,
        include_str!("../../examples/special-characters/greek_math.tsv"),
    )]
}

#[derive(Debug, Default)]
pub(crate) struct TableData {
    rows: Vec<(String, String)>,
}

// A candidate of the typed reading.
struct Choice {
    surface: String,
    reading: String,
    exact: bool,
}

/// The input of a table mode: the typed reading and, while choosing from the list, the choice.
#[derive(Clone, Debug)]
pub(crate) struct TableInput {
    data: Arc<TableData>,
    options: ModeOptions,
    /// A name the mode had before: what was committed under it counts too.
    old_name: Option<&'static str>,
    pub(crate) typed: String,
    selected: Option<usize>,
}

/// The mode that is on.
#[derive(Clone, Debug)]
pub(crate) struct Active {
    pub(crate) name: String,
    /// The name as the adapters show it.
    pub(crate) label: CString,
    pub(crate) once: bool,
    /// Typed with a held key (`default {mode = ...}`): ends at the first thing typed without it.
    pub(crate) held: bool,
    /// Entered while Japanese input was off: leaving turns it off again.
    pub(crate) restore_off: bool,
    /// `None`: a conversion mode, running with its own settings.
    pub(crate) table: Option<TableInput>,
}

/// The rest of the readings of an auto-committed candidate: typing it writes nothing.
#[derive(Clone, Debug)]
pub(crate) struct Swallow {
    rests: Vec<String>,
    case: CaseRule,
    until: Instant,
}

impl Swallow {
    pub(crate) fn expired(&self) -> bool {
        Instant::now() > self.until
    }

    fn accepts(&self, ch: char) -> bool {
        self.rests.iter().any(|rest| {
            rest.chars()
                .next()
                .is_some_and(|first| self.case.matches(ch, first))
        })
    }

    // Takes `ch` if one of the readings goes on with it.
    fn eat(&mut self, ch: char) -> bool {
        let case = self.case;
        let next: Vec<String> = self
            .rests
            .iter()
            .filter_map(|rest| {
                let mut left = rest.chars();
                left.next()
                    .filter(|&first| case.matches(ch, first))
                    .map(|_| left.as_str().to_owned())
            })
            .collect();
        if next.is_empty() {
            return false;
        }
        self.rests = next;
        self.rests.retain(|rest| !rest.is_empty());
        self.until = Instant::now() + SWALLOW_TIME;
        true
    }
}

/// The character a key types in a mode (and in the rest of an auto-committed reading): the letter
/// in the case Shift gives, or the symbol of the layout. `None` for shortcuts and other keys.
pub(crate) fn key_char(key: u32, mask: u32) -> Option<char> {
    if mask & (config::CTRL | config::ALT | config::WIN) != 0 && !crate::typing_symbol(key, mask) {
        return None;
    }
    let ch = char::from_u32(key).filter(|ch| !ch.is_control())?;
    Some(if !ch.is_ascii_alphabetic() {
        ch
    } else if mask & config::SHIFT != 0 {
        ch.to_ascii_uppercase()
    } else {
        ch.to_ascii_lowercase()
    })
}

enum Loaded {
    Table(Arc<TableData>, ModeOptions, Option<&'static str>),
    Dictionary(Arc<Settings>),
}

type Stamp = (PathBuf, u64, Option<SystemTime>);

/// The modes of a settings.jsonc, shared by every context using it.
#[derive(Debug)]
pub(crate) struct Modes {
    settings_path: PathBuf,
    base: PathBuf,
    /// As loaded at start; used while the file cannot be read.
    config: ModesConfig,
    store: Option<Arc<ModeStore>>,
    // The settings of conversion modes, kept while their files are unchanged.
    cache: Mutex<HashMap<String, (Vec<Stamp>, Arc<Settings>)>>,
}

impl Modes {
    pub(crate) fn new(
        settings_path: &Path,
        base: &Path,
        config: ModesConfig,
        learning: bool,
    ) -> Self {
        Self {
            settings_path: settings_path.to_owned(),
            base: base.to_owned(),
            config,
            store: learning.then(|| Arc::new(ModeStore::new(base))),
            cache: Mutex::default(),
        }
    }

    // Changes made with the tool apply when a mode is entered the next time.
    fn current_config(&self) -> ModesConfig {
        config::settings_value(&self.settings_path)
            .and_then(|value| modes_config(&value))
            .unwrap_or_else(|_| self.config.clone())
    }

    // The name the mode `name` goes by now.
    fn canonical<'a>(&self, name: &'a str) -> &'a str {
        if name == MATH && math_is_greek_math(&self.base, &self.current_config()) {
            GREEK_MATH
        } else {
            name
        }
    }

    // The error is the message shown beside the caret.
    fn load(&self, name: &str, settings: &Settings) -> Result<Loaded, String> {
        let missing = || format!("モード「{name}」の辞書がありません");
        let unreadable = || format!("モード「{name}」の辞書を読めません");
        if mode_name_problem(name).is_some() {
            return Err(missing());
        }
        let mut config = self.current_config();
        let old_name = (name == GREEK_MATH && math_is_greek_math(&self.base, &config)).then(|| {
            config.merge_math();
            MATH
        });
        let files: Vec<PathBuf> = match config.modes.get(name).and_then(|mode| mode.files.as_ref()) {
            Some(files) => files
                .iter()
                .map(|file| config::resolve(file, &self.base))
                .collect::<Result<_, _>>()
                .map_err(|_| missing())?,
            None => vec![layout::user_path(&self.base, format!("{MODE_TABLE_DIR}/{name}.tsv"))],
        };
        if files.is_empty() || files.iter().any(|file| !file.is_file()) {
            return Err(missing());
        }
        let compiled = |file: &Path| {
            file.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("kdict"))
        };
        if !files.iter().any(|file| compiled(file)) {
            let mut rows = Vec::new();
            for file in &files {
                let text = fs::read_to_string(file).map_err(|_| unreadable())?;
                rows.extend(parse_mode_table(&text).0);
            }
            if !rows
                .iter()
                .any(|(reading, _)| config::contains_japanese(reading))
            {
                if rows.is_empty() {
                    return Err(format!("モード「{name}」の表が空です"));
                }
                return Ok(Loaded::Table(
                    Arc::new(TableData { rows }),
                    config.options(name),
                    old_name,
                ));
            }
        }
        let mut stamps = Vec::new();
        for file in &files {
            let metadata = fs::metadata(file).map_err(|_| unreadable())?;
            stamps.push((file.clone(), metadata.len(), metadata.modified().ok()));
        }
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        if let Some((known, mode)) = cache.get(name) {
            if *known == stamps {
                return Ok(Loaded::Dictionary(mode.clone()));
            }
        }
        for file in files.iter().filter(|file| !compiled(file)) {
            crate::Dictionary::validate_custom_tsv(file).map_err(|error| {
                last_error(&error);
                unreadable()
            })?;
        }
        let mode = Arc::new(config::mode_settings(settings, &files));
        cache.insert(name.to_owned(), (stamps, mode.clone()));
        Ok(Loaded::Dictionary(mode))
    }
}

#[derive(Debug, Default)]
struct Counts {
    stamp: Option<(u64, Option<SystemTime>)>,
    seen: HashSet<String>,
    // Commits by (mode, reading, surface) and by (mode, surface).
    words: HashMap<(String, String, String), u32>,
    surfaces: HashMap<(String, String), u32>,
    next_id: u64,
}

impl Counts {
    fn add(&mut self, mode: &str, reading: &str, surface: &str) {
        *self
            .words
            .entry((mode.to_owned(), reading.to_owned(), surface.to_owned()))
            .or_default() += 1;
        *self
            .surfaces
            .entry((mode.to_owned(), surface.to_owned()))
            .or_default() += 1;
    }
}

/// What was committed in modes: `mode_learning.tsv`, one line per commit, only ever appended
/// (several processes write it at once, and merging the lines of two files loses nothing).
#[derive(Debug)]
pub(crate) struct ModeStore {
    /// The settings folder: the file may move in it while this process runs.
    folder: PathBuf,
    state: Mutex<Counts>,
}

impl ModeStore {
    fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            state: Mutex::default(),
        }
    }

    fn path(&self) -> PathBuf {
        layout::app_path(&self.folder, LEARNING_FILE)
    }

    fn lock(&self) -> MutexGuard<'_, Counts> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    // Reads the file again if another process changed it.
    fn refresh(&self) {
        let mut state = self.lock();
        let path = self.path();
        let Ok(metadata) = fs::metadata(&path) else {
            let next_id = state.next_id;
            *state = Counts {
                next_id,
                ..Counts::default()
            };
            return;
        };
        let stamp = Some((metadata.len(), metadata.modified().ok()));
        if state.stamp == stamp {
            return;
        }
        let Ok(data) = fs::read(&path) else {
            return;
        };
        *state = Counts {
            next_id: state.next_id,
            stamp,
            ..Counts::default()
        };
        // A trailing line without a newline is still being written.
        let end = data.iter().rposition(|&byte| byte == b'\n').unwrap_or(0);
        for line in data[..end].split(|&byte| byte == b'\n') {
            let Ok(line) = std::str::from_utf8(line) else {
                continue;
            };
            let line = line.trim_end_matches('\r');
            if line.starts_with('#') {
                continue;
            }
            let Some(fields) = line.split('\t').map(unescape).collect::<Option<Vec<_>>>() else {
                continue;
            };
            let [id, mode, reading, surface] = fields.as_slice() else {
                continue;
            };
            if state.seen.insert(id.clone()) {
                state.add(mode, reading, surface);
            }
        }
    }

    fn record(&self, mode: &str, words: &[(String, String)]) -> Result<(), String> {
        if words.is_empty() {
            return Ok(());
        }
        let mut state = self.lock();
        let mut lines = String::new();
        for (reading, surface) in words {
            state.next_id += 1;
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos());
            let id = format!("{:x}-{nanos:x}-{:x}", std::process::id(), state.next_id);
            lines.push_str(&format!(
                "{id}\t{}\t{}\t{}\n",
                escape(mode),
                escape(reading),
                escape(surface)
            ));
            state.seen.insert(id);
            state.add(mode, reading, surface);
        }
        let path = self.path();
        let error = |error: std::io::Error| format!("{}: {error}", path.display());
        let mut options = OpenOptions::new();
        options.read(true).append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path).map_err(error)?;
        let mut data = String::new();
        if file.metadata().map_err(error)?.len() == 0 {
            data.push_str(LEARNING_HEADER);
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
        data.push_str(&lines);
        // One append-mode write per commit; concurrent processes do not interleave.
        file.write_all(data.as_bytes()).map_err(error)
    }

    fn surface_count(&self, mode: &str, surface: &str) -> u32 {
        self.lock()
            .surfaces
            .get(&(mode.to_owned(), surface.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    fn word_count(&self, mode: &str, reading: &str, surface: &str) -> u32 {
        self.lock()
            .words
            .get(&(mode.to_owned(), reading.to_owned(), surface.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    // The most used of the surfaces of a reading that are `listed` (the first in order when
    // several are).
    fn preferred(&self, mode: &str, reading: &str, listed: impl Fn(&str) -> bool) -> Option<String> {
        self.lock()
            .words
            .iter()
            .filter(|((m, r, surface), _)| m == mode && r == reading && listed(surface))
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0 .2.cmp(&a.0 .2)))
            .map(|((_, _, surface), _)| surface.clone())
    }
}

impl KakiumeContext {
    fn mode_store(&self) -> Option<&Arc<ModeStore>> {
        self.base_settings.modes.as_ref()?.store.as_ref()
    }

    pub(crate) fn table_input(&self) -> Option<&TableInput> {
        self.mode.as_ref()?.table.as_ref()
    }

    fn table_input_mut(&mut self) -> Option<&mut TableInput> {
        self.mode.as_mut()?.table.as_mut()
    }

    pub(crate) fn table_active(&self) -> bool {
        self.table_input().is_some()
    }

    pub(crate) fn table_composing(&self) -> bool {
        self.table_input()
            .is_some_and(|table| !table.typed.is_empty())
    }

    pub(crate) fn table_converting(&self) -> bool {
        self.table_input()
            .is_some_and(|table| table.selected.is_some())
    }

    /// Whether anything is being typed or converted.
    pub(crate) fn composing(&self) -> bool {
        self.in_conversion()
            || !self.raw.is_empty()
            || !self.kana.is_empty()
            || self.table_composing()
    }

    // The candidates of the typed reading: exact matches, then longer readings; each group by
    // use, then in table order.
    fn table_choices(&self) -> Vec<Choice> {
        let Some(mode) = &self.mode else {
            return Vec::new();
        };
        let Some(table) = mode.table.as_ref().filter(|table| !table.typed.is_empty()) else {
            return Vec::new();
        };
        let mut found: Vec<(Choice, usize)> = Vec::new();
        let mut at: HashMap<&str, usize> = HashMap::new();
        for (row, (reading, surface)) in table.data.rows.iter().enumerate() {
            let Some(rest) = table.options.case.rest(reading, &table.typed) else {
                continue;
            };
            let choice = Choice {
                surface: surface.clone(),
                reading: reading.clone(),
                exact: rest.is_empty(),
            };
            match at.get(surface.as_str()) {
                Some(&index) => {
                    if choice.exact && !found[index].0.exact {
                        found[index] = (choice, row);
                    }
                }
                None => {
                    at.insert(surface, found.len());
                    found.push((choice, row));
                }
            }
        }
        let store = self.mode_store();
        found.sort_by_cached_key(|(choice, row)| {
            let used = store.map_or(0, |store| {
                [Some(mode.name.as_str()), table.old_name]
                    .into_iter()
                    .flatten()
                    .map(|name| store.surface_count(name, &choice.surface))
                    .sum::<u32>()
            });
            (!choice.exact, std::cmp::Reverse(used), *row)
        });
        found.into_iter().map(|(choice, _)| choice).collect()
    }

    /// The text a table mode shows; `None` when it has nothing typed.
    pub(crate) fn table_preedit(&self) -> Option<String> {
        let table = self.table_input().filter(|table| !table.typed.is_empty())?;
        let choices = self.table_choices();
        let choice = match table.selected {
            Some(selected) => choices.get(selected),
            None => choices.first().filter(|choice| choice.exact),
        };
        // Nothing chosen and no exact match: the reading as typed.
        Some(choice.map_or_else(|| table.typed.clone(), |choice| choice.surface.clone()))
    }

    /// The candidate list of a table mode and the highlighted entry (past the end: none).
    /// Each entry is the character and its reading.
    pub(crate) fn table_view(&self) -> Option<(Vec<(String, String)>, usize)> {
        let table = self.table_input().filter(|table| !table.typed.is_empty())?;
        let choices = self.table_choices();
        let only_shown = choices.len() == 1 && choices[0].exact;
        let mut list: Vec<(String, String)> = choices
            .into_iter()
            .map(|choice| (choice.surface, choice.reading))
            .collect();
        if let Some(selected) = table.selected {
            return Some((list, selected));
        }
        // Nothing to choose when the only candidate is what is shown.
        if only_shown {
            list.clear();
        }
        list.truncate(TYPING_CANDIDATES);
        // While typing, the first candidate is the highlighted one: `commit` writes it.
        Some((list, 0))
    }

    /// Whether candidates are listed for the reading being typed, with the list not open yet.
    pub(crate) fn table_listing(&self) -> bool {
        !self.table_converting() && self.table_view().is_some_and(|(list, _)| !list.is_empty())
    }

    fn may_learn(&self) -> bool {
        !self.sensitive
            && self
                .base_settings
                .learning
                .as_ref()
                .is_some_and(|learning| !learning.paused())
    }

    /// Records the words committed in the mode that is on.
    pub(crate) fn record_mode_words(&self, words: &[(String, String)]) {
        let (Some(mode), Some(store)) = (&self.mode, self.mode_store()) else {
            return;
        };
        if words.is_empty() || !self.may_learn() {
            return;
        }
        if let Err(error) = store.record(&mode.name, words) {
            last_error(&error);
        }
    }

    // Ends the reading being typed with `surface`; a one-commit mode ends with it.
    fn table_done(&mut self, surface: String, learned: Option<String>) -> String {
        if let Some(reading) = learned {
            self.record_mode_words(&[(reading, surface.clone())]);
        }
        if let Some(table) = self.table_input_mut() {
            table.typed.clear();
            table.selected = None;
        }
        if self.mode.as_ref().is_some_and(|mode| mode.once) {
            self.leave_mode();
        }
        surface
    }

    /// Commits the highlighted candidate of a table mode, which may be of a longer reading than
    /// the one typed; the reading as typed when there is none.
    pub(crate) fn table_commit(&mut self) -> String {
        let Some(table) = self.table_input() else {
            return String::new();
        };
        let (typed, index) = (table.typed.clone(), table.selected.unwrap_or(0));
        let mut choices = self.table_choices();
        if index < choices.len() {
            let choice = choices.swap_remove(index);
            self.table_done(choice.surface, Some(choice.reading))
        } else {
            self.table_done(typed, None)
        }
    }

    /// Whether a table mode shows the reading as typed: nothing chosen and no exact match.
    pub(crate) fn table_shows_reading(&self) -> bool {
        self.table_composing()
            && !self.table_converting()
            && !self.table_choices().first().is_some_and(|choice| choice.exact)
    }

    /// A character typed in a table mode. `false` when the mode ended before taking it (the
    /// caller then types it as without a mode).
    pub(crate) fn table_type(&mut self, ch: char, commit: &mut String) -> bool {
        if self.table_converting() {
            commit.push_str(&self.finish());
        }
        let Some(table) = self.table_input() else {
            return false;
        };
        let (case, auto_commit) = (table.options.case, table.options.auto_commit);
        let mut buffer = [0; 4];
        let start: &str = ch.encode_utf8(&mut buffer);
        if table.typed.is_empty()
            && !table
                .data
                .rows
                .iter()
                .any(|(reading, _)| case.rest(reading, start).is_some())
        {
            commit.push(ch);
            return true;
        }
        if let Some(table) = self.table_input_mut() {
            table.typed.push(ch);
        }
        if !auto_commit {
            return true;
        }
        let mut choices = self.table_choices();
        if choices.len() != 1 {
            return true;
        }
        let choice = choices.remove(0);
        let Some(table) = self.table_input() else {
            return true;
        };
        let rests: Vec<String> = table
            .data
            .rows
            .iter()
            .filter(|(_, surface)| *surface == choice.surface)
            .filter_map(|(reading, _)| case.rest(reading, &table.typed))
            .filter(|rest| !rest.is_empty())
            .map(str::to_owned)
            .collect();
        commit.push_str(&self.table_done(choice.surface, Some(choice.reading)));
        self.swallow = (!rests.is_empty()).then(|| Swallow {
            rests,
            case,
            until: Instant::now() + SWALLOW_TIME,
        });
        self.swallow_held();
        true
    }

    pub(crate) fn swallows(&self, ch: Option<char>) -> bool {
        ch.is_some_and(|ch| {
            self.swallow
                .as_ref()
                .is_some_and(|swallow| !swallow.expired() && swallow.accepts(ch))
        })
    }

    /// Takes `ch` as part of the rest of an auto-committed reading. Anything else ends it.
    pub(crate) fn swallow_char(&mut self, ch: char) -> bool {
        let Some(mut swallow) = self.swallow.take() else {
            return false;
        };
        if swallow.expired() || !swallow.eat(ch) {
            return false;
        }
        self.swallow = (!swallow.rests.is_empty()).then_some(swallow);
        true
    }

    // What a command does to the reading typed in a table mode; `None`: as without one.
    fn table_command(&mut self, command: Command, commit: &mut String) -> Option<bool> {
        match command {
            Command::Convert | Command::CandidateNext | Command::CandidatePrev => {
                let count = self.table_choices().len();
                let table = self.table_input_mut()?;
                if count > 0 {
                    // While typing, the highlighted place is the first candidate.
                    let at = table.selected.unwrap_or(0);
                    table.selected = Some(match command {
                        // `convert` opens the list at its top.
                        Command::Convert if table.selected.is_none() => 0,
                        Command::CandidatePrev => (at + count - 1) % count,
                        _ => (at + 1) % count,
                    });
                }
            }
            Command::Candidate(place) => {
                let count = self.table_choices().len();
                let table = self.table_input_mut()?;
                let at = crate::candidates::place_on_page(table.selected.unwrap_or(0), place);
                if at >= count {
                    return Some(false);
                }
                table.selected = Some(at);
            }
            Command::Commit => commit.push_str(&self.finish()),
            Command::DeleteChar => {
                let table = self.table_input_mut()?;
                table.selected = None;
                table.typed.pop();
            }
            Command::DeleteAll => {
                let table = self.table_input_mut()?;
                table.selected = None;
                table.typed.clear();
            }
            Command::Cancel => {
                let table = self.table_input_mut()?;
                if table.selected.take().is_none() {
                    table.typed.clear();
                }
            }
            // Nothing to apply them to; the key must not reach the application either.
            Command::SegmentShorter
            | Command::SegmentLonger
            | Command::FocusPrev
            | Command::FocusNext
            | Command::Katakana
            | Command::Hiragana
            | Command::HalfKatakana
            | Command::Alphabet
            | Command::HalfAlphabet
            | Command::ForgetCandidate
            | Command::ForgetLast
            | Command::RegisterWord => (),
            _ => return None,
        }
        Some(true)
    }

    fn commit_composing(&mut self, commit: &mut String) {
        if self.composing() {
            commit.push_str(&self.finish());
        }
    }

    /// Forgets the reading typed in a table mode.
    pub(crate) fn discard_table_input(&mut self) {
        if let Some(table) = self.table_input_mut() {
            table.typed.clear();
            table.selected = None;
        }
    }

    /// Commits and leaves a mode that was typed with a held key.
    pub(crate) fn end_held_mode(&mut self, commit: &mut String) {
        if self.mode.as_ref().is_some_and(|mode| mode.held) {
            self.commit_composing(commit);
            self.leave_mode();
        }
    }

    /// The input field lost the focus: a one-commit mode does not follow it.
    pub(crate) fn leave_field(&mut self) {
        self.swallow = None;
        self.mode_error = None;
        if !self.composing()
            && self
                .mode
                .as_ref()
                .is_some_and(|mode| mode.once || mode.held)
        {
            self.leave_mode();
        }
    }

    // The name the mode `name` goes by now.
    fn canonical_mode<'a>(&self, name: &'a str) -> &'a str {
        self.base_settings
            .modes
            .as_ref()
            .map_or(name, |modes| modes.canonical(name))
    }

    /// Whether the mode that is on is the one `name` asks for.
    pub(crate) fn mode_is(&self, name: &str) -> bool {
        self.mode
            .as_ref()
            .is_some_and(|mode| mode.name == self.canonical_mode(name))
    }

    /// The part of `execute_command` that modes change; `None`: the command runs as usual.
    pub(crate) fn mode_command(&mut self, command: Command, commit: &mut String) -> Option<bool> {
        if let Some((name, once)) = command.mode() {
            if self.mode_is(name) {
                self.commit_composing(commit);
                self.leave_mode();
            } else {
                self.enter_mode(name, once, commit);
            }
            return Some(true);
        }
        let Some(mode) = &self.mode else {
            return (command == Command::ModeOff).then_some(false);
        };
        let once = mode.once;
        match command {
            Command::ModeOff => {
                self.commit_composing(commit);
                self.leave_mode();
            }
            Command::ImeOn => {
                self.commit_composing(commit);
                self.leave_mode();
                self.ime_enabled = true;
                self.settings.preload_async();
                self.neural.warm_up(&self.settings);
            }
            Command::ImeOff => {
                self.discard();
                self.leave_mode();
                self.ime_enabled = false;
            }
            Command::DeleteAll | Command::Cancel if once && !self.composing() => self.leave_mode(),
            _ if self.table_composing() => return self.table_command(command, commit),
            _ => return None,
        }
        Some(true)
    }

    /// Enters a mode, committing what is being typed. `false` (and a message beside the caret)
    /// when its dictionaries cannot be used; nothing changes then.
    pub(crate) fn enter_mode(&mut self, name: &str, once: bool, commit: &mut String) -> bool {
        let name = self.canonical_mode(name);
        let loaded = match &self.base_settings.modes {
            Some(modes) => modes.load(name, &self.base_settings),
            None => Err(format!("モード「{name}」の辞書がありません")),
        };
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(message) => {
                self.mode_error = CString::new(message.replace('\0', "")).ok();
                return false;
            }
        };
        self.commit_composing(commit);
        self.leave_mode();
        self.swallow = None;
        if let Some(store) = self.mode_store() {
            store.refresh();
        }
        let restore_off = !self.ime_enabled;
        self.ime_enabled = true;
        let table = match loaded {
            Loaded::Table(data, options, old_name) => Some(TableInput {
                data,
                options,
                old_name,
                typed: String::new(),
                selected: None,
            }),
            Loaded::Dictionary(settings) => {
                self.settings = settings;
                // A client keeps the worker of the settings it first worked for.
                self.neural = neural::Client::default();
                self.settings.preload_async();
                None
            }
        };
        self.mode = Some(Active {
            name: name.to_owned(),
            label: CString::new(name.replace('\0', "")).unwrap_or_default(),
            once,
            held: false,
            restore_off,
            table,
        });
        true
    }

    /// Leaves the mode that is on; what was being typed must have been committed or discarded.
    pub(crate) fn leave_mode(&mut self) {
        let Some(mode) = self.mode.take() else {
            return;
        };
        if mode.table.is_none() {
            self.settings = self.base_settings.clone();
            self.neural = neural::Client::default();
            self.live_preview = None;
            self.conversion_layout = None;
            self.pending_conversion = None;
        }
        if mode.restore_off {
            self.ime_enabled = false;
        }
    }

    // In a conversion mode, a choice made before comes first.
    pub(crate) fn rank_by_mode(&self, reading: &str, candidates: &mut [String]) {
        let (Some(mode), Some(store)) = (&self.mode, self.mode_store()) else {
            return;
        };
        if mode.table.is_none() {
            candidates.sort_by_cached_key(|surface| {
                std::cmp::Reverse(store.word_count(&mode.name, reading, surface))
            });
        }
    }

    pub(crate) fn mode_preferred(&self, reading: &str) -> Option<String> {
        let mode = self.mode.as_ref().filter(|mode| mode.table.is_none())?;
        self.mode_store()?.preferred(&mode.name, reading, |surface| {
            !self.mode_omits(reading, reading, surface)
        })
    }

    /// Whether a conversion mode leaves `surface` out of the candidates of a clause: it is the
    /// text as `typed`, and the mode's dictionaries do not write it for `reading`. A clause with
    /// nothing else still lists it.
    pub(crate) fn mode_omits(&self, reading: &str, typed: &str, surface: &str) -> bool {
        surface == typed
            && self.in_conversion_mode()
            && !self.settings.dictionary().is_some_and(|dictionary| {
                dictionary
                    .get_words(reading)
                    .iter()
                    .any(|word| word.surface == surface)
            })
    }

    pub(crate) fn in_conversion_mode(&self) -> bool {
        self.mode.as_ref().is_some_and(|mode| mode.table.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_modes_learn_follows_the_file_when_it_moves() {
        let folder = std::env::temp_dir().join(format!("kakiume-mode-move-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let store = ModeStore::new(&folder);
        store.record("greek", &[("a".into(), "α".into())]).unwrap();
        fs::create_dir_all(folder.join("app")).unwrap();
        fs::rename(folder.join(LEARNING_FILE), folder.join("app").join(LEARNING_FILE)).unwrap();
        store.record("greek", &[("b".into(), "β".into())]).unwrap();
        store.refresh();
        assert!(!folder.join(LEARNING_FILE).exists());
        let text = fs::read_to_string(folder.join("app").join(LEARNING_FILE)).unwrap();
        assert_eq!(text.lines().count(), 3, "{text}");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn table_lines_are_tab_or_blank_separated() {
        let (rows, bad) = parse_mode_table(
            "\u{feff}# comment\nalpha\tα\nAlpha\tΑ\tignored\n″   x\n\nshrug\t¯\\_(ツ)_/¯ !\nalone\n\tα\n",
        );
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], ("alpha".into(), "α".into()));
        assert_eq!(rows[2], ("″".into(), "x".into()));
        assert_eq!(rows[3].1, "¯\\_(ツ)_/¯ !");
        assert_eq!(bad, vec![7, 8]);
    }

    #[test]
    fn case_rules_apply_to_every_letter() {
        let rest = |rule: CaseRule, reading: &str, typed: &str| rule.rest(reading, typed).is_some();
        for (rule, typed, reading, expected) in [
            (CaseRule::Exact, "alpha", "alpha", true),
            (CaseRule::Exact, "alpha", "Alpha", false),
            (CaseRule::Exact, "Alpha", "alpha", false),
            (CaseRule::Upper, "alpha", "Alpha", true),
            (CaseRule::Upper, "Alpha", "alpha", false),
            (CaseRule::Upper, "mathbbr", "mathbbR", true),
            (CaseRule::Upper, "mathbbR", "mathbbr", false),
            (CaseRule::Ignore, "Alpha", "alpha", true),
            (CaseRule::Ignore, "->", "->", true),
        ] {
            assert_eq!(rest(rule, reading, typed), expected, "{rule:?} {typed} {reading}");
        }
        assert_eq!(CaseRule::Exact.rest("alpha", "al"), Some("pha"));
        assert_eq!(CaseRule::Exact.rest("al", "alpha"), None);
    }

    #[test]
    fn settings_of_modes_are_strict() {
        let parse = |text: &str| modes_config(&serde_json::from_str(text).unwrap());
        let config = parse(
            r#"{"mode_options":{"auto_commit":true},"modes":{"a":{"case":"upper"},"b":{"files":["x.kdict"],"auto_commit":false}}}"#,
        )
        .unwrap();
        assert_eq!(
            config.options("a"),
            ModeOptions {
                auto_commit: true,
                case: CaseRule::Upper
            }
        );
        assert_eq!(
            config.options("b"),
            ModeOptions {
                auto_commit: false,
                case: CaseRule::Exact
            }
        );
        assert_eq!(config.modes["b"].files, Some(vec!["x.kdict".into()]));
        assert_eq!(modes_config(&serde_json::json!({})).unwrap(), ModesConfig::default());
        for bad in [
            r#"{"mode_options":{"files":[]}}"#,
            r#"{"mode_options":{"case":"lower"}}"#,
            r#"{"modes":[]}"#,
            r#"{"modes":{"a b":{}}}"#,
            r#"{"modes":{"a":["x"]}}"#,
            r#"{"modes":{"a":{"auto":true}}}"#,
            r#"{"modes":{"a":{"files":"x"}}}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bundled_tables_have_only_rows() {
        for (name, text) in default_mode_tables() {
            let (rows, bad) = parse_mode_table(text);
            assert!(!rows.is_empty() && bad.is_empty(), "{name}: {bad:?}");
            assert!(mode_name_problem(name).is_none());
        }
    }
}
