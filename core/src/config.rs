use crate::dictionary::Dictionary;
use mlua::chunk::ChunkMode;
use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Table, Value, VmState};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

pub const SHIFT: u32 = 1;
pub const CTRL: u32 = 2;
pub const ALT: u32 = 4;
pub const WIN: u32 = 8;
pub const ALL_MODS: u32 = SHIFT | CTRL | ALT | WIN;
// Virtual key not representable by an ASCII symbol (Windows VK_OEM_102).
pub const INTL_BACKSLASH: u32 = 0x11_0000;
pub const ENTER_KEY: u32 = 0x11_0001;
pub const BACKSPACE_KEY: u32 = 0x11_0002;
pub const ESCAPE_KEY: u32 = 0x11_0003;
pub const UP_KEY: u32 = 0x11_0004;
pub const DOWN_KEY: u32 = 0x11_0005;
pub const LEFT_KEY: u32 = 0x11_0006;
pub const RIGHT_KEY: u32 = 0x11_0007;
pub const MUHENKAN_KEY: u32 = 0x11_0008;
pub const HENKAN_KEY: u32 = 0x11_0009;
pub const TAB_KEY: u32 = 0x11_000a;
pub const DELETE_KEY: u32 = 0x11_000b;
pub const HOME_KEY: u32 = 0x11_000c;
pub const END_KEY: u32 = 0x11_000d;
pub const PAGEUP_KEY: u32 = 0x11_000e;
pub const PAGEDOWN_KEY: u32 = 0x11_000f;
pub const INSERT_KEY: u32 = 0x11_0010;
pub const ZENHAN_KEY: u32 = 0x11_0011;
// The yen key of a JIS keyboard; the backslash key (ろ) types `\`.
pub const YEN_KEY: u32 = 0x11_0030;
pub const SHIFT_KEY: u32 = 0x11_0020;
pub const CTRL_KEY: u32 = 0x11_0021;
pub const ALT_KEY: u32 = 0x11_0022;
pub const WIN_KEY: u32 = 0x11_0023;
pub const LSHIFT_KEY: u32 = 0x11_0024;
pub const RSHIFT_KEY: u32 = 0x11_0025;
pub const LCTRL_KEY: u32 = 0x11_0026;
pub const RCTRL_KEY: u32 = 0x11_0027;
pub const LALT_KEY: u32 = 0x11_0028;
pub const RALT_KEY: u32 = 0x11_0029;
pub const LWIN_KEY: u32 = 0x11_002a;
pub const RWIN_KEY: u32 = 0x11_002b;
pub const F1_KEY: u32 = 0x11_0100;

pub fn printable(key: u32) -> bool {
    char::from_u32(key).is_some_and(|ch| !ch.is_control() && ch != ' ')
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    // Ordered stages. Keys within a stage can be pressed in any order.
    pub groups: Vec<Vec<u32>>,
}

impl Chord {
    pub(crate) fn single(key: u32) -> Self {
        Self {
            groups: vec![vec![key]],
        }
    }
    pub(crate) fn single_key(&self) -> Option<u32> {
        (self.groups.len() == 1 && self.groups[0].len() == 1).then(|| self.groups[0][0])
    }
    pub(crate) fn is_single(&self) -> bool {
        self.single_key().is_some()
    }
    pub(crate) fn as_char(&self) -> Option<char> {
        self.single_key()
            .filter(|&k| printable(k))
            .and_then(char::from_u32)
    }
    pub(crate) fn to_romaji_char(&self) -> Option<char> {
        self.as_char().map(|c| c.to_ascii_lowercase())
    }
    pub(crate) fn norm_key(key: u32) -> u32 {
        if key <= 127 && (key as u8).is_ascii_lowercase() {
            u32::from((key as u8).to_ascii_uppercase())
        } else {
            key
        }
    }
    pub(crate) fn tokens_from_str(s: &str) -> Vec<Self> {
        s.chars()
            .map(|ch| Self::single(Self::norm_key(u32::from(ch))))
            .collect()
    }
    pub(crate) fn tokens_to_string(tokens: &[Self]) -> String {
        tokens.iter().filter_map(Self::to_romaji_char).collect()
    }
    pub(crate) fn tokens_romaji_text(tokens: &[Self]) -> Option<String> {
        tokens.iter().map(Self::to_romaji_char).collect()
    }
}

// Canonical printable names can be concatenated; side-specific modifiers are explicit.
pub(crate) const KEY_NAMES: &[(&str, u32)] = &[
    ("Space", 32),
    ("Exclam", 33),
    ("Dquote", 34),
    ("Hash", 35),
    ("Dollar", 36),
    ("Percent", 37),
    ("Ampersand", 38),
    ("Quote", 39),
    ("Lparen", 40),
    ("Rparen", 41),
    ("Asterisk", 42),
    ("Plus", 43),
    ("Comma", 44),
    ("Minus", 45),
    ("Period", 46),
    ("Slash", 47),
    ("Colon", 58),
    ("Semicolon", 59),
    ("Lt", 60),
    ("Equal", 61),
    ("Gt", 62),
    ("Question", 63),
    ("At", 64),
    ("Lbracket", 91),
    ("Backslash", 92),
    ("Rbracket", 93),
    ("Caret", 94),
    ("Underscore", 95),
    ("Backquote", 96),
    ("Lbrace", 123),
    ("Pipe", 124),
    ("Rbrace", 125),
    ("Tilde", 126),
    ("Intlbackslash", INTL_BACKSLASH),
    ("Yen", YEN_KEY),
    ("Enter", ENTER_KEY),
    ("Backspace", BACKSPACE_KEY),
    ("Escape", ESCAPE_KEY),
    ("Up", UP_KEY),
    ("Down", DOWN_KEY),
    ("Left", LEFT_KEY),
    ("Right", RIGHT_KEY),
    ("Henkan", HENKAN_KEY),
    ("Muhenkan", MUHENKAN_KEY),
    ("Tab", TAB_KEY),
    ("Delete", DELETE_KEY),
    ("Home", HOME_KEY),
    ("End", END_KEY),
    ("Pageup", PAGEUP_KEY),
    ("Pagedown", PAGEDOWN_KEY),
    ("Insert", INSERT_KEY),
    ("Zenhan", ZENHAN_KEY),
    ("Shift", SHIFT_KEY),
    ("Ctrl", CTRL_KEY),
    ("Alt", ALT_KEY),
    ("Win", WIN_KEY),
    ("LShift", LSHIFT_KEY),
    ("RShift", RSHIFT_KEY),
    ("LCtrl", LCTRL_KEY),
    ("RCtrl", RCTRL_KEY),
    ("LAlt", LALT_KEY),
    ("RAlt", RALT_KEY),
    ("LWin", LWIN_KEY),
    ("RWin", RWIN_KEY),
];

/// The key names of the table above and the character each one stands for, if it is one (`At` is `@`).
/// Letters (`A`), digits (`N1`) and `F1`..`F24` follow the rules of `key_code` and are not in the list.
pub fn key_names() -> Vec<(String, Option<char>)> {
    KEY_NAMES
        .iter()
        .map(|(name, code)| {
            let glyph = char::from_u32(*code).filter(|_| *code < 128 && printable(*code));
            ((*name).to_owned(), glyph)
        })
        .collect()
}

pub(crate) fn key_code(name: &str) -> Result<u32, String> {
    if let Some(n) = name
        .strip_prefix('F')
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Ok(F1_KEY + n - 1);
    }
    if let Some((_, code)) = KEY_NAMES.iter().find(|(key, _)| *key == name) {
        return Ok(*code);
    }
    if name.len() == 2 && name.starts_with('N') && name.as_bytes()[1].is_ascii_digit() {
        return Ok(u32::from(name.as_bytes()[1]));
    }
    if name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase() {
        return Ok(u32::from(name.as_bytes()[0]));
    }
    Err(format!(
        "unsupported key name: {name:?}; use canonical names (A-Z, Plus, Gt, etc.)"
    ))
}

pub(crate) fn key_name(key: u32) -> String {
    if (F1_KEY..F1_KEY + 24).contains(&key) {
        return format!("F{}", key - F1_KEY + 1);
    }
    if let Some((name, _)) = KEY_NAMES.iter().find(|(_, code)| *code == key) {
        return (*name).into();
    }
    if (b'0' as u32..=b'9' as u32).contains(&key) {
        return format!("N{}", char::from_u32(key).unwrap());
    }
    char::from_u32(key)
        .map(|ch| ch.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| key.to_string())
}

fn sequential_keys(name: &str) -> Result<Option<Vec<u32>>, String> {
    if name.contains(['+', '>', '|']) {
        return Ok(None);
    }
    let bytes = name.as_bytes();
    let mut keys = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_uppercase() {
            return Err(format!("invalid key sequence: {name}"));
        }
        let mut end = start + 1;
        if matches!(bytes[start], b'F' | b'N') && end < bytes.len() && bytes[end].is_ascii_digit() {
            if bytes[start] == b'N' {
                end += 1;
            } else {
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
            }
        } else {
            while end < bytes.len() && bytes[end].is_ascii_lowercase() {
                end += 1;
            }
        }
        keys.push(key_code(&name[start..end])?);
        start = end;
    }
    if keys.is_empty() {
        return Err("sequences require at least one key".into());
    }
    Ok(Some(keys))
}
// The names that start with two capitals. In a run of single keys they are read as two keys
// (`LShift` is `L` then `Shift`), except next to `>` or `+`, where only the one name makes sense.
const SIDE_NAMES: [&str; 8] = [
    "LShift", "RShift", "LCtrl", "RCtrl", "LAlt", "RAlt", "LWin", "RWin",
];

// One key name at the start of `text`, as in a run of single keys: `F12`, `N1` or a capital with
// the small letters that follow it.
fn name_length(text: &[u8]) -> usize {
    let mut end = 1;
    if matches!(text[0], b'F' | b'N') && text.get(1).is_some_and(u8::is_ascii_digit) {
        if text[0] == b'N' {
            return 2;
        }
        while text.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    } else {
        while text.get(end).is_some_and(u8::is_ascii_lowercase) {
            end += 1;
        }
    }
    end
}

/// The strokes of a key string that has combinations in it. `>` and `+` bind tighter than
/// writing names next to each other: `Ctrl>KCtrl>S` is `Ctrl>K` and then `Ctrl>S`.
fn parse_strokes(name: &str) -> Result<Vec<Chord>, String> {
    let bytes = name.as_bytes();
    let joins = |b: Option<&u8>| matches!(b, Some(b'>' | b'+'));
    let mut strokes: Vec<String> = Vec::new();
    let mut joined = false;
    let mut start = 0;
    while start < bytes.len() {
        if joins(bytes.get(start)) {
            let Some(stroke) = strokes.last_mut().filter(|_| !joined) else {
                return Err(format!("invalid key combination: {name:?}; use Plus for +"));
            };
            stroke.push(char::from(bytes[start]));
            joined = true;
            start += 1;
            continue;
        }
        if !bytes[start].is_ascii_uppercase() {
            return Err(format!("invalid key sequence: {name}"));
        }
        let end = start
            + SIDE_NAMES
                .iter()
                .find(|side| {
                    bytes[start..].starts_with(side.as_bytes())
                        && (joined || joins(bytes.get(start + side.len())))
                })
                .map_or_else(|| name_length(&bytes[start..]), |side| side.len());
        let key = &name[start..end];
        match strokes.last_mut().filter(|_| joined) {
            Some(stroke) => stroke.push_str(key),
            None => strokes.push(key.into()),
        }
        joined = false;
        start = end;
    }
    if joined || strokes.is_empty() {
        return Err(format!("invalid key combination: {name:?}"));
    }
    strokes.iter().map(|stroke| parse_chord(stroke)).collect()
}

pub(crate) fn parse_rule_key(name: &str) -> Result<Vec<Chord>, String> {
    if name.contains('|') || matches!(name, "Shift" | "Ctrl" | "Alt" | "Win") {
        return parse_chord(name).map(|c| vec![c]);
    }
    if name.contains(['+', '>']) {
        return parse_strokes(name);
    }
    let Some(keys) = sequential_keys(name)? else {
        return Err(format!("invalid key sequence: {name}"));
    };
    Ok(keys.into_iter().map(Chord::single).collect())
}

/// The keys of an assignment: one key or combination, or several strokes (`GG`, `Ctrl>KCtrl>S`).
pub(crate) fn parse_binding_keys(name: &str) -> Result<Vec<Chord>, String> {
    match parse_chord(name) {
        Ok(chord) => Ok(vec![chord]),
        // What is wrong with a single key says more than what is wrong with a run of keys.
        Err(error) => parse_rule_key(name).map_err(|_| error),
    }
}

pub(crate) fn parse_chord(name: &str) -> Result<Chord, String> {
    if name.contains('|') {
        return Err(
            "the | subset syntax has been removed; define each combination explicitly".into(),
        );
    }
    if let Some((_, code)) = KEY_NAMES
        .iter()
        .find(|(n, _)| *n == name && matches!(*n, "Shift" | "Ctrl" | "Alt" | "Win"))
    {
        return Ok(Chord {
            groups: vec![vec![*code]],
        });
    }
    let mut groups = Vec::new();
    let mut seen = HashSet::new();
    for stage in name.split('>') {
        let mut group = Vec::new();
        if stage.is_empty() {
            return Err(format!("invalid key combination: {name:?}"));
        }
        for token in stage.split('+') {
            if token.is_empty() {
                return Err(format!("invalid key combination: {name:?}; use Plus for +"));
            }
            let key = key_code(token)?;
            if !seen.insert(key) {
                return Err(format!("duplicate key in {name:?}"));
            }
            group.push(key);
        }
        if !group.is_empty() {
            group.sort_unstable();
            groups.push(group);
        } else if name.contains('>') {
            return Err(format!("empty key stage in {name:?}"));
        }
    }
    // Keys cannot repeat, so a combination is bounded by the number of keys.
    if seen.is_empty() {
        return Err(format!("invalid key combination: {name:?}"));
    }
    Ok(Chord { groups })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextOutput {
    pub text: String,
    pub convert: bool,
    /// Clause boundaries may fall inside the text.
    pub split: bool,
    /// The text may share a clause with the text before and after it.
    pub merge: bool,
    pub reading: Option<String>,
    pub alternatives: Vec<String>,
}

impl From<String> for TextOutput {
    fn from(text: String) -> Self {
        Self {
            text,
            convert: true,
            split: true,
            merge: true,
            reading: None,
            alternatives: Vec::new(),
        }
    }
}

impl From<&str> for TextOutput {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl TextOutput {
    /// The confirmed text of a romaji rule, written as `insert` writes it. Without a reading, kanji
    /// are `insert("感")`: they stay, and their reading is found from the kana around them. Kana and
    /// symbols stay as written too, so text with them is `insert{text = .., restruct = true}`, and
    /// with a reading it is that with `reading`.
    pub(crate) fn confirmed(text: String, reading: Option<String>) -> Self {
        if reading.is_none() && text.chars().all(crate::kanji::is_kanji) {
            return text.into();
        }
        Self {
            convert: false,
            reading,
            ..text.into()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOutput {
    Text(TextOutput),
}
impl From<&str> for KeyOutput {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

#[derive(Debug, Clone)]
pub struct KeyScript {
    pub source: Arc<[u8]>,
    pub source_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomajiRule {
    Text(TextOutput),
    Output(String),
    Carry { output: String, pending: Vec<Chord> },
    /// Confirmed text, then text to convert (empty for none) and the input to keep (empty for none).
    Confirmed {
        confirmed: TextOutput,
        output: String,
        pending: Vec<Chord>,
    },
    Final(String), // Only at the end of the input, when committing (the `final` table).
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    Input,
    Conversion,
    ImeOff,
}
impl Context {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Conversion => "conversion",
            Self::ImeOff => "imeoff",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Convert,
    CandidateNext,
    CandidatePrev,
    /// `candidate_1`..`candidate_10`: the candidate at that place of the shown page.
    Candidate(u8),
    SegmentShorter,
    SegmentLonger,
    FocusPrev,
    FocusNext,
    DeleteChar,
    DeleteAll,
    ImeOff,
    ImeOn,
    Katakana,
    Hiragana,
    HalfKatakana,
    Alphabet,
    HalfAlphabet,
    Commit,
    Cancel,
    ModifiersPass,
    ModifiersHold,
    ForgetCandidate,
    ForgetLast,
    RegisterWord,
    /// `mode:名前`, holding the whole command name (see `mode`).
    Mode(&'static str),
    /// `mode_once:名前`.
    ModeOnce(&'static str),
    ModeOff,
}

// Command names that carry a mode's name; kept for the whole process (there are few).
fn intern(text: &str) -> &'static str {
    static NAMES: OnceLock<std::sync::Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut names = NAMES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(&name) = names.get(text) {
        return name;
    }
    let name: &'static str = Box::leak(text.into());
    names.insert(name);
    name
}

impl Command {
    pub(crate) const ALL: &'static [(Self, &'static str)] = &[
        (Self::Convert, "convert"),
        (Self::CandidateNext, "candidate_next"),
        (Self::CandidatePrev, "candidate_prev"),
        (Self::Candidate(1), "candidate_1"),
        (Self::Candidate(2), "candidate_2"),
        (Self::Candidate(3), "candidate_3"),
        (Self::Candidate(4), "candidate_4"),
        (Self::Candidate(5), "candidate_5"),
        (Self::Candidate(6), "candidate_6"),
        (Self::Candidate(7), "candidate_7"),
        (Self::Candidate(8), "candidate_8"),
        (Self::Candidate(9), "candidate_9"),
        (Self::Candidate(10), "candidate_10"),
        (Self::SegmentShorter, "segment_shorter"),
        (Self::SegmentLonger, "segment_longer"),
        (Self::FocusPrev, "focus_prev"),
        (Self::FocusNext, "focus_next"),
        (Self::DeleteChar, "delete_char"),
        (Self::DeleteAll, "delete_all"),
        (Self::ImeOff, "ime_off"),
        (Self::ImeOn, "ime_on"),
        (Self::Katakana, "katakana"),
        (Self::Hiragana, "hiragana"),
        (Self::HalfKatakana, "half_katakana"),
        (Self::Alphabet, "alphabet"),
        (Self::HalfAlphabet, "half_alphabet"),
        (Self::Commit, "commit"),
        (Self::Cancel, "cancel"),
        (Self::ModifiersPass, "modifiers_pass"),
        (Self::ModifiersHold, "modifiers_hold"),
        (Self::ForgetCandidate, "forget_candidate"),
        (Self::ForgetLast, "forget_last"),
        (Self::RegisterWord, "register_word"),
        (Self::ModeOff, "mode_off"),
    ];
    /// Whether this version has a command of this name (a mode's name is checked by `parse`).
    pub(crate) fn known(name: &str) -> bool {
        matches!(name.split_once(':'), Some(("mode" | "mode_once", _))) || Self::ALL.iter().any(|(_, n)| *n == name)
    }
    pub(crate) fn parse(name: &str) -> Result<Self, String> {
        if let Some((kind @ ("mode" | "mode_once"), mode)) = name.split_once(':') {
            if name.len() > 256 || crate::modes::mode_name_problem(mode).is_some() {
                return Err(format!("invalid mode name: {name:?}"));
            }
            let name = intern(name);
            return Ok(if kind == "mode" {
                Self::Mode(name)
            } else {
                Self::ModeOnce(name)
            });
        }
        Self::ALL
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(c, _)| *c)
            .ok_or_else(|| format!("unknown command: {name:?}"))
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mode(name) | Self::ModeOnce(name) => name,
            _ => Self::ALL.iter().find(|(c, _)| *c == self).unwrap().1,
        }
    }
    /// The mode to enter, and whether it ends with one commit.
    pub(crate) fn mode(self) -> Option<(&'static str, bool)> {
        match self {
            Self::Mode(name) => Some((name.split_once(':')?.1, false)),
            Self::ModeOnce(name) => Some((name.split_once(':')?.1, true)),
            _ => None,
        }
    }
    pub(crate) fn repeatable(self) -> bool {
        matches!(
            self,
            Self::DeleteChar
                | Self::CandidateNext
                | Self::CandidatePrev
                | Self::FocusPrev
                | Self::FocusNext
                | Self::SegmentShorter
                | Self::SegmentLonger
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Underline {
    #[default]
    None = 0,
    Solid = 1,
    Dotted = 2,
    Bold = 3,
    Wavy = 4,
    BoldWavy = 5,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub foreground: Option<u32>,
    pub background: Option<u32>,
    pub underline: Underline,
}

/// How Shift counts for the keys that type text (the `shiftMode` of a romaji table; docs/romaji.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftMode {
    /// Shift is dropped: `Shift+a` is `a`.
    Ignore,
    /// A rule of `Shift>a` wins; without one, `a` is used.
    Fallback,
    /// Only a rule of `Shift>a`; without one the key does nothing.
    Strict,
}

impl ShiftMode {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ignore" => Some(Self::Ignore),
            "fallback" => Some(Self::Fallback),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

/// Cursor-placement rule from `[[autocursor]]` (`（c）` -> match `（）`, move left 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutocursorRule {
    pub text: String,
    pub chars_after: usize,
}

/// Segment text and mutability passed when resolving `[[pairs]]` across segments.
#[derive(Clone, Copy)]
pub struct SymbolSegment<'a> {
    pub reading: &'a str,
    pub surface: &'a str,
    pub fixed: bool,
}

struct SymbolOccurrence<'a> {
    segment: usize,
    start: usize,
    end: usize,
    base: &'a str,
    choices: Vec<&'a str>,
}

struct SymbolAnalysis<'a> {
    matches: Vec<SymbolOccurrence<'a>>,
    component_of: Vec<usize>,
    component_size: Vec<usize>,
}

#[derive(Default, Debug)]
pub struct Settings {
    pub romaji: HashMap<Vec<Chord>, RomajiRule>,
    /// `None`: the key that Shift makes is typed as the layout gives it (`!` for Shift+1).
    pub shift_mode: Option<ShiftMode>,
    /// Groups of symbols that replace each other when converting (`[[candidates]]`).
    pub symbols: Vec<Vec<String>>,
    /// Rules that move the cursor after committing (`[[autocursor]]`).
    pub autocursor: Vec<AutocursorRule>,
    /// Compatibility groups of symbols (`[[pairs]]`).
    pub symbol_pairs: Vec<Vec<String>>,
    pub key_script: Option<KeyScript>,
    pub max_key_len: usize,
    pub bindings: HashMap<(Chord, Context), Command>,
    /// Assignments of several strokes (`GG`, `Ctrl>KCtrl>S`).
    pub binding_sequences: HashMap<(Vec<Chord>, Context), Command>,
    /// `romaji` rules of several strokes with a combination among them (`Space>FS`); the
    /// rules of single keys alone are in `romaji`.
    pub romaji_sequences: HashMap<Vec<Chord>, RomajiRule>,
    /// Main keys the input context hands to the application without Lua hooks.
    pub passthrough: Vec<u32>,
    /// Main keys swallowed without effect while the IME is on; they never join another stroke.
    pub ignore: Vec<u32>,
    /// Plain keys run when pressed instead of when released (`trigger = "press"`).
    pub trigger_on_press: bool,
    /// `modifiers_policy = "pass"` in settings.jsonc: modifier keys reach the application at once
    /// and OS shortcuts (Ctrl+W) are not replayed. `false` (`"hold"`) holds a possible prefix back.
    pub modifiers_pass: bool,
    pub dictionary: Option<Dictionary>,
    pub(crate) dictionary_loader: Option<Arc<LazyDictionary>>,
    pub conversion: crate::neural::Options,
    /// Conversion history shared by every context using these settings.
    pub learning: Option<Arc<crate::learning::Store>>,
    /// Registered words, re-read by every new session when the file changed.
    pub user_dictionary: Option<Arc<crate::userdict::Store>>,
    /// The dictionary modes; `None` without a settings file.
    pub(crate) modes: Option<Arc<crate::modes::Modes>>,
    pub preedit_style: Style,
    pub converting_style: Style,
}

/// The settings a conversion mode runs with: the mode's dictionaries only, without AI,
/// the normal learning, the user dictionary or `symbols.tsv`.
pub(crate) fn mode_settings(base: &Settings, files: &[PathBuf]) -> Settings {
    let mut sources: Vec<(DictFormat, PathBuf)> = files
        .iter()
        .map(|file| {
            let compiled = file
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("kdict"));
            let format = if compiled {
                DictFormat::Binary
            } else {
                DictFormat::CustomTsv
            };
            (format, file.clone())
        })
        .collect();
    // A compiled dictionary must come first: the TSV words take their costs from it.
    sources.sort_by_key(|(format, _)| *format == DictFormat::CustomTsv);
    let mut conversion = base.conversion.clone();
    conversion.backend = crate::neural::Backend::Dictionary;
    conversion.english = true;
    conversion.numbers = true;
    let plan = DictPlan {
        sources,
        english: true,
        numbers: true,
        ..DictPlan::default()
    };
    Settings {
        romaji: base.romaji.clone(),
        shift_mode: base.shift_mode,
        autocursor: base.autocursor.clone(),
        key_script: base.key_script.clone(),
        max_key_len: base.max_key_len,
        bindings: base.bindings.clone(),
        binding_sequences: base.binding_sequences.clone(),
        romaji_sequences: base.romaji_sequences.clone(),
        passthrough: base.passthrough.clone(),
        ignore: base.ignore.clone(),
        trigger_on_press: base.trigger_on_press,
        modifiers_pass: base.modifiers_pass,
        dictionary_loader: Some(Arc::new(LazyDictionary {
            plan,
            learning: None,
            user_dictionary: None,
            loaded: OnceLock::new(),
            started: AtomicBool::new(false),
        })),
        conversion,
        preedit_style: base.preedit_style,
        converting_style: base.converting_style,
        ..Settings::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DictFormat {
    Binary,
    Ipadic,
    CustomTsv,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DictPlan {
    sources: Vec<(DictFormat, PathBuf)>,
    /// The settings folder: a file of it may move before the dictionary is first needed.
    folder: PathBuf,
    english: bool,
    numbers: bool,
    /// The files of the sources as they were when the settings were read.
    files: crate::reload::Stamp,
}

impl DictPlan {
    fn load(&self) -> Result<Option<Dictionary>, String> {
        let sources: Vec<(DictFormat, PathBuf)> = self
            .sources
            .iter()
            .map(|(format, path)| (*format, crate::layout::current(path, &self.folder)))
            .collect();
        let mut primary: Option<Dictionary> = None;
        let mut dirty = HashSet::new();
        let mut binary_batch: Vec<&Path> = Vec::new();
        let flush_binaries = |base: &mut Dictionary, batch: &mut Vec<&Path>, dirty: &mut HashSet<String>| -> Result<(), String> {
            if !batch.is_empty() {
                base.merge_compiled_shards(batch, self.english, self.numbers, dirty)?;
                batch.clear();
            }
            Ok(())
        };
        for (format, path) in &sources {
            match (&mut primary, format) {
                (None, DictFormat::Binary) => {
                    primary = Some(Dictionary::load_compiled_indexed(
                        path,
                        self.english,
                        self.numbers,
                    )?);
                }
                (None, DictFormat::Ipadic) => {
                    let mut dict = Dictionary::load_ipadic(path)?;
                    dict.restrict_scripts(self.english, self.numbers);
                    primary = Some(dict);
                }
                (Some(_), DictFormat::Binary) => {
                    binary_batch.push(path.as_path());
                }
                (Some(base), DictFormat::Ipadic) => {
                    flush_binaries(base, &mut binary_batch, &mut dirty)?;
                    let mut dict = Dictionary::load_ipadic(path)?;
                    dict.restrict_scripts(self.english, self.numbers);
                    base.merge_owned(dict, &mut dirty)?;
                }
                (None, DictFormat::CustomTsv) => {
                    let mut dict = Dictionary::empty_custom_base();
                    dict.set_script_filter(self.english, self.numbers);
                    dict.merge_custom_tsv(path, self.english, self.numbers, &mut dirty)?;
                    primary = Some(dict);
                }
                (Some(base), DictFormat::CustomTsv) => {
                    flush_binaries(base, &mut binary_batch, &mut dirty)?;
                    base.merge_custom_tsv(path, self.english, self.numbers, &mut dirty)?;
                }
            }
        }
        if let Some(base) = primary.as_mut() {
            flush_binaries(base, &mut binary_batch, &mut dirty)?;
            base.set_script_filter(self.english, self.numbers);
            base.finish_merged(dirty);
            base.ensure_default_mozc_segmenter();
        }
        Ok(primary)
    }
}

#[derive(Debug)]
pub(crate) struct LazyDictionary {
    plan: DictPlan,
    learning: Option<Arc<crate::learning::Store>>,
    user_dictionary: Option<Arc<crate::userdict::Store>>,
    loaded: OnceLock<Result<Option<Dictionary>, String>>,
    started: AtomicBool,
}

impl LazyDictionary {
    /// Loaded without an error.
    pub(crate) fn ready(&self) -> bool {
        matches!(self.loaded.get(), Some(Ok(_)))
    }

    /// Whether `other` loads the same dictionaries and words.
    fn same_as(&self, other: &Self) -> bool {
        let words = match (&self.user_dictionary, &other.user_dictionary) {
            (Some(one), Some(other)) => one.same_as(other),
            (one, other) => one.is_none() == other.is_none(),
        };
        self.plan == other.plan && words
    }

    fn preload(self: &Arc<Self>) {
        if self.loaded.get().is_some() || self.started.swap(true, Ordering::AcqRel) {
            return;
        }
        let loader = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("kakiume-dict-load".into())
            .spawn(move || {
                let _ = loader.load_now();
            });
    }

    fn load_now(&self) -> &Result<Option<Dictionary>, String> {
        self.started.store(true, Ordering::Release);
        self.loaded.get_or_init(|| {
            let started = std::time::Instant::now();
            crate::diag::conversion(crate::diag::Level::Info, "dictionary loading");
            let res = self.plan.load();
            let (level, outcome) = match &res {
                Ok(_) => (crate::diag::Level::Info, "ready"),
                // No message: it can quote a dictionary line.
                Err(_) => (crate::diag::Level::Error, "failed"),
            };
            let ms = started.elapsed().as_millis();
            crate::diag::conversion(level, &format!("dictionary {outcome} ms={ms}"));
            let dict = res.as_ref().ok().and_then(Option::as_ref);
            if let Some(store) = &self.learning {
                let _ = store.refresh();
            }
            if let Some(store) = &self.user_dictionary {
                let _ = store.refresh(dict);
            }
            res
        })
    }
}

impl Settings {
    pub(crate) fn has_dictionary(&self) -> bool {
        self.dictionary.is_some()
            || self
                .dictionary_loader
                .as_ref()
                .is_some_and(|l| !l.plan.sources.is_empty())
    }

    pub(crate) fn dictionary_ready(&self) -> bool {
        self.dictionary.is_some()
            || self
                .dictionary_loader
                .as_ref()
                .is_none_or(|l| l.loaded.get().is_some())
    }

    /// For the log: whether the dictionary is there.
    pub(crate) fn dictionary_state(&self) -> &'static str {
        if self.dictionary.is_some() {
            return "ready";
        }
        let Some(loader) = self.dictionary_loader.as_ref() else {
            return "none";
        };
        match loader.loaded.get() {
            Some(Ok(Some(_))) => "ready",
            Some(Ok(None)) => "none",
            Some(Err(_)) => "failed",
            None if loader.started.load(Ordering::Acquire) => "loading",
            None => "not_loaded",
        }
    }

    pub(crate) fn dictionary(&self) -> Option<&Dictionary> {
        if let Some(dict) = self.dictionary.as_ref() {
            return Some(dict);
        }
        self.dictionary_loader
            .as_ref()?
            .loaded
            .get()?
            .as_ref()
            .ok()?
            .as_ref()
    }

    pub(crate) fn wait_dictionary(&self) -> Option<&Dictionary> {
        if let Some(dict) = self.dictionary.as_ref() {
            return Some(dict);
        }
        let res = self.dictionary_loader.as_ref()?.load_now();
        if let Err(err) = res {
            crate::last_error(err);
        }
        res.as_ref().ok()?.as_ref()
    }

    /// Keeps of `old`, which these settings take the place of, what would only be read anew: the
    /// history, the words and the dictionaries whose files are the same.
    ///
    /// Other dictionaries than the ones in use are loaded beside them, so that no conversion waits:
    /// until they are ready the old ones stay, and the loading ones are left in `next`.
    pub(crate) fn keep_loaded(&mut self, old: &Settings, next: &mut Option<Arc<LazyDictionary>>) {
        if let (Some(new), Some(had)) = (&self.learning, &old.learning) {
            if new.same_as(had) {
                self.learning = Some(had.clone());
            }
        }
        let loading = next.take();
        let (Some(had), Some(new)) = (&old.dictionary_loader, self.dictionary_loader.clone()) else {
            self.keep_words(old);
            return;
        };
        if had.plan == new.plan && !matches!(had.loaded.get(), Some(Err(_))) {
            self.dictionary_loader = Some(had.clone());
            self.keep_words(old);
        } else if matches!(had.loaded.get(), Some(Ok(Some(_)))) {
            let new = loading.filter(|loading| loading.same_as(&new)).unwrap_or(new);
            if new.ready() {
                // Its words are those of the new dictionaries.
                self.user_dictionary.clone_from(&new.user_dictionary);
                self.dictionary_loader = Some(new);
            } else {
                new.preload();
                self.dictionary_loader = Some(had.clone());
                self.keep_words(old);
                *next = Some(new);
            }
        }
        // Otherwise none is in use: the new ones are loaded, and their words with them.
    }

    // The store which holds the words of the same file already.
    fn keep_words(&mut self, old: &Settings) {
        if let (Some(new), Some(had)) = (&self.user_dictionary, &old.user_dictionary) {
            if new.same_as(had) {
                self.user_dictionary = Some(had.clone());
            }
        }
    }

    pub(crate) fn preload_async(&self) {
        if self.dictionary.is_some() {
            return;
        }
        if let Some(loader) = &self.dictionary_loader {
            loader.preload();
        }
    }

    // Accept a token if it starts/completes a romaji rule following any raw suffix.
    // This covers n' as well as user-defined sequences without special casing n.
    pub fn accepts_token(&self, raw: &[Chord], token: &Chord) -> bool {
        if self.romaji.contains_key(std::slice::from_ref(token)) {
            return true;
        }
        let first = raw.len().saturating_sub(self.max_key_len.saturating_sub(1));
        for start in first..=raw.len() {
            let mut prefix = raw[start..].to_vec();
            prefix.push(token.clone());
            if self.has_prefix(&prefix) {
                return true;
            }
        }
        false
    }

    pub fn has_prefix(&self, tokens: &[Chord]) -> bool {
        !tokens.is_empty() && self.romaji.keys().any(|rule| rule.starts_with(tokens))
    }

    #[cfg(test)]
    pub(crate) fn romaji_rule(&self, key: &str) -> Option<&RomajiRule> {
        self.romaji.get(&Chord::tokens_from_str(key))
    }

    /// Candidate variants for `reading` from `[[candidates]]` and `[[pairs]]`.
    /// When `has_japanese` is true, `"ー"`, `"-"`, and `"～"` are left for normal conversion.
    #[cfg(test)]
    pub fn symbol_candidates(&self, reading: &str, has_japanese: bool, limit: usize) -> Vec<String> {
        let segment = [SymbolSegment {
            reading,
            surface: reading,
            fixed: false,
        }];
        self.symbol_candidates_in(&segment, 0, has_japanese, limit)
    }

    /// Candidate variants for `segments[target]` constrained by `[[pairs]]` across `segments`.
    pub fn symbol_candidates_in(
        &self,
        segments: &[SymbolSegment<'_>],
        target: usize,
        has_japanese: bool,
        limit: usize,
    ) -> Vec<String> {
        if self.symbols.is_empty()
            || limit == 0
            || segments.get(target).is_none_or(|segment| segment.fixed)
        {
            return Vec::new();
        }
        let analysis = self.analyze_symbols(segments, has_japanese);
        let target_matches: Vec<usize> = analysis
            .matches
            .iter()
            .enumerate()
            .filter_map(|(i, m)| (m.segment == target).then_some(i))
            .collect();
        if !target_matches
            .iter()
            .any(|&i| analysis.matches[i].choices.len() > 1)
        {
            return Vec::new();
        }
        let mut active: Vec<Option<Vec<usize>>> = vec![None; analysis.component_size.len()];
        for &i in &target_matches {
            let comp = analysis.component_of[i];
            if analysis.component_size[comp] >= 2 && active[comp].is_none() {
                active[comp] = Some(self.allowed_pair_rows(&analysis, comp, Some(target)));
            }
        }
        let reading = segments[target].reading;
        let mut results = Vec::new();
        let mut chosen: Vec<&str> = Vec::with_capacity(target_matches.len());
        self.collect_pair_candidates(
            reading,
            &analysis,
            &target_matches,
            0,
            &mut active,
            &mut chosen,
            limit,
            &mut results,
        );
        results
    }

    /// Returns `(segment_index, new_surface)` updates for other segments paired with `anchor`.
    pub fn symbol_pair_updates(
        &self,
        segments: &[SymbolSegment<'_>],
        anchor: usize,
        has_japanese: bool,
    ) -> Vec<(usize, String)> {
        if self.symbols.is_empty() || self.symbol_pairs.is_empty() || anchor >= segments.len() {
            return Vec::new();
        }
        let analysis = self.analyze_symbols(segments, has_japanese);
        let seg_matches = |seg_idx: usize| -> Vec<usize> {
            analysis
                .matches
                .iter()
                .enumerate()
                .filter_map(|(i, m)| (m.segment == seg_idx).then_some(i))
                .collect()
        };
        let anchor_matches = seg_matches(anchor);
        if !anchor_matches
            .iter()
            .any(|&i| analysis.component_size[analysis.component_of[i]] >= 2)
        {
            return Vec::new();
        }
        let Some((anchor_chosen, _)) = extract_segment_choices(
            segments[anchor].reading,
            segments[anchor].surface,
            &anchor_matches,
            &analysis.matches,
        ) else {
            return Vec::new();
        };

        let mut chosen_sym: Vec<Option<&str>> = vec![None; analysis.matches.len()];
        for (&m_idx, &sym) in anchor_matches.iter().zip(&anchor_chosen) {
            chosen_sym[m_idx] = Some(sym);
        }

        let mut touched_comps = Vec::new();
        for &m_idx in &anchor_matches {
            let comp = analysis.component_of[m_idx];
            if analysis.component_size[comp] >= 2 && !touched_comps.contains(&comp) {
                touched_comps.push(comp);
            }
        }

        let mut seg_extracted: Vec<Option<Vec<&str>>> = vec![None; segments.len()];
        for seg_idx in 0..segments.len() {
            if seg_idx == anchor {
                continue;
            }
            let ms = seg_matches(seg_idx);
            if !ms
                .iter()
                .any(|&m| touched_comps.contains(&analysis.component_of[m]))
            {
                continue;
            }
            if segments[seg_idx].fixed {
                for &m in &ms {
                    chosen_sym[m] = Some(analysis.matches[m].choices[0]);
                }
                continue;
            }
            if let Some((syms, exact)) = extract_segment_choices(
                segments[seg_idx].reading,
                segments[seg_idx].surface,
                &ms,
                &analysis.matches,
            ) {
                for (&m, &sym) in ms.iter().zip(&syms) {
                    chosen_sym[m] = Some(sym);
                }
                if exact {
                    seg_extracted[seg_idx] = Some(syms);
                }
            }
        }

        let mut desired: Vec<Option<&str>> = vec![None; analysis.matches.len()];
        for comp in touched_comps {
            let valid_rows: Vec<usize> = (0..self.symbol_pairs.len())
                .filter(|&row_idx| {
                    let row = &self.symbol_pairs[row_idx];
                    analysis
                        .matches
                        .iter()
                        .enumerate()
                        .filter(|&(m, _)| analysis.component_of[m] == comp)
                        .all(|(m, occ)| {
                            if occ.segment == anchor {
                                chosen_sym[m].is_some_and(|sym| row.iter().any(|s| s == sym))
                            } else {
                                occ.choices.iter().any(|c| row.iter().any(|s| s == c))
                            }
                        })
                })
                .collect();
            let Some(&best_row) = valid_rows.iter().min_by_key(|&&row_idx| {
                let row = &self.symbol_pairs[row_idx];
                let mut mismatches = 0usize;
                let mut rank_sum = 0usize;
                for (m, occ) in analysis.matches.iter().enumerate() {
                    if analysis.component_of[m] != comp || occ.segment == anchor {
                        continue;
                    }
                    if !chosen_sym[m].is_some_and(|sym| row.iter().any(|s| s == sym)) {
                        mismatches += 1;
                    }
                    rank_sum += occ
                        .choices
                        .iter()
                        .position(|c| row.iter().any(|s| s == c))
                        .unwrap_or(usize::MAX / 4);
                }
                (mismatches, rank_sum)
            }) else {
                continue;
            };
            let row = &self.symbol_pairs[best_row];
            for (m, occ) in analysis.matches.iter().enumerate() {
                if analysis.component_of[m] != comp
                    || occ.segment == anchor
                    || segments[occ.segment].fixed
                {
                    continue;
                }
                if let Some(cur) = chosen_sym[m] {
                    if row.iter().any(|s| s == cur) {
                        continue;
                    }
                }
                if let Some(&replacement) = occ.choices.iter().find(|c| row.iter().any(|s| s == *c)) {
                    desired[m] = Some(replacement);
                }
            }
        }

        let mut updates = Vec::new();
        for seg_idx in 0..segments.len() {
            if seg_idx == anchor || segments[seg_idx].fixed {
                continue;
            }
            let ms = seg_matches(seg_idx);
            if !ms.iter().any(|&m| desired[m].is_some()) {
                continue;
            }
            let seg = segments[seg_idx];
            let new_surface = if let Some(cur_syms) = &seg_extracted[seg_idx] {
                let mut text = String::new();
                let mut cursor = 0;
                for (&m_idx, &cur) in ms.iter().zip(cur_syms) {
                    let occ = &analysis.matches[m_idx];
                    text.push_str(&seg.reading[cursor..occ.start]);
                    text.push_str(desired[m_idx].unwrap_or(cur));
                    cursor = occ.end;
                }
                text.push_str(&seg.reading[cursor..]);
                text
            } else if ms.len() == 1 {
                let m_idx = ms[0];
                let occ = &analysis.matches[m_idx];
                let Some(rep) = desired[m_idx] else {
                    continue;
                };
                if let (Some(old), true) = (chosen_sym[m_idx], occ.end == seg.reading.len()) {
                    let Some(prefix) = seg.surface.strip_suffix(old) else {
                        continue;
                    };
                    format!("{prefix}{rep}")
                } else if let (Some(old), true) = (chosen_sym[m_idx], occ.start == 0) {
                    let Some(suffix) = seg.surface.strip_prefix(old) else {
                        continue;
                    };
                    format!("{rep}{suffix}")
                } else {
                    continue;
                }
            } else {
                continue;
            };
            if new_surface != seg.surface {
                updates.push((seg_idx, new_surface));
            }
        }
        updates
    }

    fn find_symbol_matches_in<'a>(
        &'a self,
        segment: usize,
        text: &str,
        fixed: bool,
        has_japanese: bool,
        out: &mut Vec<SymbolOccurrence<'a>>,
    ) {
        let mut pos = 0;
        while pos < text.len() {
            let mut best: Option<&'a str> = None;
            for member in self
                .symbols
                .iter()
                .chain(self.symbol_pairs.iter())
                .flat_map(|group| group.iter())
            {
                if text[pos..].starts_with(member.as_str())
                    && best.is_none_or(|old| member.len() > old.len())
                {
                    best = Some(member.as_str());
                }
            }
            if let Some(sym) = best {
                if has_japanese && is_japanese_exempt_symbol(sym) {
                    pos += sym.len();
                    continue;
                }
                let mut choices = vec![sym];
                if !fixed {
                    for group in &self.symbols {
                        if group.iter().any(|member| member == sym) {
                            for member in group {
                                if !choices.contains(&member.as_str()) {
                                    choices.push(member.as_str());
                                }
                            }
                        }
                    }
                }
                out.push(SymbolOccurrence {
                    segment,
                    start: pos,
                    end: pos + sym.len(),
                    base: sym,
                    choices,
                });
                pos += sym.len();
            } else {
                let ch = text[pos..].chars().next().unwrap();
                pos += ch.len_utf8();
            }
        }
    }

    fn analyze_symbols<'a>(
        &'a self,
        segments: &[SymbolSegment<'_>],
        has_japanese: bool,
    ) -> SymbolAnalysis<'a> {
        let mut matches = Vec::new();
        for (seg_idx, seg) in segments.iter().enumerate() {
            let text = if seg.fixed { seg.surface } else { seg.reading };
            self.find_symbol_matches_in(seg_idx, text, seg.fixed, has_japanese, &mut matches);
        }
        let n = matches.len();
        let mut component_of = vec![usize::MAX; n];
        let mut component_size = Vec::new();
        for start in 0..n {
            if component_of[start] != usize::MAX {
                continue;
            }
            let comp = component_size.len();
            let mut stack = vec![start];
            component_of[start] = comp;
            let mut count = 0;
            while let Some(u) = stack.pop() {
                count += 1;
                let base_u = matches[u].base;
                for v in 0..n {
                    if component_of[v] == usize::MAX
                        && self.symbol_pairs.iter().any(|row| {
                            row.iter().any(|s| s == base_u)
                                && row.iter().any(|s| s == matches[v].base)
                        })
                    {
                        component_of[v] = comp;
                        stack.push(v);
                    }
                }
            }
            component_size.push(count);
        }
        SymbolAnalysis {
            matches,
            component_of,
            component_size,
        }
    }

    fn allowed_pair_rows(
        &self,
        analysis: &SymbolAnalysis<'_>,
        comp: usize,
        exclude_segment: Option<usize>,
    ) -> Vec<usize> {
        (0..self.symbol_pairs.len())
            .filter(|&row_idx| {
                let row = &self.symbol_pairs[row_idx];
                analysis
                    .matches
                    .iter()
                    .enumerate()
                    .filter(|&(m, occ)| {
                        analysis.component_of[m] == comp && Some(occ.segment) != exclude_segment
                    })
                    .all(|(_, occ)| occ.choices.iter().any(|c| row.iter().any(|s| s == c)))
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_pair_candidates<'a>(
        &'a self,
        reading: &str,
        analysis: &SymbolAnalysis<'a>,
        target_matches: &[usize],
        index: usize,
        active: &mut [Option<Vec<usize>>],
        chosen: &mut Vec<&'a str>,
        limit: usize,
        results: &mut Vec<String>,
    ) {
        if results.len() >= limit {
            return;
        }
        if index == target_matches.len() {
            let mut text = String::new();
            let mut cursor = 0;
            for (&m_idx, &sym) in target_matches.iter().zip(chosen.iter()) {
                let occ = &analysis.matches[m_idx];
                text.push_str(&reading[cursor..occ.start]);
                text.push_str(sym);
                cursor = occ.end;
            }
            text.push_str(&reading[cursor..]);
            if !results.contains(&text) {
                results.push(text);
            }
            return;
        }
        let m_idx = target_matches[index];
        let comp = analysis.component_of[m_idx];
        let saved = active[comp].clone();
        for &choice in &analysis.matches[m_idx].choices {
            if let Some(rows) = &saved {
                let next_rows: Vec<usize> = rows
                    .iter()
                    .copied()
                    .filter(|&row| self.symbol_pairs[row].iter().any(|s| s == choice))
                    .collect();
                if next_rows.is_empty() {
                    continue;
                }
                active[comp] = Some(next_rows);
            }
            chosen.push(choice);
            self.collect_pair_candidates(
                reading,
                analysis,
                target_matches,
                index + 1,
                active,
                chosen,
                limit,
                results,
            );
            chosen.pop();
            if results.len() >= limit {
                break;
            }
        }
        active[comp] = saved;
    }

    /// Number of characters to move left after committing `committed`, from `[[autocursor]]`.
    pub fn autocursor_offset(&self, committed: &str) -> usize {
        let mut best: Option<(usize, usize)> = None;
        for rule in &self.autocursor {
            if let Some(start) = committed.rfind(&rule.text) {
                let end = start + rule.text.len();
                let chars_after = rule.chars_after + committed[end..].chars().count();
                let better = best.is_none_or(|(best_end, best_after)| {
                    end > best_end || (end == best_end && chars_after < best_after)
                });
                if better {
                    best = Some((end, chars_after));
                }
            }
        }
        best.map_or(0, |(_, chars_after)| chars_after)
    }
}

/// Matches the symbols rendered in `surface` against `reading` and `seg_matches`.
/// Returns `(chosen_symbols, matched_full_reading)`.
fn extract_segment_choices<'a>(
    reading: &str,
    surface: &str,
    seg_matches: &[usize],
    matches: &[SymbolOccurrence<'a>],
) -> Option<(Vec<&'a str>, bool)> {
    fn walk<'a>(
        reading: &str,
        surface: &str,
        seg_matches: &[usize],
        matches: &[SymbolOccurrence<'a>],
        index: usize,
        r_cursor: usize,
        s_cursor: usize,
        chosen: &mut Vec<&'a str>,
    ) -> bool {
        if index == seg_matches.len() {
            return surface[s_cursor..] == reading[r_cursor..];
        }
        let occ = &matches[seg_matches[index]];
        let gap = &reading[r_cursor..occ.start];
        let Some(rest) = surface[s_cursor..].strip_prefix(gap) else {
            return false;
        };
        let next_s = s_cursor + gap.len();
        let mut sorted: Vec<&'a str> = occ.choices.clone();
        sorted.sort_by_key(|c| std::cmp::Reverse(c.len()));
        for choice in sorted {
            if rest.starts_with(choice) {
                chosen.push(choice);
                if walk(
                    reading,
                    surface,
                    seg_matches,
                    matches,
                    index + 1,
                    occ.end,
                    next_s + choice.len(),
                    chosen,
                ) {
                    return true;
                }
                chosen.pop();
            }
        }
        false
    }

    let mut chosen = Vec::with_capacity(seg_matches.len());
    if walk(reading, surface, seg_matches, matches, 0, 0, 0, &mut chosen) {
        return Some((chosen, true));
    }
    if seg_matches.len() == 1 {
        let occ = &matches[seg_matches[0]];
        let mut sorted: Vec<&'a str> = occ.choices.clone();
        sorted.sort_by_key(|c| std::cmp::Reverse(c.len()));
        if occ.end == reading.len() {
            if let Some(&choice) = sorted.iter().find(|c| surface.ends_with(**c)) {
                return Some((vec![choice], false));
            }
        } else if occ.start == 0 {
            if let Some(&choice) = sorted.iter().find(|c| surface.starts_with(**c)) {
                return Some((vec![choice], false));
            }
        }
    }
    None
}

pub(crate) fn contains_japanese(text: &str) -> bool {
    text.chars().any(|ch| {
        ('\u{3041}'..='\u{3096}').contains(&ch)
            || ('\u{309D}'..='\u{309F}').contains(&ch)
            || ('\u{30A1}'..='\u{30FA}').contains(&ch)
            || ('\u{30FD}'..='\u{30FF}').contains(&ch)
            || ('\u{FF66}'..='\u{FF6F}').contains(&ch)
            || ('\u{FF71}'..='\u{FF9F}').contains(&ch)
            || ('\u{3400}'..='\u{4DBF}').contains(&ch)
            || ('\u{4E00}'..='\u{9FFF}').contains(&ch)
            || ('\u{F900}'..='\u{FAFF}').contains(&ch)
            || ch == '々'
    })
}

fn is_japanese_exempt_symbol(sym: &str) -> bool {
    matches!(sym, "ー" | "-" | "～")
}

// Tests of the data folder give the home folder of their own thread.
#[cfg(test)]
thread_local! {
    pub(crate) static TEST_HOME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn home() -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(home) = TEST_HOME.with_borrow(Clone::clone) {
        return Ok(home);
    }
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("{key} is not set"))
}

/// The settings file: `settings.jsonc` in the data folder (`~/.3pino-works/kakiume`; see [`crate::data_dir`]).
pub fn default_path() -> Result<PathBuf, String> {
    Ok(crate::data_dir::data_dir()?.join("settings.jsonc"))
}

fn is_jsonc(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("jsonc"))
}

/// The text of a JSONC file (JSON with `//` and `/* */` comments and trailing commas) with the
/// comments and the trailing commas blanked out: it is JSON, and every other character keeps its place.
fn blank_jsonc(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<char> = chars.clone();
    let blank = |out: &mut Vec<char>, at: usize| {
        if out[at] != '\n' {
            out[at] = ' ';
        }
    };
    let mut at = 0;
    // The position of the last comma that may be a trailing one (nothing but blanks since).
    let mut comma: Option<usize> = None;
    while at < chars.len() {
        match chars[at] {
            '"' => {
                comma = None;
                at += 1;
                while at < chars.len() && chars[at] != '"' {
                    at += if chars[at] == '\\' { 2 } else { 1 };
                }
                at += 1;
            }
            '/' if chars.get(at + 1) == Some(&'/') => {
                while at < chars.len() && chars[at] != '\n' {
                    blank(&mut out, at);
                    at += 1;
                }
            }
            '/' if chars.get(at + 1) == Some(&'*') => {
                let start = at;
                at += 2;
                while at < chars.len() && !(chars[at] == '*' && chars.get(at + 1) == Some(&'/')) {
                    at += 1;
                }
                at = (at + 2).min(chars.len());
                for i in start..at {
                    blank(&mut out, i);
                }
            }
            ',' => {
                comma = Some(at);
                at += 1;
            }
            '}' | ']' => {
                if let Some(position) = comma.take() {
                    out[position] = ' ';
                }
                at += 1;
            }
            c => {
                if !c.is_whitespace() {
                    comma = None;
                }
                at += 1;
            }
        }
    }
    out.into_iter().collect()
}

/// The settings file's text as JSON (see `blank_jsonc`).
pub(crate) fn parse_jsonc(source: &[u8], name: &str) -> Result<serde_json::Value, String> {
    let text = std::str::from_utf8(source).map_err(|_| format!("{name}: not UTF-8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(&blank_jsonc(text)).map_err(|e| format!("{name}: {e}"))
}

/// Where the value of the top-level `field` is in the (comment-blanked) text: `(start, end)`, or
/// `None` when there is no such field. Also gives where a new field goes (just after the last value).
fn top_level_value(blank: &[char], field: &str) -> (Option<(usize, usize)>, Option<usize>) {
    let mut depth = 0usize;
    let mut at = 0;
    let mut found = None;
    let mut last_end = None;
    while at < blank.len() {
        match blank[at] {
            '{' | '[' => {
                depth += 1;
                at += 1;
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                at += 1;
            }
            '"' => {
                at += 1;
                let mut key = String::new();
                while at < blank.len() && blank[at] != '"' {
                    if blank[at] == '\\' {
                        at += 1;
                    }
                    if let Some(c) = blank.get(at) {
                        key.push(*c);
                    }
                    at += 1;
                }
                at += 1;
                let mut after = at;
                while after < blank.len() && blank[after].is_whitespace() {
                    after += 1;
                }
                if depth == 1 && blank.get(after) == Some(&':') {
                    // The value: up to the comma or the closing brace of the top level.
                    let mut value_start = after + 1;
                    while value_start < blank.len() && blank[value_start].is_whitespace() {
                        value_start += 1;
                    }
                    let mut end = value_start;
                    let mut level = 0usize;
                    let mut in_text = false;
                    while end < blank.len() {
                        let c = blank[end];
                        if in_text {
                            if c == '\\' {
                                end += 1;
                            } else if c == '"' {
                                in_text = false;
                            }
                        } else if c == '"' {
                            in_text = true;
                        } else if c == '{' || c == '[' {
                            level += 1;
                        } else if c == '}' || c == ']' {
                            if level == 0 {
                                break;
                            }
                            level -= 1;
                        } else if c == ',' && level == 0 {
                            break;
                        }
                        end += 1;
                    }
                    let mut value_end = end.min(blank.len());
                    while value_end > value_start && blank[value_end - 1].is_whitespace() {
                        value_end -= 1;
                    }
                    if key == field {
                        found = Some((value_start, value_end));
                    }
                    last_end = Some(value_end);
                    at = end;
                }
            }
            _ => at += 1,
        }
    }
    (found, last_end)
}

/// Writes `text` to `path` through a temporary file in the same folder, so a reader never sees half of it.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let temp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&temp, text).map_err(|e| format!("{}: {e}", temp.display()))?;
    fs::rename(&temp, path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("{}: {e}", path.display())
    })
}

/// The whole `settings.jsonc` as JSON, comments dropped (the diagnostic report).
pub fn settings_value(path: &Path) -> Result<serde_json::Value, String> {
    let source = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_jsonc(&source, &path.display().to_string())
}

/// Reads a top-level string field from `settings.jsonc` (`None` when absent or `null`).
pub fn setting_string(path: &Path, field: &str) -> Result<Option<String>, String> {
    let source = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.display().to_string();
    let parsed = parse_jsonc(&source, &name)?;
    Ok(parsed
        .get(field)
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned))
}

/// Sets a text field of a `settings.jsonc` (`romaji`, ...) and writes the file back. Only that value
/// changes: the other fields, the comments and the layout stay as they are.
pub fn set_setting(path: &Path, field: &str, text: &str) -> Result<(), String> {
    let quoted = serde_json::Value::String(text.to_owned()).to_string();
    set_setting_raw(path, field, &quoted)
}

/// Sets a field of a `settings.jsonc` to `null` (disabling an optional setting like `symbols`).
pub fn clear_setting(path: &Path, field: &str) -> Result<(), String> {
    set_setting_raw(path, field, "null")
}

/// Sets a JSON value on a top-level field of `settings.jsonc`, keeping comments and other fields.
pub fn set_setting_json(path: &Path, field: &str, value: &serde_json::Value) -> Result<(), String> {
    let pretty = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let indented = pretty.replace('\n', "\n  ");
    set_setting_raw(path, field, &indented)
}

fn set_setting_raw(path: &Path, field: &str, raw_value: &str) -> Result<(), String> {
    // One change at a time: the tool changes settings while a download it runs finishes, and each change reads the
    // file and writes it whole.
    static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _changing = CHANGING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !is_jsonc(path) {
        return Err(format!("{}: only a settings.jsonc can be changed here", path.display()));
    }
    let name = path.display().to_string();
    let source = fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    if !parse_jsonc(&source, &name)?.is_object() {
        return Err(format!("{name}: expected a JSON object"));
    }
    let original = String::from_utf8(source).map_err(|_| format!("{name}: not UTF-8"))?;
    let (bom, original) = match original.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest.to_owned()),
        None => ("", original),
    };
    let chars: Vec<char> = original.chars().collect();
    let blank: Vec<char> = blank_jsonc(&original).chars().collect();
    let (found, last_end) = top_level_value(&blank, field);
    let mut out: String;
    if let Some((start, end)) = found {
        out = chars[..start].iter().collect();
        out.push_str(raw_value);
        out.extend(&chars[end..]);
    } else {
        // A new field after the last one (or inside empty braces).
        let close = blank.iter().rposition(|c| *c == '}').ok_or_else(|| format!("{name}: expected a JSON object"))?;
        let key = serde_json::Value::String(field.to_owned()).to_string();
        match last_end {
            Some(end) => {
                out = chars[..end].iter().collect();
                out.push_str(&format!(",\n  {key}: {raw_value}"));
                out.extend(&chars[end..]);
            }
            None => {
                out = chars[..close].iter().collect();
                out.push_str(&format!("\n  {key}: {raw_value}\n"));
                out.extend(&chars[close..]);
            }
        }
    }
    write_atomic(path, &format!("{bom}{out}"))
}

fn json_to_lua(lua: &Lua, value: &serde_json::Value, name: &str) -> Result<Value, String> {
    use serde_json::Value as Json;
    let fail = |e: mlua::Error| e.to_string();
    Ok(match value {
        Json::Null => Value::Nil,
        Json::Bool(value) => Value::Boolean(*value),
        Json::Number(number) => match number.as_i64() {
            Some(integer) => Value::Integer(integer),
            None => Value::Number(number.as_f64().ok_or_else(|| format!("{name}: bad number"))?),
        },
        Json::String(text) => Value::String(lua.create_string(text).map_err(fail)?),
        Json::Array(items) => {
            let table = lua.create_table().map_err(fail)?;
            for (at, item) in items.iter().enumerate() {
                table.raw_set(at + 1, json_to_lua(lua, item, name)?).map_err(fail)?;
            }
            Value::Table(table)
        }
        Json::Object(fields) => {
            let table = lua.create_table().map_err(fail)?;
            for (key, item) in fields {
                table.raw_set(key.as_str(), json_to_lua(lua, item, name)?).map_err(fail)?;
            }
            Value::Table(table)
        }
    })
}

/// The file that `path` in the settings of the folder `base` names, where it is now (`layout`).
pub(crate) fn resolve(path: &str, base: &Path) -> Result<PathBuf, String> {
    Ok(crate::layout::current(&as_written(path, base)?, base))
}

fn as_written(path: &str, base: &Path) -> Result<PathBuf, String> {
    if path.is_empty() {
        return Err("empty path".into());
    }
    if path == "~" {
        return home();
    }
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        return Ok(home()?.join(rest));
    }
    let path = Path::new(path);
    Ok(if path.is_absolute() {
        path.to_owned()
    } else {
        base.join(path)
    })
}

// The shipped table is the single source of truth for the standard layout.
#[cfg(test)]
const DEFAULT_ROMAJI: &str = include_str!("../../examples/romaji.tsv");

const DEFAULT_SYMBOLS: &str = include_str!("../../examples/symbols.tsv");

const DEFAULT_BINDINGS: &str = include_str!("../../examples/bindings.tsv");

#[cfg(test)]
fn default_romaji_lua() -> String {
    crate::romaji_tsv::to_lua(DEFAULT_ROMAJI, "examples/romaji.tsv").unwrap()
}

pub(crate) fn reset_instruction_limit(lua: &Lua) -> Result<(), String> {
    let ticks = Arc::new(AtomicUsize::new(0));
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(1000),
        move |_, _| {
            if ticks.fetch_add(1, Ordering::Relaxed) > 100 {
                return Err(mlua::Error::RuntimeError(
                    "Lua instruction limit exceeded".into(),
                ));
            }
            Ok(VmState::Continue)
        },
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn sandbox() -> Result<Lua, String> {
    // No io, os, package, debug or native modules.
    let lua = Lua::new_with(
        StdLib::TABLE | StdLib::STRING | StdLib::MATH,
        LuaOptions::default(),
    )
    .map_err(|e| e.to_string())?;
    // Lua's base library still exposes dofile/loadfile even when IO is not enabled.
    for name in [
        "dofile", "loadfile", "require", "io", "os", "package", "debug",
    ] {
        lua.globals()
            .set(name, Value::Nil)
            .map_err(|e| e.to_string())?;
    }
    lua.set_memory_limit(8 * 1024 * 1024)
        .map_err(|e| e.to_string())?;
    reset_instruction_limit(&lua)?;
    Ok(lua)
}

pub(crate) fn execute_source(source: &[u8], name: &str) -> Result<Lua, String> {
    if source.len() > 1024 * 1024 {
        return Err(format!("{name}: Lua file exceeds 1 MiB"));
    }
    let lua = sandbox()?;
    let value: Value = lua
        .load(source)
        .set_name(name)
        .set_mode(ChunkMode::Text)
        .eval()
        .map_err(|e| format!("{name}: {e}"))?;
    if !matches!(value, Value::Table(_)) {
        return Err(format!("{name}: expected `return {{...}}`"));
    }
    // Store the returned table for use after execute(). The Lua instance owns its values.
    lua.set_named_registry_value("kakiume_config", value)
        .map_err(|e| e.to_string())?;
    Ok(lua)
}

// A settings file: `settings.jsonc`.
fn execute(path: &Path) -> Result<Lua, String> {
    let name = path.display().to_string();
    if !is_jsonc(path) {
        return Err(format!("{name}: settings file must be settings.jsonc"));
    }
    let source = fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    if source.len() > 1024 * 1024 {
        return Err(format!("{name}: file exceeds 1 MiB"));
    }
    let json = parse_jsonc(&source, &name)?;
    if !json.is_object() {
        return Err(format!("{name}: expected a JSON object ({{...}})"));
    }
    let lua = sandbox()?;
    let table = json_to_lua(&lua, &json, &name)?;
    lua.set_named_registry_value("kakiume_config", table)
        .map_err(|e| e.to_string())?;
    Ok(lua)
}

fn is_tsv(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("tsv"))
}

fn read_text(path: &Path) -> Result<String, String> {
    let name = path.display().to_string();
    let source = fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    String::from_utf8(source).map_err(|_| format!("{name}: not UTF-8"))
}

// The character table: a `romaji.tsv` (see romaji_tsv.rs).
fn execute_romaji(path: &Path) -> Result<Lua, String> {
    let name = path.display().to_string();
    if !is_tsv(path) {
        return Err(format!("{name}: the character table is a .tsv file (docs/romaji.md)"));
    }
    let source = read_text(path)?;
    execute_source(crate::romaji_tsv::to_lua(&source, &name)?.as_bytes(), &name)
}

// `final.tsv`: the rules that apply only where the input ends (a trailing `n` is "ん"). They must not
// repeat a key of the character table, so this runs after it.
fn load_final(path: &Path, result: &mut Settings) -> Result<(), String> {
    let name = path.display().to_string();
    if !is_tsv(path) {
        return Err(format!("{name}: the end-of-input rules are a .tsv file (docs/romaji.md)"));
    }
    let source = read_text(path)?;
    let lua = execute_source(crate::romaji_tsv::final_to_lua(&source, &name)?.as_bytes(), &name)?;
    apply_final(result, &returned_table(&lua)?, &name)
}

// `bindings.tsv`: which key runs which command (the whole table, not additions to the standard one).
fn load_bindings(
    path: &Path,
) -> Result<(crate::bindings_tsv::Bindings, crate::bindings_tsv::Sequences), String> {
    let name = path.display().to_string();
    if !is_tsv(path) {
        return Err(format!("{name}: the key assignments are a .tsv file (docs/keyevent.md)"));
    }
    let table = crate::bindings_tsv::load(&read_text(path)?, &name)?;
    for line in &table.ignored {
        crate::diag::warn(&format!("bindings_line_ignored line={line}"));
    }
    Ok((table.bindings, table.sequences))
}

// `symbols.tsv`: candidates, autocursor rules, and pair combinations.
fn load_symbols(path: &Path, result: &mut Settings) -> Result<(), String> {
    let name = path.display().to_string();
    if !is_tsv(path) {
        return Err(format!("{name}: the symbols are a .tsv file (docs/romaji.md)"));
    }
    let source = read_text(path)?;
    let lua = execute_source(crate::romaji_tsv::symbols_to_lua(&source, &name)?.as_bytes(), &name)?;
    let (symbols, autocursor, pairs) = parse_symbol_groups(&returned_table(&lua)?, &name)?;
    result.symbols = symbols;
    result.autocursor = autocursor;
    result.symbol_pairs = pairs;
    Ok(())
}

pub(crate) type SymbolGroups = (Vec<Vec<String>>, Vec<AutocursorRule>, Vec<Vec<String>>);

pub(crate) fn parse_symbol_groups(root: &Table, name: &str) -> Result<SymbolGroups, String> {
    Ok((
        parse_symbols(root, name)?,
        parse_autocursor(root, name)?,
        parse_pairs(root, name)?,
    ))
}

pub(crate) fn returned_table(lua: &Lua) -> Result<Table, String> {
    lua.named_registry_value("kakiume_config")
        .map_err(|e| e.to_string())
}

fn field_string(table: &Table, field: &str) -> Result<Option<String>, String> {
    match table.get::<Value>(field).map_err(|e| e.to_string())? {
        Value::Nil => Ok(None),
        Value::String(s) => s
            .to_str()
            .map(|s| Some(s.to_owned()))
            .map_err(|e| e.to_string()),
        _ => Err(format!("{field} must be a UTF-8 string")),
    }
}

fn rule_string(value: Value, name: &str, key: &str) -> Result<String, String> {
    let Value::String(value) = value else {
        return Err(format!(
            "{name}: invalid romaji value for {key:?}: expected string"
        ));
    };
    let text = value
        .to_str()
        .map_err(|e| format!("{name}: {e}"))?
        .to_owned();
    if text.is_empty() || text.contains('\0') {
        return Err(format!("{name}: invalid romaji value for {key:?}"));
    }
    Ok(text)
}

fn indexed_values(table: Table, name: &str, key: &str) -> Result<Vec<Value>, String> {
    let mut values = Vec::new();
    for entry in table.pairs::<Value, Value>() {
        let (index, value) = entry.map_err(|e| e.to_string())?;
        let Value::Integer(index) = index else {
            return Err(format!("{name}: invalid list index for {key:?}"));
        };
        if !(1..=9).contains(&index) {
            return Err(format!("{name}: invalid list index for {key:?}"));
        }
        values.push((index, value));
    }
    values.sort_by_key(|(index, _)| *index);
    if values.is_empty()
        || values
            .iter()
            .enumerate()
            .any(|(i, (index, _))| *index != (i + 1) as i64)
    {
        return Err(format!(
            "{name}: the list for {key:?} must be a dense list of 1..9 entries"
        ));
    }
    Ok(values.into_iter().map(|(_, value)| value).collect())
}

pub(crate) fn parse_alternatives(value: Value) -> Result<TextOutput, String> {
    let Value::Table(table) = value else {
        return Err("alternatives must be a list".into());
    };
    let mut alternatives = Vec::new();
    for value in indexed_values(table, "alternatives", "alternatives")? {
        let text = rule_string(value, "alternatives", "alternatives")?;
        if text.len() > 16 * 1024 {
            return Err("alternative exceeds 16 KiB".into());
        }
        if alternatives.contains(&text) {
            return Err("duplicate alternative".into());
        }
        alternatives.push(text);
    }
    if alternatives.len() < 2 {
        return Err("alternatives requires 2..9 readings".into());
    }
    Ok(TextOutput {
        text: alternatives[0].clone(),
        convert: true,
        split: false,
        merge: false,
        reading: None,
        alternatives,
    })
}

pub(crate) fn parse_rule(value: Value, name: &str, key: &str) -> Result<RomajiRule, String> {
    match value {
        Value::String(_) => Ok(RomajiRule::Output(rule_string(value, name, key)?)),
        Value::Table(table) => {
            let alternatives = table
                .raw_get::<Value>("alternatives")
                .map_err(|e| e.to_string())?;
            if !matches!(alternatives, Value::Nil) {
                if table.clone().pairs::<Value, Value>().count() != 1 {
                    return Err("alternatives accepts only its own field".into());
                }
                return parse_alternatives(alternatives).map(RomajiRule::Text);
            }
            let macro_name = table.raw_get::<Value>("macro").map_err(|e| e.to_string())?;
            if !matches!(macro_name, Value::Nil) {
                return Err("macro is unsupported".into());
            }
            let confirmed = table.raw_get::<Value>("confirmed").map_err(|e| e.to_string())?;
            if !matches!(confirmed, Value::Nil) {
                return parse_confirmed(&table, confirmed, name, key);
            }
            let text = table.raw_get::<Value>("text").map_err(|e| e.to_string())?;
            if !matches!(text, Value::Nil) {
                for field in table.clone().pairs::<Value, Value>() {
                    let (field, _) = field.map_err(|e| e.to_string())?;
                    if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| matches!(s.as_ref(), "text" | "convert" | "reading" | "restruct" | "split" | "merge")))
                    {
                        return Err(format!("{name}: invalid text rule for {key:?}"));
                    }
                }
                let convert = match table
                    .raw_get::<Value>("convert")
                    .map_err(|e| e.to_string())?
                {
                    Value::Nil => false,
                    Value::Boolean(value) => value,
                    _ => return Err(format!("{name}: convert for {key:?} must be a boolean")),
                };
                // restruct sets both; split and merge refine it.
                let flag = |field: &str, default: bool| -> Result<bool, String> {
                    match table.raw_get::<Value>(field).map_err(|e| e.to_string())? {
                        Value::Nil => Ok(default),
                        Value::Boolean(value) => Ok(value),
                        _ => Err(format!("{name}: {field} for {key:?} must be a boolean")),
                    }
                };
                let restruct = flag("restruct", convert)?;
                let split = flag("split", restruct)?;
                let merge = flag("merge", restruct)?;
                let reading = match table
                    .raw_get::<Value>("reading")
                    .map_err(|e| e.to_string())?
                {
                    Value::Nil => None,
                    value => Some(rule_string(value, name, key)?),
                };
                if convert && reading.is_some() {
                    return Err(format!(
                        "{name}: reading for {key:?} requires convert = false"
                    ));
                }
                return Ok(RomajiRule::Text(TextOutput {
                    text: rule_string(text, name, key)?,
                    convert,
                    split,
                    merge,
                    reading,
                    alternatives: Vec::new(),
                }));
            }
            for (field, moved) in [
                (
                    "candidates",
                    "the top-level `symbols` list (the first output stays a plain string rule)",
                ),
                (
                    "pairs",
                    "the top-level `brackets` list (type each bracket with its own rule)",
                ),
                ("final", "the top-level `final` table"),
            ] {
                let found = table.raw_get::<Value>(field).map_err(|e| e.to_string())?;
                if !matches!(found, Value::Nil) {
                    return Err(format!(
                        "{name}: `{field}` in the rule for {key:?} was removed; use {moved}"
                    ));
                }
            }
            for field in table.clone().pairs::<Value, Value>() {
                let (field, _) = field.map_err(|e| e.to_string())?;
                if !matches!(field, Value::Integer(1 | 2)) {
                    return Err(format!("{name}: invalid carry rule for {key:?}"));
                }
            }
            let output = rule_string(
                table.raw_get::<Value>(1).map_err(|e| e.to_string())?,
                name,
                key,
            )?;
            let pending = rule_string(
                table.raw_get::<Value>(2).map_err(|e| e.to_string())?,
                name,
                key,
            )?;
            Ok(RomajiRule::Carry {
                output,
                pending: kept_input(&pending, name, key)?,
            })
        }
        _ => Err(format!("{name}: invalid romaji value for {key:?}")),
    }
}

// The input a rule keeps. It is shorter than the key, so that reading it again comes to an end.
fn kept_input(pending: &str, name: &str, key: &str) -> Result<Vec<Chord>, String> {
    if pending.len() >= key.len()
        || !pending
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'-' || b == b'\'')
    {
        return Err(format!("{name}: invalid pending input for {key:?}: use a shorter lowercase romaji string"));
    }
    Ok(Chord::tokens_from_str(pending))
}

// `{confirmed = "公", reading = "こう", output = "えん", pending = "s"}`; all but `confirmed` may be left out.
fn parse_confirmed(
    table: &Table,
    confirmed: Value,
    name: &str,
    key: &str,
) -> Result<RomajiRule, String> {
    for field in table.clone().pairs::<Value, Value>() {
        let (field, _) = field.map_err(|e| e.to_string())?;
        if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| matches!(s.as_ref(), "confirmed" | "reading" | "output" | "pending")))
        {
            return Err(format!("{name}: invalid confirmed rule for {key:?}"));
        }
    }
    let optional = |field: &str| -> Result<Option<String>, String> {
        match table.raw_get::<Value>(field).map_err(|e| e.to_string())? {
            Value::Nil => Ok(None),
            value => rule_string(value, name, key).map(Some),
        }
    };
    Ok(RomajiRule::Confirmed {
        confirmed: TextOutput::confirmed(rule_string(confirmed, name, key)?, optional("reading")?),
        output: optional("output")?.unwrap_or_default(),
        pending: optional("pending")?
            .map(|pending| kept_input(&pending, name, key))
            .transpose()?
            .unwrap_or_default(),
    })
}

pub(crate) fn apply_romaji(result: &mut Settings, root: &Table, name: &str) -> Result<(), String> {
    let map = match root.get::<Value>("romaji").map_err(|e| e.to_string())? {
        Value::Table(t) => t,
        _ => return Err(format!("{name}: expected `return {{ romaji = {{...}} }}`")),
    };
    result.romaji.clear();
    result.romaji_sequences.clear();
    result.max_key_len = 0;
    let mut seen = HashSet::new();
    for entry in map.pairs::<Value, Value>() {
        let (key, value) = entry.map_err(|e| e.to_string())?;
        let Value::String(key) = key else {
            return Err(format!("{name}: romaji keys must be strings"));
        };
        let key = key.to_str().map_err(|e| e.to_string())?.to_owned();
        let tokens = parse_rule_key(&key).map_err(|error| format!("{name}: {error}"))?;
        let has_chord = tokens.iter().any(|c| !c.is_single());
        let rule = parse_rule(value, name, &key)?;
        let keeps_nothing = match &rule {
            RomajiRule::Output(_) | RomajiRule::Text(_) => true,
            RomajiRule::Confirmed { pending, .. } => pending.is_empty(),
            _ => false,
        };
        if has_chord && !keeps_nothing {
            return Err(format!(
                "{name}: chords require a string or text rule for {key:?}"
            ));
        }
        if !seen.insert(tokens.clone()) {
            return Err(format!("{name}: duplicate key: {key:?}"));
        }
        if has_chord && tokens.len() > 1 {
            result.romaji_sequences.insert(tokens, rule);
            continue;
        }
        result.max_key_len = result.max_key_len.max(tokens.len());
        result.romaji.insert(tokens, rule);
    }
    result.shift_mode = match root.get::<Value>("shiftMode").map_err(|e| e.to_string())? {
        Value::Nil => None,
        Value::String(mode) => {
            let mode = mode.to_str().map_err(|e| e.to_string())?.to_owned();
            Some(ShiftMode::parse(&mode).ok_or_else(|| {
                format!("{name}: shiftMode is ignore, fallback or strict, not {mode:?}")
            })?)
        }
        _ => return Err(format!("{name}: shiftMode must be a string")),
    };
    apply_final(result, root, name)?;
    // A key string that starts with the keys of a rule is never used: that rule is decided first
    // (`input::render_with_pending` does the same for the other rules).
    let rules = &result.romaji;
    result.romaji_sequences.retain(|keys, _| {
        !(1..keys.len()).any(|len| {
            rules.get(&keys[..len]).is_some_and(|rule| !matches!(rule, RomajiRule::Final(_)))
        })
    });
    result.symbols = parse_symbols(root, name)?;
    result.autocursor = parse_autocursor(root, name)?;
    result.symbol_pairs = parse_pairs(root, name)?;
    Ok(())
}

// `final = {N = "ん"}`: keys that are written only when the input ends (commit or
// convert), like a trailing n.
pub(crate) fn apply_final(result: &mut Settings, root: &Table, name: &str) -> Result<(), String> {
    let table = match root.get::<Value>("final").map_err(|e| e.to_string())? {
        Value::Nil => return Ok(()),
        Value::Table(table) => table,
        _ => return Err(format!("{name}: final must be a table")),
    };
    for entry in table.pairs::<Value, Value>() {
        let (key, value) = entry.map_err(|e| e.to_string())?;
        let Value::String(key) = key else {
            return Err(format!("{name}: final keys must be strings"));
        };
        let key = key.to_str().map_err(|e| e.to_string())?.to_owned();
        let tokens = parse_rule_key(&key).map_err(|error| format!("{name}: {error}"))?;
        if tokens.iter().any(|c| !c.is_single()) {
            return Err(format!("{name}: final needs a key sequence, not {key:?}"));
        }
        let text = rule_string(value, name, &key)?;
        if result.romaji.contains_key(&tokens) {
            return Err(format!("{name}: duplicate key: {key:?}"));
        }
        result.max_key_len = result.max_key_len.max(tokens.len());
        result.romaji.insert(tokens, RomajiRule::Final(text));
    }
    Ok(())
}

// A list of 1.. entries without a size limit; the entries are read in order.
fn dense_list(table: Table, what: &str) -> Result<Vec<Value>, String> {
    let mut values = Vec::new();
    for entry in table.pairs::<Value, Value>() {
        let (index, value) = entry.map_err(|e| e.to_string())?;
        let Value::Integer(index) = index else {
            return Err(format!("{what} must be a list"));
        };
        values.push((index, value));
    }
    values.sort_by_key(|(index, _)| *index);
    if values.is_empty()
        || values
            .iter()
            .enumerate()
            .any(|(i, (index, _))| *index != (i + 1) as i64)
    {
        return Err(format!("{what} must be a dense, non-empty list"));
    }
    Ok(values.into_iter().map(|(_, value)| value).collect())
}

fn string_list(value: Value, what: &str, name: &str) -> Result<Vec<String>, String> {
    let Value::Table(table) = value else {
        return Err(format!("{name}: {what} must be a list of strings"));
    };
    let items = dense_list(table, what).map_err(|e| format!("{name}: {e}"))?;
    let mut texts: Vec<String> = Vec::new();
    for item in items {
        let text = rule_string(item, name, what)?;
        if texts.contains(&text) {
            return Err(format!("{name}: duplicate entry {text:?} in {what}"));
        }
        texts.push(text);
    }
    Ok(texts)
}

// `symbols = {{"！", "‼", "❗"}, ...}`: groups of symbols that replace each other when converting.
fn parse_symbols(root: &Table, name: &str) -> Result<Vec<Vec<String>>, String> {
    let list = match root.get::<Value>("symbols").map_err(|e| e.to_string())? {
        Value::Nil => return Ok(Vec::new()),
        Value::Table(list) => list,
        _ => return Err(format!("{name}: symbols must be a list of groups")),
    };
    let mut groups = Vec::new();
    for group in dense_list(list, "symbols").map_err(|e| format!("{name}: {e}"))? {
        let group = string_list(group, "a symbols group", name)?;
        if group.len() < 2 {
            return Err(format!(
                "{name}: a symbols group needs at least 2 symbols: {group:?}"
            ));
        }
        groups.push(group);
    }
    Ok(groups)
}

// `autocursor = {"（c）", "{C}", ...}`: substring patterns with `c`/`C` cursor marker.
fn parse_autocursor(root: &Table, name: &str) -> Result<Vec<AutocursorRule>, String> {
    let list = match root.get::<Value>("autocursor").map_err(|e| e.to_string())? {
        Value::Nil => return Ok(Vec::new()),
        Value::Table(list) => list,
        _ => return Err(format!("{name}: autocursor must be a list of patterns")),
    };
    let mut rules = Vec::new();
    for item in dense_list(list, "autocursor").map_err(|e| format!("{name}: {e}"))? {
        let pattern = match item {
            Value::String(s) => s.to_str().map_err(|e| e.to_string())?.to_owned(),
            _ => return Err(format!("{name}: autocursor entry must be a string")),
        };
        let mut cursor_pos: Option<(usize, usize)> = None;
        for (byte_at, ch) in pattern.char_indices() {
            if matches!(ch, 'c' | 'C') {
                if cursor_pos.is_some() {
                    return Err(format!(
                        "{name}: autocursor entry must contain one 'c' or 'C': {pattern:?}"
                    ));
                }
                cursor_pos = Some((byte_at, byte_at + ch.len_utf8()));
            }
        }
        let Some((start, end)) = cursor_pos else {
            return Err(format!(
                "{name}: autocursor entry must contain 'c' or 'C': {pattern:?}"
            ));
        };
        let text = format!("{}{}", &pattern[..start], &pattern[end..]);
        if text.is_empty() {
            return Err(format!(
                "{name}: autocursor entry needs text around 'c': {pattern:?}"
            ));
        }
        let chars_after = pattern[end..].chars().count();
        rules.push(AutocursorRule { text, chars_after });
    }
    Ok(rules)
}

// `pairs = {{"（", "）"}, {"。", "、", "！", "？"}, ...}`: symbol combinations allowed together.
fn parse_pairs(root: &Table, name: &str) -> Result<Vec<Vec<String>>, String> {
    let list = match root.get::<Value>("pairs").map_err(|e| e.to_string())? {
        Value::Nil => return Ok(Vec::new()),
        Value::Table(list) => list,
        _ => return Err(format!("{name}: pairs must be a list of groups")),
    };
    let mut groups = Vec::new();
    for group in dense_list(list, "pairs").map_err(|e| format!("{name}: {e}"))? {
        let Value::Table(table) = group else {
            return Err(format!("{name}: a pairs group must be a list of symbols"));
        };
        let mut symbols: Vec<String> = Vec::new();
        for value in dense_list(table, "a pairs group").map_err(|e| format!("{name}: {e}"))? {
            let text = match value {
                Value::String(s) => s.to_str().map_err(|e| e.to_string())?.to_owned(),
                _ => return Err(format!("{name}: invalid symbol in pairs group")),
            };
            if text.is_empty() {
                return Err(format!("{name}: empty symbol in pairs group"));
            }
            if !symbols.contains(&text) {
                symbols.push(text);
            }
        }
        if symbols.len() < 2 {
            return Err(format!(
                "{name}: a pairs group needs at least 2 symbols: {symbols:?}"
            ));
        }
        groups.push(symbols);
    }
    Ok(groups)
}

fn color(table: &Table, field: &str) -> Result<Option<u32>, String> {
    let Some(value) = field_string(table, field)? else {
        return Ok(None);
    };
    if value.len() != 7
        || !value.starts_with('#')
        || !value[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(format!("appearance.{field} must be #RRGGBB"));
    }
    Ok(Some(
        u32::from_str_radix(&value[1..], 16).map_err(|e| e.to_string())?,
    ))
}

fn parse_style(root: &Table, field: &str, default: Style) -> Result<Style, String> {
    match root.get::<Value>(field).map_err(|e| e.to_string())? {
        Value::Nil => Ok(default),
        Value::Table(t) => {
            let underline = match field_string(&t, "underline")
                .map_err(|error| format!("appearance.{field}: {error}"))?.as_deref() {
                None => default.underline,
                Some("none") => Underline::None,
                Some("solid") => Underline::Solid,
                Some("dotted") => Underline::Dotted,
                Some("bold") => Underline::Bold,
                Some("wavy") => Underline::Wavy,
                Some("bold_wavy") => Underline::BoldWavy,
                Some(_) => return Err(format!("appearance.{field}.underline must be none, solid, dotted, bold, wavy or bold_wavy")),
            };
            Ok(Style {
                foreground: color(&t, "foreground")?,
                background: color(&t, "background")?,
                underline,
            })
        }
        _ => Err(format!("appearance.{field} must be a table")),
    }
}

fn parse_conversion(
    options: &mut crate::neural::Options,
    settings: &Table,
    base: &Path,
) -> Result<(), String> {
    let table = match settings
        .get::<Value>("conversion")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => return Ok(()),
        Value::Table(table) => table,
        _ => return Err("conversion must be a table".into()),
    };
    for field in table.clone().pairs::<Value, Value>() {
        let (key, _) = field.map_err(|e| e.to_string())?;
        if !matches!(key, Value::String(ref key) if key.to_str().is_ok_and(|key| matches!(key.as_ref(), "backend" | "model" | "model_version" | "inference_limit" | "candidates" | "threads" | "gpu_layers" | "margin" | "live_window" | "live_context" | "english" | "numbers")))
        {
            return Err("unknown conversion field".into());
        }
    }
    if let Some(backend) = field_string(&table, "backend")? {
        options.backend = match backend.as_str() {
            "zenz" => crate::neural::Backend::Zenz,
            "dictionary" => crate::neural::Backend::Dictionary,
            _ => return Err("conversion.backend must be zenz or dictionary".into()),
        };
    }
    if let Some(model) = field_string(&table, "model")? {
        if model.contains('\0') {
            return Err("conversion.model contains NUL".into());
        }
        options.model = resolve(&model, base)?;
    }
    if let Some(version) = field_string(&table, "model_version")? {
        match version.as_str() {
            // v3 is no longer supported; ignore it so existing settings keep working.
            "v3" | "v3.2" => (),
            _ => return Err("conversion.model_version must be v3.2".into()),
        }
        options.right_context = true;
    }
    let integer = |field: &str, default: i64, min, max| -> Result<i64, String> {
        match table.get::<Value>(field).map_err(|e| e.to_string())? {
            Value::Nil => Ok(default),
            Value::Integer(value) if (min..=max).contains(&value) => Ok(value),
            _ => Err(format!(
                "conversion.{field} must be an integer in {min}..{max}"
            )),
        }
    };
    options.inference_limit =
        integer("inference_limit", options.inference_limit as i64, 1, 8)? as usize;
    // 0 lists every candidate the search finds.
    if let Some(limit) = match table
        .get::<Value>("candidates")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => None,
        Value::Integer(value) if (0..=10_000).contains(&value) => Some(value as usize),
        _ => return Err("conversion.candidates must be an integer in 0..10000".into()),
    } {
        options.candidates = if limit == 0 { usize::MAX } else { limit };
    }
    options.live_window = integer("live_window", options.live_window as i64, 0, 400)? as usize;
    options.live_context = integer("live_context", options.live_context as i64, 0, 128)? as usize;
    options.threads = integer("threads", options.threads as i64, 1, 64)? as i32;
    options.gpu_layers = integer("gpu_layers", options.gpu_layers as i64, 0, 999)? as u32;
    for (field, slot) in [
        ("english", &mut options.english),
        ("numbers", &mut options.numbers),
    ] {
        match table.get::<Value>(field).map_err(|e| e.to_string())? {
            Value::Nil => (),
            Value::Boolean(value) => *slot = value,
            _ => return Err(format!("conversion.{field} must be a boolean")),
        }
    }
    match table.get::<Value>("margin").map_err(|e| e.to_string())? {
        Value::Nil => (),
        Value::Integer(value) if (0..=100).contains(&value) => options.margin = value as f32,
        Value::Number(value) if (0.0..=100.0).contains(&value) => options.margin = value as f32,
        _ => return Err("conversion.margin must be a number in 0..100".into()),
    }
    Ok(())
}

fn parse_learning(
    settings: &Table,
    base: &Path,
    lazy: bool,
) -> Result<Option<Arc<crate::learning::Store>>, String> {
    let Some((path, zenz_margin, min_length)) = learning_options(settings, base)? else {
        return Ok(None);
    };
    let store = crate::learning::Store::open_lazy(path, zenz_margin).in_folder(base);
    if !lazy {
        store.refresh()?;
    }
    Ok(Some(Arc::new(store.with_min_length(min_length))))
}

/// The history file, `zenz_margin` and `min_length`; `None` when learning is off.
fn learning_options(
    settings: &Table,
    base: &Path,
) -> Result<Option<(PathBuf, f32, usize)>, String> {
    // Unit tests never read or write a history file unless they configure one.
    let mut enabled = !cfg!(test);
    let mut path = crate::layout::app_path(base, "learning.tsv");
    let mut zenz_margin = 2.0f32;
    let mut min_length = 3usize;
    match settings
        .get::<Value>("learning")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => (),
        Value::Table(table) => {
            enabled = true;
            for field in table.clone().pairs::<Value, Value>() {
                let (key, _) = field.map_err(|e| e.to_string())?;
                if !matches!(key, Value::String(ref key) if key.to_str().is_ok_and(|key| matches!(key.as_ref(), "enabled" | "path" | "zenz_margin" | "min_length")))
                {
                    return Err("unknown learning field".into());
                }
            }
            match table.get::<Value>("enabled").map_err(|e| e.to_string())? {
                Value::Nil => (),
                Value::Boolean(value) => enabled = value,
                _ => return Err("learning.enabled must be a boolean".into()),
            }
            if let Some(file) = field_string(&table, "path")? {
                if file.contains('\0') {
                    return Err("learning.path contains NUL".into());
                }
                path = resolve(&file, base)?;
            }
            match table
                .get::<Value>("zenz_margin")
                .map_err(|e| e.to_string())?
            {
                Value::Nil => (),
                Value::Integer(value) if (0..=100).contains(&value) => zenz_margin = value as f32,
                Value::Number(value) if (0.0..=100.0).contains(&value) => {
                    zenz_margin = value as f32
                }
                _ => return Err("learning.zenz_margin must be a number in 0..100".into()),
            }
            match table
                .get::<Value>("min_length")
                .map_err(|e| e.to_string())?
            {
                Value::Nil => (),
                Value::Integer(value) if (1..=20).contains(&value) => min_length = value as usize,
                _ => return Err("learning.min_length must be an integer in 1..20".into()),
            }
        }
        _ => return Err("learning must be a table".into()),
    }
    Ok(enabled.then_some((path, zenz_margin, min_length)))
}

fn user_dictionary_options(
    settings: &Table,
    base: &Path,
) -> Result<Option<(PathBuf, f32)>, String> {
    // Unit tests never read a user dictionary unless they configure one.
    let mut enabled = !cfg!(test);
    let mut path = crate::layout::user_path(base, "user_dictionary.tsv");
    let mut zenz_margin = crate::userdict::DEFAULT_GUARD_MARGIN;
    match settings
        .get::<Value>("user_dictionary")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => (),
        Value::Table(table) => {
            enabled = true;
            for field in table.clone().pairs::<Value, Value>() {
                let (key, _) = field.map_err(|e| e.to_string())?;
                if !matches!(key, Value::String(ref key) if key.to_str().is_ok_and(|key| matches!(key.as_ref(), "enabled" | "path" | "zenz_margin")))
                {
                    return Err("unknown user_dictionary field".into());
                }
            }
            match table.get::<Value>("enabled").map_err(|e| e.to_string())? {
                Value::Nil => (),
                Value::Boolean(value) => enabled = value,
                _ => return Err("user_dictionary.enabled must be a boolean".into()),
            }
            if let Some(file) = field_string(&table, "path")? {
                if file.contains('\0') {
                    return Err("user_dictionary.path contains NUL".into());
                }
                path = resolve(&file, base)?;
            }
            match table
                .get::<Value>("zenz_margin")
                .map_err(|e| e.to_string())?
            {
                Value::Nil => (),
                Value::Integer(value) if (0..=100).contains(&value) => zenz_margin = value as f32,
                Value::Number(value) if (0.0..=100.0).contains(&value) => {
                    zenz_margin = value as f32
                }
                _ => return Err("user_dictionary.zenz_margin must be a number in 0..100".into()),
            }
        }
        _ => return Err("user_dictionary must be a table".into()),
    }
    Ok(enabled.then_some((path, zenz_margin)))
}

/// Files the kakiume tool edits, as configured by a settings.jsonc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PersonalFiles {
    /// Conversion history journal, unless learning is disabled.
    pub learning: Option<PathBuf>,
    /// User dictionary, unless disabled.
    pub user_dictionary: Option<PathBuf>,
    /// Primary compiled dictionary (`kakiume-binary`), if present.
    pub dictionary: Option<PathBuf>,
    /// All active dictionaries discovered in `dictionaries/` and configured in settings.jsonc.
    pub dictionaries: Vec<PathBuf>,
    /// The character table (`romaji.tsv`).
    pub romaji: Option<PathBuf>,
    /// The symbol and bracket groups (`symbols.tsv`), if configured.
    pub symbols: Option<PathBuf>,
    /// The rules for the end of the input (`final.tsv`), if configured.
    pub final_rules: Option<PathBuf>,
    /// The key assignments (`bindings.tsv`), if configured.
    pub bindings: Option<PathBuf>,
}

/// Whether the input method can load this `settings.jsonc` and the files it names: what it does when it starts.
pub fn check_settings(path: &Path) -> Result<(), String> {
    load_light(path, true).map(|_| ())
}

/// Checks the text of a `romaji.tsv` the way loading it would (the tool checks while it edits).
pub fn check_romaji(source: &str, name: &str) -> Result<(), String> {
    let lua = execute_source(crate::romaji_tsv::to_lua(source, name)?.as_bytes(), name)?;
    apply_romaji(&mut defaults()?, &returned_table(&lua)?, name)
}

/// Checks the text of a `symbols.tsv` the way loading it would (the tool checks while it edits).
pub fn check_symbols(source: &str, name: &str) -> Result<(), String> {
    let lua = execute_source(crate::romaji_tsv::symbols_to_lua(source, name)?.as_bytes(), name)?;
    parse_symbol_groups(&returned_table(&lua)?, name).map(|_| ())
}

/// Checks the text of a `bindings.tsv` the tool is about to save (it checks while it edits, too):
/// loading it must work, and every assignment in it.
pub fn check_bindings(source: &str, name: &str) -> Result<(), String> {
    crate::bindings_tsv::check(source, name)
}

/// Whether loading the text of a `bindings.tsv` works.
pub fn readable_bindings(source: &str, name: &str) -> Result<(), String> {
    crate::bindings_tsv::parse(source, name).map(|_| ())
}

/// The key script `settings.jsonc` names, and what keeps the input method from loading it.
#[derive(Clone, Debug)]
pub struct KeyScriptCheck {
    pub path: PathBuf,
    pub error: Option<crate::keyscript::ScriptError>,
}

/// Reads and checks the key script as the input method does when it starts (the same Lua);
/// `None` when the settings name none, and the bundled script is used.
pub fn check_key_script(settings: &Path) -> Result<Option<KeyScriptCheck>, String> {
    let lua = execute(settings)?;
    let Some(file) = field_string(&returned_table(&lua)?, "keyevent")? else {
        return Ok(None);
    };
    let path = resolve(&file, settings.parent().unwrap_or_else(|| Path::new(".")))?;
    let error = match fs::read(&path) {
        Ok(source) => crate::keyscript::check(&KeyScript {
            source: Arc::from(source),
            source_name: path.display().to_string(),
        })
        .err(),
        Err(error) => Some(crate::keyscript::ScriptError {
            line: None,
            syntax: false,
            message: error.to_string(),
        }),
    };
    Ok(Some(KeyScriptCheck { path, error }))
}

/// The bundled standard `examples/bindings.tsv` text.
pub fn default_bindings() -> &'static str {
    DEFAULT_BINDINGS
}

/// The candidate keys which work without being in a `bindings.tsv` (`examples/candidate-bindings.tsv`).
pub fn standard_candidate_bindings() -> &'static str {
    crate::bindings_tsv::STANDARD_CANDIDATES
}

/// The names a binding's command can take, in the order the documentation lists them.
pub fn command_names() -> Vec<&'static str> {
    Command::ALL.iter().map(|(_, name)| *name).collect()
}

/// The bundled standard `examples/symbols.tsv` text.
pub fn default_symbols() -> &'static str {
    DEFAULT_SYMBOLS
}

/// Editable conversion settings read from `settings.jsonc` (without loading dictionaries or models).
#[derive(Clone, Debug, PartialEq)]
pub struct ConversionSettings {
    pub backend: String,
    pub model: String,
    pub model_resolved: PathBuf,
    pub model_version: String,
    pub inference_limit: usize,
    pub candidates: usize,
    pub threads: i32,
    pub gpu_layers: u32,
    pub margin: f64,
    pub live_window: usize,
    pub live_context: usize,
    pub english: bool,
    pub numbers: bool,
}

/// Reads the `conversion` section from `settings.jsonc` (falling back to defaults if absent).
pub fn conversion_settings(path: &Path) -> Result<ConversionSettings, String> {
    let mut options = defaults()?.conversion;
    let mut raw_model = None;
    if path.exists() {
        let lua = execute(path)?;
        let settings = returned_table(&lua)?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        parse_conversion(&mut options, &settings, base)?;
        if let Ok(Value::Table(table)) = settings.get::<Value>("conversion") {
            raw_model = field_string(&table, "model")?;
        }
    }
    Ok(ConversionSettings {
        backend: match options.backend {
            crate::neural::Backend::Zenz => "zenz".into(),
            crate::neural::Backend::Dictionary => "dictionary".into(),
        },
        model: raw_model.unwrap_or_default(),
        model_resolved: options.model,
        model_version: "v3.2".into(),
        inference_limit: options.inference_limit,
        candidates: if options.candidates == usize::MAX { 0 } else { options.candidates },
        threads: options.threads,
        gpu_layers: options.gpu_layers,
        margin: (f64::from(options.margin) * 1000.0).round() / 1000.0,
        live_window: options.live_window,
        live_context: options.live_context,
        english: options.english,
        numbers: options.numbers,
    })
}

/// Validates and writes the `conversion` section to `settings.jsonc`.
pub fn save_conversion_settings(path: &Path, value: &ConversionSettings) -> Result<(), String> {
    if !matches!(value.backend.as_str(), "zenz" | "dictionary") {
        return Err("conversion.backend must be zenz or dictionary".into());
    }
    if value.model.contains('\0') {
        return Err("conversion.model contains NUL".into());
    }
    if value.model_version != "v3.2" {
        return Err("conversion.model_version must be v3.2".into());
    }
    if !(1..=8).contains(&value.inference_limit) {
        return Err("conversion.inference_limit must be an integer in 1..8".into());
    }
    if value.candidates > 10_000 {
        return Err("conversion.candidates must be an integer in 0..10000".into());
    }
    if !(1..=64).contains(&value.threads) {
        return Err("conversion.threads must be an integer in 1..64".into());
    }
    if value.gpu_layers > 999 {
        return Err("conversion.gpu_layers must be an integer in 0..999".into());
    }
    if !value.margin.is_finite() || !(0.0..=100.0).contains(&value.margin) {
        return Err("conversion.margin must be a number in 0..100".into());
    }
    if value.live_window > 400 {
        return Err("conversion.live_window must be an integer in 0..400".into());
    }
    if value.live_context > 128 {
        return Err("conversion.live_context must be an integer in 0..128".into());
    }
    let mut obj = serde_json::Map::new();
    obj.insert("backend".into(), serde_json::json!(value.backend));
    let model = value.model.trim();
    if !model.is_empty() {
        obj.insert("model".into(), serde_json::json!(model));
    }
    obj.insert("model_version".into(), serde_json::json!(value.model_version));
    obj.insert("threads".into(), serde_json::json!(value.threads));
    obj.insert("gpu_layers".into(), serde_json::json!(value.gpu_layers));
    obj.insert("inference_limit".into(), serde_json::json!(value.inference_limit));
    obj.insert("candidates".into(), serde_json::json!(value.candidates));
    obj.insert("english".into(), serde_json::json!(value.english));
    obj.insert("numbers".into(), serde_json::json!(value.numbers));
    let margin = (value.margin * 1000.0).round() / 1000.0;
    obj.insert("margin".into(), serde_json::json!(margin));
    obj.insert("live_window".into(), serde_json::json!(value.live_window));
    obj.insert("live_context".into(), serde_json::json!(value.live_context));
    set_setting_json(path, "conversion", &serde_json::Value::Object(obj))
}

fn read_dictionary_entries(path: &Path) -> Result<Vec<serde_json::Value>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let name = path.display().to_string();
    let source = fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    let json = parse_jsonc(&source, &name)?;
    Ok(json
        .get("dictionaries")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn binary_entry_path(entry: &serde_json::Value) -> Option<&str> {
    if entry.get("format").and_then(serde_json::Value::as_str) != Some("kakiume-binary") {
        return None;
    }
    entry.get("path").and_then(serde_json::Value::as_str)
}

fn normalized_rel(path: &str) -> String {
    path.replace('\\', "/")
}

/// Returns the configured `kakiume-binary` dictionary `path` strings in `settings.jsonc`.
pub fn configured_binary_dictionaries(path: &Path) -> Result<Vec<String>, String> {
    Ok(read_dictionary_entries(path)?
        .iter()
        .filter_map(|e| binary_entry_path(e).map(str::to_owned))
        .collect())
}

/// Adds or updates a primary `kakiume-binary` dictionary entry in `settings.jsonc`,
/// keeping any additional dictionaries intact.
pub fn upsert_binary_dictionary(path: &Path, setting: &str) -> Result<(), String> {
    let target_name = Path::new(setting).file_name().and_then(|n| n.to_str());
    let mut entries: Vec<serde_json::Value> = read_dictionary_entries(path)?
        .into_iter()
        .filter(|entry| {
            !binary_entry_path(entry).is_some_and(|p| {
                normalized_rel(p) == normalized_rel(setting)
                    || Path::new(p).file_name().and_then(|n| n.to_str()) == target_name
            })
        })
        .collect();
    entries.insert(
        0,
        serde_json::json!({ "format": "kakiume-binary", "path": setting }),
    );
    set_setting_json(path, "dictionaries", &serde_json::Value::Array(entries))
}

/// Appends a `kakiume-binary` entry to `dictionaries` in `settings.jsonc` unless already present.
pub fn add_binary_dictionary(path: &Path, setting: &str) -> Result<(), String> {
    let want = normalized_rel(setting);
    let mut entries = read_dictionary_entries(path)?;
    if !entries
        .iter()
        .any(|entry| binary_entry_path(entry).is_some_and(|p| normalized_rel(p) == want))
    {
        entries.push(serde_json::json!({ "format": "kakiume-binary", "path": setting }));
        set_setting_json(path, "dictionaries", &serde_json::Value::Array(entries))?;
    }
    Ok(())
}

/// Removes matching `kakiume-binary` entries from `dictionaries` in `settings.jsonc`.
pub fn remove_binary_dictionary(path: &Path, setting: &str) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let want = normalized_rel(setting);
    let entries = read_dictionary_entries(path)?;
    let before = entries.len();
    let next: Vec<_> = entries
        .into_iter()
        .filter(|entry| !binary_entry_path(entry).is_some_and(|p| normalized_rel(p) == want))
        .collect();
    if next.len() == before {
        return Ok(());
    }
    set_setting_json(path, "dictionaries", &serde_json::Value::Array(next))
}

// A name in the folder without the part that only says which layout it is in (`app/dictionaries/x.kdict` and
// `dictionaries/x.kdict` are one file).
fn without_layout(name: &str) -> &str {
    name.strip_prefix("app/")
        .or_else(|| name.strip_prefix("user/"))
        .unwrap_or(name)
}

fn entry_matches_disabled(candidate: &Path, base: &Path, item: &str) -> bool {
    let want = normalized_rel(item.trim());
    if want.is_empty() {
        return false;
    }
    let rel = candidate
        .strip_prefix(base)
        .ok()
        .and_then(|p| p.to_str())
        .map(normalized_rel);
    let file_name = candidate.file_name().and_then(|n| n.to_str());
    let full = candidate.to_str().map(normalized_rel);
    rel.as_deref().map(without_layout) == Some(without_layout(&want))
        || file_name == Some(want.as_str())
        || full.as_deref() == Some(want.as_str())
        // A path in full can reach the same file another way (~/.kakiume is a link to the data folder).
        || (Path::new(&want).is_absolute()
            && fs::canonicalize(&want).is_ok_and(|want| fs::canonicalize(candidate).is_ok_and(|real| real == want)))
}

/// Returns whether a dictionary `candidate` path is listed in `disabled_dictionaries`.
pub fn dictionary_is_disabled(candidate: &Path, base: &Path, disabled: &[String]) -> bool {
    disabled
        .iter()
        .any(|item| entry_matches_disabled(candidate, base, item))
}

fn disabled_key(setting: &str) -> String {
    let norm = normalized_rel(setting.trim());
    let norm = without_layout(&norm);
    Path::new(norm)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|_| norm.starts_with("dictionaries/") || !norm.contains('/'))
        .unwrap_or(norm)
        .to_owned()
}

/// Returns the list of disabled dictionary filenames/paths from `settings.jsonc`.
pub fn disabled_dictionaries(path: &Path) -> Result<Vec<String>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let name = path.display().to_string();
    let source = fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    let json = parse_jsonc(&source, &name)?;
    match json.get("disabled_dictionaries") {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "disabled_dictionaries entries must be strings".to_owned())
            })
            .collect(),
        _ => Err("disabled_dictionaries must be a list".into()),
    }
}

/// Enables or disables a dictionary in `settings.jsonc` via `disabled_dictionaries`.
pub fn set_dictionary_enabled(path: &Path, setting: &str, enabled: bool) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{}: settings.jsonc does not exist", path.display()));
    }
    let key = disabled_key(setting);
    if key.is_empty() {
        return Err("dictionary name must not be empty".into());
    }
    let want_norm = normalized_rel(setting.trim());
    let want_norm = without_layout(&want_norm);
    let want_name = Path::new(want_norm).file_name().and_then(|n| n.to_str());
    let matches_entry = |existing: &str| {
        let ex_norm = normalized_rel(existing.trim());
        let ex_norm = without_layout(&ex_norm);
        ex_norm == key
            || ex_norm == want_norm
            || disabled_key(ex_norm) == key
            || (enabled && !ex_norm.contains('/') && want_name == Some(ex_norm))
    };
    let mut list = disabled_dictionaries(path)?;
    if enabled {
        let before = list.len();
        list.retain(|item| !matches_entry(item));
        if list.len() == before {
            return Ok(());
        }
    } else if !list.iter().any(|item| matches_entry(item)) {
        list.push(key);
    } else {
        return Ok(());
    }
    set_setting_json(
        path,
        "disabled_dictionaries",
        &serde_json::Value::Array(list.into_iter().map(serde_json::Value::String).collect()),
    )
}

fn parse_disabled_dictionaries(settings: &Table) -> Result<Vec<String>, String> {
    match settings
        .get::<Value>("disabled_dictionaries")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => Ok(Vec::new()),
        Value::Table(t) => {
            let mut out = Vec::new();
            for item in t.sequence_values::<Value>() {
                match item.map_err(|e| e.to_string())? {
                    Value::String(s) => out.push(s.to_str().map_err(|e| e.to_string())?.to_owned()),
                    _ => return Err("disabled_dictionaries entries must be strings".into()),
                }
            }
            Ok(out)
        }
        _ => Err("disabled_dictionaries must be a list".into()),
    }
}

fn sorted_folder_files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    if !dir.is_dir() {
        return Err(format!("{}: must be a directory", dir.display()));
    }
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path.file_name().and_then(|n| n.to_str()).is_some_and(|name| {
                    !name.starts_with('.')
                        && path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case(extension))
                })
        })
        .collect();
    files.sort_by(|a, b| {
        let a_name = a.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let b_name = b.file_name().and_then(|n| n.to_str()).unwrap_or("");
        a_name.cmp(b_name)
    });
    Ok(files)
}

// The files of the folder `name` in both layouts, sorted by name; of two with one name, the one of the new layout.
fn files_of(base: &Path, name: &str, extensions: &[&str]) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in crate::layout::places(base, name) {
        for extension in extensions {
            for file in sorted_folder_files(&dir, extension)? {
                if !files.iter().any(|known| known.file_name() == file.file_name()) {
                    files.push(file);
                }
            }
        }
    }
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    Ok(files)
}

/// Returns all `.kdict` files in the `dictionaries` folder, ordered with
/// `mozc.kdict` first (if present) followed by remaining files sorted by name.
pub fn folder_dictionaries(base: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = files_of(base, "dictionaries", &["kdict"])?;
    if let Some(pos) = files
        .iter()
        .position(|p| p.file_name().is_some_and(|n| n == "mozc.kdict"))
    {
        let mozc = files.remove(pos);
        files.insert(0, mozc);
    }
    Ok(files)
}

/// Returns the user's own dictionaries (`.tsv` and `.kdict` in the `custom-dictionaries` folder), sorted by name.
pub fn folder_custom_dictionaries(base: &Path) -> Result<Vec<PathBuf>, String> {
    files_of(base, "custom-dictionaries", &["tsv", "kdict"])
}

/// Reads only the file locations from settings.jsonc; never loads dictionaries
/// or models.
pub fn personal_files(path: &Path) -> Result<PersonalFiles, String> {
    let lua = execute(path)?;
    let settings = returned_table(&lua)?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let disabled = parse_disabled_dictionaries(&settings)?;
    let mut dictionaries: Vec<PathBuf> = folder_dictionaries(base)?
        .into_iter()
        .filter(|p| !dictionary_is_disabled(p, base, &disabled))
        .collect();
    let mut seen: std::collections::HashSet<PathBuf> = dictionaries
        .iter()
        .map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.clone()))
        .collect();
    for path in folder_custom_dictionaries(base)? {
        if dictionary_is_disabled(&path, base, &disabled) {
            continue;
        }
        let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if seen.insert(key) {
            dictionaries.push(path);
        }
    }
    if let Value::Table(list) = settings
        .get::<Value>("dictionaries")
        .map_err(|e| e.to_string())?
    {
        for item in list.sequence_values::<Table>().flatten() {
            if field_string(&item, "format")?.as_deref() == Some("kakiume-binary") {
                if let Some(file) = field_string(&item, "path")? {
                    let resolved = resolve(&file, base)?;
                    if dictionary_is_disabled(&resolved, base, &disabled) {
                        continue;
                    }
                    let key = fs::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
                    if seen.insert(key) {
                        dictionaries.push(resolved);
                    }
                }
            }
        }
    }
    let dictionary = dictionaries
        .iter()
        .find(|p| p.file_name().is_some_and(|n| n == "mozc.kdict"))
        .cloned()
        .or_else(|| dictionaries.first().cloned());
    let path_of = |field: &str| -> Result<Option<PathBuf>, String> {
        field_string(&settings, field)
            .ok()
            .flatten()
            .map(|file| resolve(&file, base))
            .transpose()
    };
    Ok(PersonalFiles {
        learning: learning_options(&settings, base)?.map(|(path, ..)| path),
        user_dictionary: user_dictionary_options(&settings, base)?.map(|(path, _)| path),
        dictionary,
        dictionaries,
        romaji: path_of("romaji")?,
        symbols: path_of("symbols")?,
        final_rules: path_of("final")?,
        bindings: path_of("bindings")?,
    })
}

pub fn defaults() -> Result<Settings, String> {
    let mut result = Settings::default();
    result.preedit_style.underline = Underline::Solid;
    result.converting_style.underline = Underline::Bold;
    result.conversion.model =
        crate::layout::app_path(&crate::data_dir::data_dir()?, "models/zenz-v3.2-small-Q5_K_M.gguf");
    let script = KeyScript {
        source: Arc::from(include_bytes!("../../examples/keyevent.lua").as_slice()),
        source_name: "examples/keyevent.lua".into(),
    };
    let table = crate::bindings_tsv::load(DEFAULT_BINDINGS, "examples/bindings.tsv")?;
    (result.bindings, result.binding_sequences) = (table.bindings, table.sequences);
    result.passthrough = crate::keyscript::Runtime::load(&script)?
        .passthrough()
        .cloned()
        .unwrap_or_default();
    result.ignore = crate::keyscript::Runtime::load(&script)?
        .ignore()
        .cloned()
        .unwrap_or_default();
    result.trigger_on_press = crate::keyscript::Runtime::load(&script)?
        .trigger_on_press()
        .unwrap_or_default();
    result.key_script = Some(script);
    Ok(result)
}

#[cfg(test)]
pub(crate) fn test_romaji_tsv(extra: &str) -> String {
    let overrides: std::collections::HashSet<String> = extra
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
                return None;
            }
            trimmed.split('\t').next().map(crate::romaji_tsv::normalize_key)
        })
        .collect();
    let mut lines = Vec::new();
    for line in DEFAULT_ROMAJI.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') || overrides.is_empty() {
            lines.push(line.to_owned());
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 2 {
            lines.push(line.to_owned());
            continue;
        }
        let keys: Vec<&str> = parts[0].split(',').collect();
        let keep: Vec<bool> = keys
            .iter()
            .map(|k| !overrides.contains(&crate::romaji_tsv::normalize_key(k.trim())))
            .collect();
        if keep.iter().all(|&k| k) {
            lines.push(line.to_owned());
            continue;
        }
        if !keep.iter().any(|&k| k) {
            continue;
        }
        let filter_cells = |cell: &str| -> String {
            let items: Vec<&str> = cell.split(',').collect();
            if items.len() == keys.len() {
                items
                    .into_iter()
                    .zip(&keep)
                    .filter_map(|(v, &ok)| ok.then_some(v))
                    .collect::<Vec<_>>()
                    .join(",")
            } else {
                cell.to_owned()
            }
        };
        let mut rebuilt = vec![filter_cells(parts[0]), filter_cells(parts[1])];
        for extra_col in &parts[2..] {
            if !extra_col.starts_with('#') && !extra_col.starts_with('@') {
                rebuilt.push(filter_cells(extra_col));
            } else {
                rebuilt.push((*extra_col).to_owned());
            }
        }
        lines.push(rebuilt.join("\t"));
    }
    // The shipped table ends under [[final]]: these are ordinary rules.
    lines.push("[[romaji]]".to_owned());
    lines.push(extra.to_owned());
    lines.join("\n")
}

#[cfg(test)]
pub(crate) fn test_settings() -> Result<Settings, String> {
    let mut settings = defaults()?;
    let lua = execute_source(default_romaji_lua().as_bytes(), "test romaji.tsv")?;
    apply_romaji(&mut settings, &returned_table(&lua)?, "test romaji.tsv")?;
    let source = crate::romaji_tsv::symbols_to_lua(DEFAULT_SYMBOLS, "examples/symbols.tsv")?;
    let lua = execute_source(source.as_bytes(), "test symbols.tsv")?;
    (settings.symbols, settings.autocursor, settings.symbol_pairs) =
        parse_symbol_groups(&returned_table(&lua)?, "test symbols.tsv")?;
    Ok(settings)
}

pub fn load(path: &Path, missing_is_default: bool) -> Result<Settings, String> {
    load_with_options(path, missing_is_default, false, &mut Vec::new())
}

pub(crate) fn load_light(path: &Path, missing_is_default: bool) -> Result<Settings, String> {
    load_with_options(path, missing_is_default, true, &mut Vec::new())
}

/// [`load_light`] which adds to `named` the files the settings name, as far as they are read, each as it was
/// just before.
pub(crate) fn load_naming(path: &Path, named: &mut crate::reload::Stamp) -> Result<Settings, String> {
    load_with_options(path, true, true, named)
}

/// Whether `path` is in the dictionary folder of the settings folder `base`, which
/// Pinohub Sync brings.
fn arrives(path: &Path, base: &Path) -> bool {
    crate::layout::places(base, "dictionaries")
        .iter()
        .any(|folder| path.starts_with(folder))
}

fn load_with_options(
    path: &Path,
    missing_is_default: bool,
    lazy: bool,
    named: &mut crate::reload::Stamp,
) -> Result<Settings, String> {
    let mut result = defaults()?;
    if missing_is_default {
        match fs::metadata(path) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err("settings.jsonc with romaji is required".into())
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    let lua = execute(path)?;
    let settings = returned_table(&lua)?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    // A table with [[final]] says itself what applies at the end of the input.
    let final_in_table;
    match settings.get::<Value>("romaji").map_err(|e| e.to_string())? {
        Value::String(file) => {
            let path = resolve(&file.to_str().map_err(|e| e.to_string())?, base)?;
            crate::reload::add_stamp(named, &path);
            let romaji_lua = execute_romaji(&path)?;
            let root = returned_table(&romaji_lua)?;
            apply_romaji(&mut result, &root, &path.display().to_string())?;
            reject_macros(&root)?;
            final_in_table = !matches!(root.get::<Value>("final").map_err(|e| e.to_string())?, Value::Nil);
        }
        Value::Table(_) => {
            return Err("romaji = {...} is no longer supported: write the rules in a romaji.tsv and set romaji = \"romaji.tsv\" (docs/romaji.md)".into())
        }
        _ => return Err("romaji must be the path of a romaji.tsv".into()),
    }
    // The earlier way, a file of its own, for the tables without [[final]].
    match settings.get::<Value>("final").map_err(|e| e.to_string())? {
        Value::Nil => (),
        Value::String(file) => {
            if !final_in_table {
                let path = resolve(&file.to_str().map_err(|e| e.to_string())?, base)?;
                crate::reload::add_stamp(named, &path);
                load_final(&path, &mut result)?;
            }
        }
        _ => return Err("final must be the path of a final.tsv".into()),
    }
    match settings.get::<Value>("symbols").map_err(|e| e.to_string())? {
        Value::Nil => (),
        Value::String(file) => {
            let path = resolve(&file.to_str().map_err(|e| e.to_string())?, base)?;
            crate::reload::add_stamp(named, &path);
            load_symbols(&path, &mut result)?;
        }
        _ => return Err("symbols must be the path of a symbols.tsv".into()),
    }
    match settings.get::<Value>("bindings").map_err(|e| e.to_string())? {
        Value::Nil => (),
        Value::String(file) => {
            let path = resolve(&file.to_str().map_err(|e| e.to_string())?, base)?;
            crate::reload::add_stamp(named, &path);
            (result.bindings, result.binding_sequences) = load_bindings(&path)?;
        }
        _ => return Err("bindings must be the path of a bindings.tsv".into()),
    }
    match settings
        .get::<Value>("appearance")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => (),
        Value::Table(t) => {
            result.preedit_style = parse_style(&t, "preedit", result.preedit_style)?;
            result.converting_style = parse_style(&t, "converting", result.converting_style)?;
        }
        _ => return Err("appearance must be a table".into()),
    }
    parse_conversion(&mut result.conversion, &settings, base)?;
    if result.conversion.backend == crate::neural::Backend::Zenz {
        crate::reload::add_stamp(named, &crate::layout::current_model(&result.conversion.model));
    }
    let disabled = parse_disabled_dictionaries(&settings)?;
    let mut sources: Vec<(DictFormat, PathBuf)> = Vec::new();
    let mut loaded_paths: HashSet<PathBuf> = HashSet::new();
    for dict_path in folder_dictionaries(base)? {
        if dictionary_is_disabled(&dict_path, base, &disabled) {
            continue;
        }
        loaded_paths.insert(fs::canonicalize(&dict_path).unwrap_or_else(|_| dict_path.clone()));
        sources.push((DictFormat::Binary, dict_path));
    }
    match settings
        .get::<Value>("dictionaries")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => (),
        Value::Table(t) => {
            for item in t.sequence_values::<Table>() {
                let item = item.map_err(|e| e.to_string())?;
                let format =
                    field_string(&item, "format")?.ok_or("dictionaries: missing format")?;
                let path = field_string(&item, "path")?.ok_or("dictionaries: missing path")?;
                let path = resolve(&path, base)?;
                if dictionary_is_disabled(&path, base, &disabled) {
                    continue;
                }
                crate::reload::add_stamp(named, &path);
                let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !loaded_paths.insert(key) {
                    continue;
                }
                let kind = match format.as_str() {
                    "mecab-ipadic" => DictFormat::Ipadic,
                    "kakiume-binary" => DictFormat::Binary,
                    _ => return Err("dictionaries: unsupported format".into()),
                };
                // One of the folder which other devices share may still be on its way: the
                // IME goes on without it.
                if lazy && kind == DictFormat::Binary && !path.exists() && arrives(&path, base) {
                    crate::diag::warn("dictionary_missing");
                    continue;
                }
                if lazy {
                    if kind == DictFormat::Ipadic {
                        let matrix_path = path.join("matrix.def");
                        if !matrix_path.exists() {
                            return Err(format!(
                                "{}: matrix.def not found (UTF-8 matrix.def required)",
                                matrix_path.display()
                            ));
                        }
                    } else {
                        fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    }
                }
                sources.push((kind, path));
            }
        }
        _ => return Err("dictionaries must be a list".into()),
    }
    let own = folder_custom_dictionaries(base)?;
    let compiled = |path: &Path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kdict"));
    for path in own.iter().filter(|path| compiled(path)) {
        let key = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        if dictionary_is_disabled(path, base, &disabled) || !loaded_paths.insert(key) {
            continue;
        }
        sources.push((DictFormat::Binary, path.clone()));
    }
    // Load `mozc.kdict` first regardless of whether it came from `dictionaries/` or `settings.jsonc`.
    if let Some(idx) = sources
        .iter()
        .position(|(_, p)| p.file_name().is_some_and(|n| n == "mozc.kdict"))
    {
        if idx > 0 {
            let mozc = sources.remove(idx);
            sources.insert(0, mozc);
        }
    }
    for custom_path in own.into_iter().filter(|path| !compiled(path)) {
        if dictionary_is_disabled(&custom_path, base, &disabled) {
            continue;
        }
        if lazy {
            fs::metadata(&custom_path).map_err(|e| format!("{}: {e}", custom_path.display()))?;
        }
        sources.push((DictFormat::CustomTsv, custom_path));
    }
    let mut files = Vec::new();
    for (_, source) in &sources {
        crate::reload::add_stamp(&mut files, &crate::layout::current(source, base));
    }
    let plan = DictPlan {
        sources,
        folder: base.to_owned(),
        english: result.conversion.english,
        numbers: result.conversion.numbers,
        files,
    };
    result.learning = parse_learning(&settings, base, lazy)?;
    result.user_dictionary = user_dictionary_options(&settings, base)?.map(|(path, margin)| {
        // Problems are reported when a session refreshes it; input still works.
        Arc::new(crate::userdict::Store::new(path, margin).in_folder(base))
    });
    let modes = settings_value(path)
        .and_then(|value| crate::modes::modes_config(&value))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    result.modes = Some(Arc::new(crate::modes::Modes::new(
        path,
        base,
        modes,
        result.learning.is_some(),
    )));
    if lazy {
        result.dictionary_loader = Some(Arc::new(LazyDictionary {
            plan,
            learning: result.learning.clone(),
            user_dictionary: result.user_dictionary.clone(),
            loaded: OnceLock::new(),
            started: AtomicBool::new(false),
        }));
    } else {
        result.dictionary = plan.load()?;
    }
    reject_macros(&settings)?;
    result.modifiers_pass = match field_string(&settings, "modifiers_policy")?.as_deref() {
        None | Some("hold") => false,
        Some("pass") => true,
        Some(_) => return Err("modifiers_policy must be \"pass\" or \"hold\"".into()),
    };
    if let Some(file) = field_string(&settings, "keyevent")? {
        let file = resolve(&file, base)?;
        crate::reload::add_stamp(named, &file);
        let script = KeyScript {
            source: Arc::from(fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?),
            source_name: file.display().to_string(),
        };
        let runtime = crate::keyscript::Runtime::load(&script)?;
        if let Some(passthrough) = runtime.passthrough() {
            result.passthrough = passthrough.clone();
        }
        if let Some(ignore) = runtime.ignore() {
            result.ignore = ignore.clone();
        }
        result.trigger_on_press = runtime.trigger_on_press().unwrap_or_default();
        result.key_script = Some(script);
    }
    Ok(result)
}

fn reject_macros(root: &Table) -> Result<(), String> {
    if !matches!(
        root.raw_get::<Value>("macros").map_err(|e| e.to_string())?,
        Value::Nil
    ) {
        return Err("macros has been removed; use keyevent = 'keyevent.lua'".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn conversion_options_are_strict_and_paths_are_portable() {
        use super::*;
        let defaults = defaults().unwrap();
        assert_eq!(defaults.conversion.backend, crate::neural::Backend::Zenz);
        assert_eq!(defaults.conversion.margin, 1.0);
        let lua = execute_source(br#"return {conversion={backend='zenz',model='models/test.gguf',model_version='v3.2',inference_limit=3,threads=4,gpu_layers=10,margin=0.5,live_window=20,live_context=0,candidates=12}}"#, "test").unwrap();
        let mut options = crate::neural::Options::default();
        parse_conversion(
            &mut options,
            &returned_table(&lua).unwrap(),
            Path::new("settings-dir"),
        )
        .unwrap();
        assert_eq!(options.model, Path::new("settings-dir/models/test.gguf"));
        assert!(options.right_context);
        assert_eq!(
            (options.inference_limit, options.threads, options.gpu_layers),
            (3, 4, 10)
        );
        assert_eq!(options.margin, 0.5);
        assert_eq!((options.live_window, options.live_context), (20, 0));
        assert_eq!(options.candidates, 12);
        assert!(defaults.conversion.english && defaults.conversion.numbers);
        let lua =
            execute_source(b"return {conversion={english=false,numbers=false}}", "test").unwrap();
        let mut strict = crate::neural::Options::default();
        parse_conversion(&mut strict, &returned_table(&lua).unwrap(), Path::new(".")).unwrap();
        assert!(!strict.english && !strict.numbers);
        assert_eq!(defaults.conversion.candidates, usize::MAX);
        let lua = execute_source(b"return {conversion={candidates=0}}", "test").unwrap();
        let mut unlimited = crate::neural::Options {
            candidates: 5,
            ..Default::default()
        };
        parse_conversion(
            &mut unlimited,
            &returned_table(&lua).unwrap(),
            Path::new("."),
        )
        .unwrap();
        assert_eq!(unlimited.candidates, usize::MAX);
        assert_eq!(defaults.conversion.live_window, 15);
        assert_eq!(defaults.conversion.live_context, 15);
        for source in [
            "return {conversion={live_window=-1}}",
            "return {conversion={live_context=129}}",
            "return {conversion={candidates=-1}}",
            "return {conversion={candidates=10001}}",
            "return {conversion={candidates='5'}}",
            "return {conversion={margin=-1}}",
            "return {conversion={margin='1'}}",
            "return {conversion=false}",
            "return {conversion={backend='unknown'}}",
            "return {conversion={live='true'}}",
            "return {conversion={model=''}}",
            "return {conversion={model_version='v2'}}",
            "return {conversion={threads=0}}",
            "return {conversion={inference_limit=9}}",
            "return {conversion={gpu_layers=-1}}",
            "return {conversion={thread=2}}",
            "return {conversion={english='no'}}",
            "return {conversion={numbers=1}}",
        ] {
            let lua = execute_source(source.as_bytes(), "test").unwrap();
            assert!(
                parse_conversion(&mut options, &returned_table(&lua).unwrap(), Path::new("."))
                    .is_err(),
                "{source}"
            );
        }
    }

    use super::*;

    #[test]
    fn canonical_key_names_and_concatenated_sequences() {
        let seq_text = |name: &str| {
            parse_rule_key(name)
                .map(|tokens| Chord::tokens_romaji_text(&tokens).unwrap_or_default())
        };
        assert_eq!(seq_text("KA").unwrap(), "ka");
        assert_eq!(seq_text("CommaA").unwrap(), ",a");
        assert_eq!(seq_text("GtPlusA").unwrap(), ">+a");
        assert_eq!(seq_text("LbracketRbracket").unwrap(), "[]");
        assert_eq!(seq_text("AN1N2").unwrap(), "a12");
        for (name, code) in KEY_NAMES {
            assert_eq!(key_code(name).unwrap(), *code);
            assert!(name.as_bytes()[0].is_ascii_uppercase());
            assert!(
                name.as_bytes()[1..].iter().all(u8::is_ascii_lowercase)
                    || matches!(
                        *name,
                        "LShift" | "RShift" | "LCtrl" | "RCtrl" | "LAlt" | "RAlt" | "LWin" | "RWin"
                    )
            );
            assert_eq!(key_name(*code), *name);
        }
        for symbol in 33u8..=126 {
            if symbol.is_ascii_alphanumeric() {
                continue;
            }
            let name = key_name(u32::from(symbol));
            assert_eq!(
                parse_rule_key(&name).unwrap(),
                vec![Chord::single(u32::from(symbol))]
            );
            assert_eq!(
                parse_chord(&name).unwrap().groups,
                vec![vec![u32::from(symbol)]]
            );
            assert!(key_code(&(symbol as char).to_string()).is_err());
        }
        for bad in [
            "a",
            "ka",
            "Commaa",
            "BracketLeft",
            "IntlBackslash",
            "Foo",
            "Comma A",
        ] {
            assert!(parse_rule_key(bad).is_err(), "{bad}");
        }
        for bad in ["a", "Space+a", "Shift>?", ">", "+", "L>>D", "Gt+gt"] {
            assert!(parse_chord(bad).is_err(), "{bad}");
        }
        let strokes = |names: &[&str]| -> Vec<Chord> {
            names.iter().map(|name| parse_chord(name).unwrap()).collect()
        };
        for (written, read) in [
            ("Ctrl>KCtrl>S", &["Ctrl>K", "Ctrl>S"][..]),
            ("Space>FS", &["Space>F", "S"]),
            ("Ctrl+Alt>VW", &["Ctrl+Alt>V", "W"]),
            ("GG", &["G", "G"]),
            ("AShift>LeftF12", &["A", "Shift>Left", "F12"]),
            // The left and right modifiers are one name only next to `>` or `+`.
            ("LShiftA", &["L", "Shift", "A"]),
            ("LShift>A", &["LShift>A"]),
            ("GA>LShiftB", &["G", "A>LShift", "B"]),
        ] {
            assert_eq!(parse_rule_key(written).unwrap(), strokes(read), "{written}");
        }
        for bad in ["GG>", ">GG", "G>>G", "GG+", "Ctrl>k", "G>G"] {
            assert!(parse_rule_key(bad).is_err(), "{bad}");
        }
        // An assignment that is one key name stays that key.
        assert_eq!(parse_binding_keys("LShift").unwrap(), strokes(&["LShift"]));
        assert_eq!(parse_binding_keys("GG").unwrap(), strokes(&["G", "G"]));
        assert!(parse_binding_keys("NoSuchKey").unwrap_err().contains("NoSuchKey"));
        // Any two keys written next to each other are read back as those two, also when they
        // form a combination; only the left and right modifiers need the combination.
        let mut names: Vec<String> = KEY_NAMES.iter().map(|(name, _)| (*name).into()).collect();
        names.extend((b'A'..=b'Z').map(|c| char::from(c).to_string()));
        names.extend((0..10).map(|n| format!("N{n}")));
        names.extend((1..=24).map(|n| format!("F{n}")));
        let side = |name: &str| SIDE_NAMES.contains(&name);
        for first in &names {
            for second in &names {
                if !side(first) && !side(second) {
                    let written = format!("{first}{second}");
                    assert_eq!(
                        sequential_keys(&written).unwrap(),
                        Some(vec![key_code(first).unwrap(), key_code(second).unwrap()]),
                        "{written}"
                    );
                }
                if first != second {
                    let written = format!("{first}>{second}G");
                    assert_eq!(
                        parse_rule_key(&written).unwrap(),
                        strokes(&[&format!("{first}>{second}"), "G"]),
                        "{written}"
                    );
                }
            }
        }
        assert_eq!(
            sequential_keys("EnterA").unwrap(),
            Some(vec![ENTER_KEY, b'A' as u32])
        );
        assert_eq!(
            sequential_keys("F1N2").unwrap(),
            Some(vec![F1_KEY, b'2' as u32])
        );
        assert_eq!(sequential_keys("F12").unwrap(), Some(vec![F1_KEY + 11]));
        let lua = execute_source(b"return {romaji={KA='ka', CommaA='small'}}", "names").unwrap();
        let mut settings = defaults().unwrap();
        apply_romaji(&mut settings, &returned_table(&lua).unwrap(), "names").unwrap();
        assert_eq!(
            crate::input::render(&Chord::tokens_from_str(","), false, &settings),
            ","
        );
        assert_eq!(
            crate::input::render(&Chord::tokens_from_str(",a"), false, &settings),
            "small"
        );
        assert_eq!(
            crate::input::render(&Chord::tokens_from_str("ka"), false, &settings),
            "ka"
        );
    }

    #[test]
    fn only_a_tsv_is_a_character_table_for_users() {
        let dir = env::temp_dir().join(format!("kakiume-tsv-only-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.jsonc");
        fs::write(dir.join("romaji.lua"), "return {romaji={}}").unwrap();
        fs::write(dir.join("romaji.tsv"), "ka\tか\n").unwrap();
        fs::write(dir.join("dup.tsv"), "ka\tか\n").unwrap();
        fs::write(dir.join("headed.tsv"), "[romaji]\nn\tん\n").unwrap();
        fs::write(dir.join("final.tsv"), "n\tん\n").unwrap();
        for (source, error) in [
            ("{\"romaji\": \"romaji.tsv\", \"final\": \"nowhere.tsv\"}", "nowhere.tsv"),
            ("{\"romaji\": \"romaji.lua\"}", "is a .tsv file"),
            ("{\"romaji\": {\"KA\": \"か\"}}", "no longer supported"),
            ("{\"romaji\": 1}", "path of a romaji.tsv"),
            ("{\"romaji\": \"romaji.tsv\", \"symbols\": {}}", "path of a symbols.tsv"),
            ("{\"romaji\": \"romaji.tsv\", \"symbols\": \"romaji.lua\"}", "are a .tsv file"),
            ("{\"romaji\": \"romaji.tsv\", \"final\": {}}", "path of a final.tsv"),
            ("{\"romaji\": \"romaji.tsv\", \"final\": \"romaji.lua\"}", "are a .tsv file"),
            // The end-of-input rules may not repeat a key of the character table.
            ("{\"romaji\": \"romaji.tsv\", \"final\": \"dup.tsv\"}", "duplicate key"),
            ("{\"romaji\": \"romaji.tsv\", \"final\": \"headed.tsv\"}", "headings"),
        ] {
            fs::write(&path, source).unwrap();
            let message = load(&path, false).unwrap_err();
            assert!(message.contains(error), "{source}: {message}");
        }
        fs::write(&path, "{\"romaji\": \"romaji.tsv\"}").unwrap();
        assert_eq!(
            load(&path, false).unwrap().romaji_rule("ka"),
            Some(&RomajiRule::Output("か".into()))
        );
        // Without final.tsv there is no end-of-input rule; with it, there is.
        assert!(load(&path, false).unwrap().romaji_rule("n").is_none());
        fs::write(&path, "{\"romaji\": \"romaji.tsv\", \"final\": \"final.tsv\"}").unwrap();
        assert_eq!(
            load(&path, false).unwrap().romaji_rule("n"),
            Some(&RomajiRule::Final("ん".into()))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_table_with_final_takes_the_place_of_the_final_file() {
        let dir = env::temp_dir().join(format!("kakiume-final-section-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.jsonc");
        fs::write(dir.join("final.tsv"), "n\tん\nm\tむ\n").unwrap();
        fs::write(&path, "{\"romaji\": \"romaji.tsv\", \"final\": \"final.tsv\"}").unwrap();
        let rules = |table: &str| {
            fs::write(dir.join("romaji.tsv"), table).unwrap();
            let settings = load(&path, false).unwrap();
            ["n", "m"].map(|key| settings.romaji_rule(key).cloned())
        };
        let end = |text: &str| Some(RomajiRule::Final(text.into()));
        assert_eq!(rules("ka\tか\n"), [end("ん"), end("む")]);
        // The table's own rules only: the same key is no duplicate, and the other one is gone.
        assert_eq!(rules("ka\tか\n[[final]]\nn\tン\n"), [end("ン"), None]);
        assert_eq!(rules("ka\tか\n[[final]]\n"), [None, None]);
        // The file is then not read, so a key it repeats is free for the table.
        assert_eq!(rules("n\tの\n[[final]]\n"), [Some(RomajiRule::Output("の".into())), None]);
        fs::remove_file(dir.join("final.tsv")).unwrap();
        assert_eq!(rules("ka\tか\n[[final]]\nn\tん\n"), [end("ん"), None]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn non_jsonc_settings_files_are_rejected() {
        let dir = env::temp_dir().join(format!("kakiume-jsonc-only-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("romaji.tsv"), "ka\tか\n").unwrap();
        for name in ["settings.lua", "settings.json"] {
            let path = dir.join(name);
            fs::write(&path, "{\"romaji\": \"romaji.tsv\"}").unwrap();
            let message = load(&path, false).unwrap_err();
            assert!(message.contains("settings.jsonc"), "{name}: {message}");
        }
        let path = dir.join("settings.jsonc");
        for (source, error) in [
            ("{\"romaji\": ", "EOF"),
            ("[]", "JSON object"),
            ("{\"romaji\": 1}", "path of a romaji.tsv"),
            ("{\"romaji\": \"romaji.tsv\", \"final\": \"nowhere.tsv\"}", "nowhere.tsv"),
        ] {
            fs::write(&path, source).unwrap();
            let message = load(&path, true).unwrap_err();
            assert!(message.contains(error), "{source}: {message}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_setting_is_changed_and_the_rest_stays() {
        let dir = env::temp_dir().join(format!("kakiume-set-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.jsonc");
        fs::write(&path, "{\"romaji\": \"romaji.tsv\", \"conversion\": {\"threads\": 3}}").unwrap();
        set_setting(&path, "romaji", "kana.tsv").unwrap();
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["romaji"], "kana.tsv");
        assert_eq!(value["conversion"]["threads"], 3);
        assert!(set_setting(&dir.join("settings.lua"), "romaji", "x").is_err());
        assert!(set_setting(&dir.join("settings.json"), "romaji", "x").is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn conversion_settings_round_trip_and_validate() {
        let dir = env::temp_dir().join(format!("kakiume-conv-cfg-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.jsonc");
        // Missing file returns defaults.
        let missing = conversion_settings(&path).unwrap();
        assert_eq!(missing.backend, "zenz");
        assert_eq!(missing.model, "");
        assert_eq!(missing.model_version, "v3.2");
        assert_eq!(missing.candidates, 0);
        assert_eq!(missing.threads, 2);

        // Legacy model_version "v3" in settings.jsonc is accepted without error and treated as v3.2.
        fs::write(&path, "{\n  \"romaji\": \"romaji.tsv\",\n  \"conversion\": {\"model_version\": \"v3\"}\n}\n").unwrap();
        let loaded_v3 = conversion_settings(&path).unwrap();
        assert_eq!(loaded_v3.model_version, "v3.2");

        fs::write(&path, "// note\n{\n  \"romaji\": \"romaji.tsv\",\n}\n").unwrap();
        let edited = ConversionSettings {
            backend: "dictionary".into(),
            model: "models/zenz-v3.2-small-Q5_K_M.gguf".into(),
            model_resolved: dir.join("models/zenz-v3.2-small-Q5_K_M.gguf"),
            model_version: "v3.2".into(),
            inference_limit: 4,
            candidates: 25,
            threads: 6,
            gpu_layers: 12,
            margin: 1.5,
            live_window: 30,
            live_context: 20,
            english: false,
            numbers: false,
        };
        save_conversion_settings(&path, &edited).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("// note\n{"), "{text}");
        let reread = conversion_settings(&path).unwrap();
        assert_eq!(reread, edited);

        let mut bad = edited.clone();
        bad.threads = 0;
        assert!(save_conversion_settings(&path, &bad).is_err());
        let mut bad_ver = edited.clone();
        bad_ver.model_version = "v3".into();
        assert!(save_conversion_settings(&path, &bad_ver).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_settings_jsonc_may_have_comments_and_trailing_commas() {
        let dir = env::temp_dir().join(format!("kakiume-jsonc-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("romaji.tsv"), "ka\tか\n").unwrap();
        let path = dir.join("settings.jsonc");
        let source = "// the table\n{\n  /* which */ \"romaji\": \"romaji.tsv\", // http://x\n  \"dictionaries\": [],\n  \"conversion\": {\"backend\": \"dictionary\", \"threads\": 3,},\n}\n";
        fs::write(&path, source).unwrap();
        assert_eq!(load(&path, true).unwrap().conversion.threads, 3);
        // A change keeps the comments, the layout and the other fields.
        set_setting(&path, "romaji", "kana.tsv").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, source.replace("\"romaji.tsv\"", "\"kana.tsv\""));
        // A field that is not there is added after the last one.
        set_setting(&path, "final", "final.tsv").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"threads\": 3,},\n  \"final\": \"final.tsv\",\n}"), "{text}");
        let value = parse_jsonc(text.as_bytes(), "t").unwrap();
        assert_eq!((value["romaji"].as_str(), value["final"].as_str()), (Some("kana.tsv"), Some("final.tsv")));
        // The value may be a table, and a field of the same name deeper down is not the one.
        fs::write(&path, "{\"conversion\": {\"romaji\": 1}, \"romaji\": {\"a\": [1, 2]}}").unwrap();
        set_setting(&path, "romaji", "x.tsv").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"conversion\": {\"romaji\": 1}, \"romaji\": \"x.tsv\"}");
        fs::write(&path, "{}").unwrap();
        set_setting(&path, "romaji", "x.tsv").unwrap();
        assert_eq!(parse_jsonc(&fs::read(&path).unwrap(), "t").unwrap()["romaji"], "x.tsv");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn symbols_and_pairs_follow_candidates_autocursor_and_japanese_exception() {
        let settings = test_settings().unwrap();
        let candidates = |reading: &str| {
            settings.symbol_candidates(reading, contains_japanese(reading), 20)
        };
        assert_eq!(candidates("あ"), Vec::<String>::new());
        assert_eq!(candidates("あ！"), vec!["あ！", "あ‼", "あ❗", "あ!"]);
        // A member other than the first one leads, followed by the rest in order.
        assert_eq!(candidates("あ‼"), vec!["あ‼", "あ！", "あ❗", "あ!"]);
        // Single bracket or symbol expands across every matching candidates group.
        assert_eq!(candidates("（"), vec!["（", "｟", "〘", "〖", "("]);
        assert_eq!(candidates("」"), vec!["」", "｣", "』", "］", "】", "〕", "〙", "〗", "]"]);
        assert_eq!(
            candidates("〘"),
            vec!["〘", "（", "｟", "〖", "(", "「", "｢", "『", "［", "【", "〔", "["]
        );
        // Multiple symbols are constrained by [[pairs]].
        assert_eq!(candidates("！？"), vec!["！？", "❗❓", "!?"]);
        assert_eq!(candidates("（）"), vec!["（）", "｟｠", "〘〙", "〖〗", "()"]);
        assert_eq!(
            candidates("「」"),
            vec!["「」", "｢｣", "『』", "［］", "【】", "〔〕", "〘〙", "〖〗", "[]"]
        );
        // Independent pair components in the same segment ("「」" + "。") do not block each other.
        assert!(candidates("「。」").contains(&"『。』".into()));
        assert!(settings.symbol_candidates("「。」", false, 50).contains(&"【。】".into()));
        // "ー", "-", "～" are skipped when the input contains Japanese, while still active alone.
        assert_eq!(candidates("ー"), vec!["ー", "－", "-"]);
        assert_eq!(candidates("～"), vec!["～", "~"]);
        assert_eq!(candidates("あー"), Vec::<String>::new());
        assert_eq!(candidates("あ～"), Vec::<String>::new());
        assert_eq!(candidates("あ-"), Vec::<String>::new());
        assert_eq!(candidates("あー！"), vec!["あー！", "あー‼", "あー❗", "あー!"]);
        // Autocursor matches substrings without c/C.
        assert_eq!(settings.autocursor_offset("（）"), 1);
        assert_eq!(settings.autocursor_offset("あ「」"), 1);
        assert_eq!(settings.autocursor_offset("{}"), 1);
        assert_eq!(settings.autocursor_offset("（あ）"), 0);

        let lua = execute_source(
            "return {romaji={}, symbols={{'ab', 'a', 'x'}, {'b', 'y'}}}".as_bytes(),
            "longest",
        )
        .unwrap();
        let mut custom = defaults().unwrap();
        apply_romaji(&mut custom, &returned_table(&lua).unwrap(), "longest").unwrap();
        // The longest member wins: ab, not b.
        assert_eq!(
            custom.symbol_candidates("あab", true, 9),
            vec!["あab", "あa", "あx"]
        );

        // Cross-segment [[pairs]] resolution:
        // 1. Fixed "「" restricts partner "」" to ["」"].
        let fixed_open = [
            SymbolSegment { reading: "「", surface: "「", fixed: true },
            SymbolSegment { reading: "あ", surface: "あ", fixed: false },
            SymbolSegment { reading: "」", surface: "」", fixed: false },
        ];
        assert_eq!(settings.symbol_candidates_in(&fixed_open, 2, true, 20), vec!["」"]);
        // 2. Dictionary surface "蚊」" updates its bracket suffix to match "『".
        let dict_partner = [
            SymbolSegment { reading: "「", surface: "『", fixed: false },
            SymbolSegment { reading: "か」", surface: "蚊」", fixed: false },
        ];
        assert_eq!(
            settings.symbol_pair_updates(&dict_partner, 0, true),
            vec![(1, "蚊』".into())]
        );
    }

    #[test]
    fn settings_and_errors() {
        assert!(defaults().unwrap().romaji.is_empty());
        let bundled = test_settings().unwrap();
        assert!(bundled.romaji.len() > 180); // Basic syllables and continuation rules live in Lua.
        assert_eq!(bundled.romaji_rule("do"), Some(&RomajiRule::Output("ど".into())));
        assert_eq!(bundled.romaji_rule("-"), Some(&RomajiRule::Output("ー".into())));
        assert!(bundled.symbols.contains(&vec!["ー".into(), "－".into(), "-".into()]));
        assert!(!bundled.autocursor.is_empty());
        assert!(!bundled.symbol_pairs.is_empty());
        assert_eq!(bundled.romaji_rule("xtsu"), Some(&RomajiRule::Output("っ".into())));
        assert_eq!(bundled.romaji_rule("n"), Some(&RomajiRule::Final("ん".into())));
        assert_eq!(
            bundled.romaji_rule("kk"),
            Some(&RomajiRule::Carry {
                output: "っ".into(),
                pending: Chord::tokens_from_str("k")
            })
        );
        assert_eq!(
            bundled.romaji_rule("nk"),
            Some(&RomajiRule::Carry {
                output: "ん".into(),
                pending: Chord::tokens_from_str("k")
            })
        );
        let dir = env::temp_dir().join(format!(
            "kakiume-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir.join("absent.jsonc"), true).is_err());
        assert!(load(&dir.join("absent.jsonc"), false).is_err());
        fs::write(
            dir.join("romaji.tsv"),
            "ka\tカ\nnya\tにゃ\nPeriod\t。\nSpace+E\tき\nCtrl>J\tじ\nSpace+Minus\t〜\n",
        )
        .unwrap();
        let path = dir.join("settings.jsonc");
        fs::write(&path, "{\"romaji\": \"romaji.tsv\", \"dictionaries\": []}").unwrap();
        let settings = load(&path, false).unwrap();
        assert_eq!(settings.romaji_rule("ka"), Some(&RomajiRule::Output("カ".into())));
        assert!(settings.romaji_rule("shi").is_none());
        assert_eq!(settings.romaji_rule("nya"), Some(&RomajiRule::Output("にゃ".into())));
        assert_eq!(settings.romaji_rule("."), Some(&RomajiRule::Output("。".into())));
        for symbol in ".".chars() {
            assert!(
                settings.romaji_rule(&symbol.to_string()).is_some(),
                "missing {symbol}"
            );
        }
        assert_eq!(
            settings.romaji[&vec![parse_chord("Space+Minus").unwrap()]],
            RomajiRule::Output("〜".into())
        );
        assert_eq!(
            parse_chord("Ctrl>Period").unwrap().groups[1][0],
            b'.' as u32
        );
        assert_eq!(parse_chord("Ctrl>Minus").unwrap().groups[1][0], b'-' as u32);
        assert_eq!(
            parse_chord("L+A").unwrap().groups,
            vec![vec![b'A' as u32, b'L' as u32]]
        );
        assert_eq!(parse_chord("S+N+D").unwrap(), parse_chord("N+S+D").unwrap());
        assert_eq!(parse_chord("S>N+D").unwrap(), parse_chord("S>D+N").unwrap());
        assert!(parse_chord("Space>D").unwrap().groups[0].contains(&(b' ' as u32)));
        assert_ne!(parse_chord("S+N+D").unwrap(), parse_chord("S+N>D").unwrap());
        for bad in ["s>>d", ">s", "s>", "s+>d", "s>Ctrl", "s+n>s"] {
            assert!(parse_chord(bad).is_err(), "{bad}");
        }
        assert_eq!(
            parse_chord("Space+S+N>D").unwrap().groups,
            vec![
                vec![b' ' as u32, b'N' as u32, b'S' as u32],
                vec![b'D' as u32]
            ]
        );
        assert!(parse_chord("S+N+S").is_err());
        assert!(parse_chord("S+S+D").is_err());
        // No upper bound on the number of keys; only repeats are rejected.
        assert_eq!(parse_chord("A+B+C+D+E+F+G+H+I").unwrap().groups[0].len(), 9);
        assert_eq!(parse_chord("A").unwrap().groups[0][0], b'A' as u32);
        assert_eq!(parse_chord("Henkan").unwrap().groups[0][0], HENKAN_KEY);
        assert!(parse_chord("Ctrl>Hyphen").is_err());
        assert_eq!(
            settings.romaji[&vec![parse_chord("Space+E").unwrap()]],
            RomajiRule::Output("き".into())
        );
        assert_eq!(
            settings.romaji[&vec![parse_chord("Ctrl>J").unwrap()]],
            RomajiRule::Output("じ".into())
        );
        assert!(parse_chord("Space+Space").is_err());
        assert!(parse_chord("Ctrl>Foo").is_err());
        assert_ne!(
            parse_chord("Shift>Ctrl>J").unwrap(),
            parse_chord("Ctrl>Shift>J").unwrap()
        );
        for (source, error) in [
            ("return {romaji = {[\"L>D\"] = {macro = 'missing'}}}", "unsupported"),
            ("return {romaji = {[\"L>D\"] = {macro = 'x', text = 'ない'}}}", "unsupported"),
            ("return {romaji = {ZZ = {macro = 'x'}}, macros = {x = function() return 'ない' end}}", "unsupported"),
            ("return {romaji = {}, macros = {x = 'not a function'}}", "removed"),
            (
                "return {romaji = {ZZ = {text = ''}}}",
                "invalid romaji value",
            ),
            (
                "return {romaji = {ZZ = {text = 'ない', convert = 'false'}}}",
                "boolean",
            ),
            (
                "return {romaji = {ZZ = {text = '漢字', reading = 'かんじ', convert = true}}}",
                "requires convert = false",
            ),
            (
                "return {romaji = {ZZ = {text = '漢字', convert = false, reading = ''}}}",
                "invalid romaji value",
            ),
            (
                "return {romaji = {ZZ = {text = '漢字', convert = false, reading = 42}}}",
                "expected string",
            ),
            (
                "return {romaji = {ZZ = {text = 'ない', candidates = {'無い'}}}}",
                "invalid text rule",
            ),
            (
                "return {romaji = {[\"L>D\"] = {text = 'ない', final = '無い'}}}",
                "invalid text rule",
            ),
            (
                "return {romaji = {ZZ = {convert = false}}}",
                "invalid carry rule",
            ),
            ("return {romaji = {KK = {'っ', 'kk'}}}", "pending input"),
            ("return {romaji = {KK = {'っ', 'K'}}}", "pending input"),
            (
                "return {romaji = {KK = {'っ', 'k', 'extra'}}}",
                "carry rule",
            ),
            (
                "return {romaji = {[\"Ctrl>J\"] = {'じ', 'j'}}}",
                "chords require",
            ),
            // The removed rule forms say where they went.
            (
                "return {romaji = {[\"Exclam\"] = {candidates = {'！', '‼'}}}}",
                "`symbols`",
            ),
            (
                "return {romaji = {[\"LbracketRbracket\"] = {pairs = {{'「', '」'}}}}}",
                "`brackets`",
            ),
            (
                "return {romaji = {N = {final = 'ん'}}}",
                "top-level `final`",
            ),
            ("return {romaji = {}, final = {N = 1}}", "invalid romaji value"),
            ("return {romaji = {N = 'ん'}, final = {N = 'ん'}}", "duplicate key"),
            ("return {romaji = {}, final = {n = 'ん'}}", "n"),
            ("return {romaji = {}, final = 'x'}", "final must be a table"),
            ("return {romaji = {}, symbols = {}}", "non-empty"),
            ("return {romaji = {}, symbols = {{'！'}}}", "at least 2"),
            ("return {romaji = {}, symbols = {{'！', '！'}}}", "duplicate entry"),
            ("return {romaji = {}, symbols = {{'！', [3] = '‼'}}}", "dense"),
            ("return {romaji = {}, symbols = {{'！', 5}}}", "invalid romaji value"),
            ("return {romaji = {}, symbols = '！'}", "list of groups"),
            ("return {romaji = {}, autocursor = {{}}}", "string"),
            ("return {romaji = {}, autocursor = {'（）'}}", "contain 'c'"),
            ("return {romaji = {}, autocursor = {'c'}}", "around 'c'"),
            ("return {romaji = {}, autocursor = {'（cc）'}}", "one 'c'"),
            ("return {romaji = {}, autocursor = '（）'}", "list of patterns"),
            ("return {romaji = {}, pairs = {{}}}", "non-empty"),
            ("return {romaji = {}, pairs = {{'「'}}}", "at least 2"),
            ("return {romaji = {}, pairs = {'「」'}}", "list of symbols"),
        ] {
            let lua = execute_source(source.as_bytes(), "validation").unwrap();
            let root = returned_table(&lua).unwrap();
            let mut tmp = defaults().unwrap();
            let message = apply_romaji(&mut tmp, &root, "validation")
                .and_then(|()| reject_macros(&root))
                .unwrap_err();
            assert!(message.contains(error), "{source}: {message}");
        }
        fs::write(dir.join("empty.tsv"), "# romaji\n").unwrap();
        fs::write(dir.join("keys.tsv"), "# keys\ninput\tSpace\tcommit\nconversion\tCtrl>Enter\tcancel\n").unwrap();
        fs::write(dir.join("controls.lua"), "function keyevent() default() end").unwrap();
        fs::write(&path, "{\"romaji\": \"empty.tsv\", \"bindings\": \"keys.tsv\", \"keyevent\": \"controls.lua\", \"appearance\": {\"preedit\": {\"foreground\": \"#123456\", \"background\": \"#F0F0F0\"}}}").unwrap();
        let customized = load(&path, false).unwrap();
        assert_eq!(
            customized.bindings[&(parse_chord("Space").unwrap(), Context::Input)],
            Command::Commit
        );
        assert_eq!(
            customized.bindings[&(parse_chord("Ctrl>Enter").unwrap(), Context::Conversion)],
            Command::Cancel
        );
        assert_eq!(customized.preedit_style.foreground, Some(0x123456));
        // The key assignments come from bindings.tsv; the standard ones when none is named.
        fs::write(&path, "{\"romaji\": \"empty.tsv\", \"bindings\": \"keys.tsv\"}").unwrap();
        let tsv = load(&path, false).unwrap();
        // Its two lines, and the candidate keys which need none.
        assert_eq!(tsv.bindings.len(), 12);
        assert_eq!(tsv.bindings[&(parse_chord("Space").unwrap(), Context::Input)], Command::Commit);
        fs::write(&path, "{\"romaji\": \"empty.tsv\"}").unwrap();
        assert_eq!(load(&path, false).unwrap().bindings, defaults().unwrap().bindings);
        // ... not in the script (the old way), and not a script (.lua) or a table in the settings.
        fs::write(dir.join("old.lua"), "bindings={input={Space='commit'}}; function keyevent() default() end").unwrap();
        fs::write(&path, "{\"romaji\": \"empty.tsv\", \"keyevent\": \"old.lua\"}").unwrap();
        assert!(load(&path, false).unwrap_err().contains("moved to bindings.tsv"));
        fs::write(&path, "{\"romaji\": \"empty.tsv\", \"bindings\": \"bindings.lua\"}").unwrap();
        assert!(load(&path, false).unwrap_err().contains(".tsv"));
        fs::write(&path, "{\"romaji\": \"empty.tsv\", \"bindings\": {\"input\": {}}}").unwrap();
        assert!(load(&path, false).unwrap_err().contains("path of a bindings.tsv"));
        fs::write(dir.join("bad.tsv"), "input\tSpace\n").unwrap();
        fs::write(&path, "{\"romaji\": \"empty.tsv\", \"bindings\": \"bad.tsv\"}").unwrap();
        assert!(load(&path, false).unwrap_err().contains("bad.tsv:1:"));
        fs::write(&path, "{\"bindings\": \"bindings.lua\"}").unwrap();
        assert!(load(&path, false).is_err());
        fs::write(
            &path,
            "{\"romaji\": \"empty.tsv\", \"appearance\": {\"preedit\": {\"foreground\": \"red\"}}}",
        )
        .unwrap();
        assert!(load(&path, false).unwrap_err().contains("#RRGGBB"));
        fs::write(&path, "{\"romaji\": \"missing.tsv\"}").unwrap();
        assert!(load(&path, false).unwrap_err().contains("missing.tsv"));
        fs::write(
            &path,
            "{\"romaji\": \"empty.tsv\", \"dictionaries\": [{\"format\": \"mecab-ipadic\", \"path\": \"dict\"}]}",
        )
        .unwrap();
        assert!(load(&path, false).unwrap_err().contains("matrix.def"));
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/ipadic-mini");
        Dictionary::load_ipadic(&fixture)
            .unwrap()
            .write_compiled(&dir.join("mini.kdict"))
            .unwrap();
        fs::write(
            &path,
            "{\"romaji\": \"empty.tsv\", \"dictionaries\": [{\"format\": \"kakiume-binary\", \"path\": \"mini.kdict\"}]}",
        )
        .unwrap();
        assert_eq!(
            load(&path, false)
                .unwrap()
                .dictionary
                .unwrap()
                .candidates("かんじ", 9)[0],
            "漢字"
        );
        // Multiple .kdict dictionaries are merged, and upsert preserves extra dictionaries.
        let mut extra_dict = Dictionary::load_ipadic(&fixture).unwrap();
        extra_dict.words.insert(
            "みーむ".into(),
            vec![crate::dictionary::Word {
                surface: "ミーム".into(),
                left: 1,
                right: 1,
                cost: 5,
            }],
        );
        extra_dict.max_reading = extra_dict.max_reading.max("みーむ".len());
        extra_dict.write_compiled(&dir.join("extra.kdict")).unwrap();
        fs::write(
            &path,
            "{\"romaji\": \"empty.tsv\", \"dictionaries\": [{\"format\": \"kakiume-binary\", \"path\": \"mini.kdict\"}, {\"format\": \"kakiume-binary\", \"path\": \"extra.kdict\"}]}",
        )
        .unwrap();
        let merged = load(&path, false).unwrap().dictionary.unwrap();
        assert_eq!(merged.candidates("かんじ", 9)[0], "漢字");
        assert_eq!(merged.candidates("みーむ", 9)[0], "ミーム");
        upsert_binary_dictionary(&path, "mini.kdict").unwrap();
        add_binary_dictionary(&path, "dicts/ut-basic.kdict").unwrap();
        add_binary_dictionary(&path, "dicts/ut-basic.kdict").unwrap();
        assert_eq!(
            configured_binary_dictionaries(&path).unwrap(),
            vec!["mini.kdict", "extra.kdict", "dicts/ut-basic.kdict"]
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        );
        remove_binary_dictionary(&path, "dicts/ut-basic.kdict").unwrap();
        let json = parse_jsonc(&fs::read(&path).unwrap(), "upsert").unwrap();
        assert_eq!(json["dictionaries"].as_array().unwrap().len(), 2);
        assert_eq!(json["dictionaries"][0]["path"], "mini.kdict");
        assert_eq!(json["dictionaries"][1]["path"], "extra.kdict");
        // All *.kdict files inside `dictionaries/` are auto-loaded (with mozc.kdict first).
        let dict_dir = dir.join("dictionaries");
        fs::create_dir_all(&dict_dir).unwrap();
        Dictionary::load_ipadic(&fixture)
            .unwrap()
            .write_compiled(&dict_dir.join("mozc.kdict"))
            .unwrap();
        extra_dict
            .write_compiled(&dict_dir.join("a-extra.kdict"))
            .unwrap();
        fs::write(dict_dir.join(".tmp.kdict"), "not a dictionary").unwrap();
        fs::write(&path, "{\"romaji\": \"empty.tsv\"}").unwrap();
        let auto_loaded = load(&path, false).unwrap().dictionary.unwrap();
        assert_eq!(auto_loaded.candidates("かんじ", 9)[0], "漢字");
        assert_eq!(auto_loaded.candidates("みーむ", 9)[0], "ミーム");
        let pf = personal_files(&path).unwrap();
        assert_eq!(
            pf.dictionaries,
            vec![dict_dir.join("mozc.kdict"), dict_dir.join("a-extra.kdict")]
        );
        assert_eq!(pf.dictionary, Some(dict_dir.join("mozc.kdict")));
        // Explicitly listing an already auto-loaded file in `dictionaries` does not duplicate it.
        fs::write(
            &path,
            "{\"romaji\": \"empty.tsv\", \"dictionaries\": [{\"format\": \"kakiume-binary\", \"path\": \"dictionaries/a-extra.kdict\"}]}",
        )
        .unwrap();
        let dedup = load(&path, false).unwrap().dictionary.unwrap();
        assert_eq!(dedup.words_of("みーむ").len(), 1);
        assert_eq!(dedup.candidates("みーむ", 9), vec!["ミーム", "みーむ"]);
        // Disabling a dictionary via `disabled_dictionaries` skips it in both `load` and `personal_files`.
        set_dictionary_enabled(&path, "dictionaries/a-extra.kdict", false).unwrap();
        assert_eq!(
            disabled_dictionaries(&path).unwrap(),
            vec!["a-extra.kdict".to_owned()]
        );
        let with_disabled = load(&path, false).unwrap().dictionary.unwrap();
        assert!(!with_disabled.contains_reading("みーむ"));
        assert_eq!(with_disabled.candidates("かんじ", 9)[0], "漢字");
        assert_eq!(
            personal_files(&path).unwrap().dictionaries,
            vec![dict_dir.join("mozc.kdict")]
        );
        set_dictionary_enabled(&path, "a-extra.kdict", true).unwrap();
        assert!(disabled_dictionaries(&path).unwrap().is_empty());
        assert_eq!(
            personal_files(&path).unwrap().dictionaries,
            vec![dict_dir.join("mozc.kdict"), dict_dir.join("a-extra.kdict")]
        );
        // Custom TSV dictionaries in `custom-dictionaries/` are auto-loaded and toggled via `disabled_dictionaries`.
        let custom_dir = dir.join("custom-dictionaries");
        fs::create_dir_all(&custom_dir).unwrap();
        let custom_tsv = custom_dir.join("words.tsv");
        fs::write(&custom_tsv, "かすたむ\tカスタム単語\n").unwrap();
        let with_custom = load(&path, false).unwrap().dictionary.unwrap();
        assert_eq!(with_custom.candidates("かすたむ", 9)[0], "カスタム単語");
        assert_eq!(
            personal_files(&path).unwrap().dictionaries,
            vec![
                dict_dir.join("mozc.kdict"),
                dict_dir.join("a-extra.kdict"),
                custom_tsv.clone(),
            ]
        );
        set_dictionary_enabled(&path, "custom-dictionaries/words.tsv", false).unwrap();
        assert_eq!(
            disabled_dictionaries(&path).unwrap(),
            vec!["custom-dictionaries/words.tsv".to_owned()]
        );
        let custom_disabled = load(&path, false).unwrap().dictionary.unwrap();
        assert!(!custom_disabled.contains_reading("かすたむ"));
        set_dictionary_enabled(&path, "custom-dictionaries/words.tsv", true).unwrap();
        assert!(disabled_dictionaries(&path).unwrap().is_empty());
        fs::write(dir.join("loop.lua"), "while true do end").unwrap();
        fs::write(&path, "{\"romaji\": \"empty.tsv\", \"keyevent\": \"loop.lua\"}").unwrap();
        assert!(load(&path, false)
            .unwrap_err()
            .contains("instruction limit"));
        for (text, pass) in [
            ("", false),
            (", \"modifiers_policy\": \"hold\"", false),
            (", \"modifiers_policy\": \"pass\"", true),
        ] {
            fs::write(&path, format!("{{\"romaji\": \"empty.tsv\"{text}}}")).unwrap();
            assert_eq!(load(&path, false).unwrap().modifiers_pass, pass, "{text}");
        }
        for text in ["\"x\"", "true"] {
            fs::write(&path, format!("{{\"romaji\": \"empty.tsv\", \"modifiers_policy\": {text}}}")).unwrap();
            assert!(load(&path, false).unwrap_err().contains("modifiers_policy"), "{text}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn load_light_defers_dictionaries_and_streaming_merge_matches_full_load() {
        use super::*;
        let dir = env::temp_dir().join(format!("kakiume-light-{}", std::process::id()));
        let dict_dir = dir.join("dictionaries");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dict_dir).unwrap();
        fs::write(dir.join("romaji.tsv"), "k\tか\n").unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/ipadic-mini");
        Dictionary::load_ipadic(&fixture)
            .unwrap()
            .write_compiled(&dir.join("mozc.kdict"))
            .unwrap();
        let mut extra = Dictionary::load_ipadic(&fixture).unwrap();
        extra.words.insert(
            "かんじ".into(),
            vec![
                crate::dictionary::Word {
                    surface: "漢字".into(),
                    left: 1,
                    right: 1,
                    cost: 1,
                },
                crate::dictionary::Word {
                    surface: "ASCIIword".into(),
                    left: 1,
                    right: 1,
                    cost: 2,
                },
            ],
        );
        extra.write_compiled(&dict_dir.join("a-extra.kdict")).unwrap();
        let path = dir.join("settings.jsonc");
        fs::write(
            &path,
            "{\"romaji\": \"romaji.tsv\", \"conversion\": {\"english\": false}, \
             \"dictionaries\": [{\"format\": \"kakiume-binary\", \"path\": \"mozc.kdict\"}]}",
        )
        .unwrap();

        let sync_loaded = load(&path, false).unwrap();
        let sync_dict = sync_loaded.dictionary.as_ref().unwrap();
        assert_eq!(sync_dict.candidates("かんじ", 9)[0], "漢字");
        assert!(
            !sync_dict
                .candidates("かんじ", 20)
                .iter()
                .any(|c| c == "ASCIIword"),
            "english=false must filter Latin surfaces during load/merge"
        );

        let light = Arc::new(load_light(&path, false).unwrap());
        assert!(light.has_dictionary());
        assert!(!light.dictionary_ready());
        assert!(light.dictionary().is_none());

        // Starting a context and immediately setting IME off (Windows Activate/session pattern)
        // must not read any dictionary or history files.
        let mut ctx = crate::KakiumeContext::try_with_settings(light.clone()).unwrap();
        ctx.set_ime_enabled(false);
        assert!(!light.dictionary_ready());

        // Enabling IME triggers background dictionary loading cleanly.
        ctx.set_ime_enabled(true);
        let dict = light.wait_dictionary().unwrap();
        assert!(light.dictionary_ready());
        assert_eq!(dict.candidates("かんじ", 9), sync_dict.candidates("かんじ", 9));

        fs::remove_dir_all(dir).unwrap();
    }
}
