use crate::conversion::Dictionary;
use mlua::chunk::ChunkMode;
use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Table, Value, VmState};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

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

pub fn printable(key: u32) -> bool {
    char::from_u32(key).is_some_and(|ch| !ch.is_control() && ch != ' ')
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: u32,
    // Ordered stages. Keys within a stage can be pressed in any order.
    pub groups: Vec<Vec<u32>>,
}

// Canonical names start with exactly one capital; concatenation is unambiguous.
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
    ("Enter", ENTER_KEY),
    ("Backspace", BACKSPACE_KEY),
    ("Escape", ESCAPE_KEY),
    ("Up", UP_KEY),
    ("Down", DOWN_KEY),
    ("Left", LEFT_KEY),
    ("Right", RIGHT_KEY),
    ("Henkan", HENKAN_KEY),
    ("Muhenkan", MUHENKAN_KEY),
];

fn key_code(name: &str) -> Result<u32, String> {
    if let Some((_, code)) = KEY_NAMES.iter().find(|(key, _)| *key == name) {
        return Ok(*code);
    }
    if name.len() == 1
        && (name.as_bytes()[0].is_ascii_uppercase() || name.as_bytes()[0].is_ascii_digit())
    {
        return Ok(u32::from(name.as_bytes()[0]));
    }
    Err(format!(
        "unsupported key name: {name:?}; use canonical names (A-Z, Plus, Gt, etc.)"
    ))
}

pub(crate) fn key_name(key: u32) -> String {
    if let Some((name, _)) = KEY_NAMES.iter().find(|(_, code)| *code == key) {
        return (*name).into();
    }
    char::from_u32(key)
        .map(|ch| ch.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| key.to_string())
}

fn sequential_key(name: &str) -> Result<Option<String>, String> {
    if name.contains('+') || name.contains('>') || name.contains('|') {
        return Ok(None);
    }
    let mut keys = Vec::new();
    let bytes = name.as_bytes();
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_uppercase() && !bytes[start].is_ascii_digit() {
            return Err(format!(
                "invalid key sequence {name:?}; use canonical names such as KA or CommaA"
            ));
        }
        let mut end = start + 1;
        if bytes[start].is_ascii_uppercase() {
            while end < bytes.len() && bytes[end].is_ascii_lowercase() {
                end += 1;
            }
        }
        keys.push(key_code(&name[start..end])?);
        start = end;
    }
    if keys.is_empty() || keys.len() > 8 {
        return Err(format!("key sequence {name:?} requires 1..8 keys"));
    }
    if keys.len() == 1 && !printable(keys[0]) {
        return Ok(None);
    }
    if keys.iter().any(|key| !printable(*key)) {
        return Err(format!(
            "non-printable keys in {name:?} require + or > chords"
        ));
    }
    Ok(Some(
        keys.into_iter()
            .map(|key| char::from_u32(key).unwrap().to_ascii_lowercase())
            .collect(),
    ))
}

pub(crate) fn parse_chord(name: &str) -> Result<Chord, String> {
    let mut mods = 0;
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
            let bit = match token {
                "Shift" => SHIFT,
                "Ctrl" => CTRL,
                "Alt" => ALT,
                "Win" => WIN,
                _ => 0,
            };
            if bit != 0 {
                if mods & bit != 0 {
                    return Err(format!("duplicate modifier in {name:?}"));
                }
                mods |= bit;
            } else {
                let key = key_code(token)?;
                if !seen.insert(key) {
                    return Err(format!("duplicate key in {name:?}"));
                }
                group.push(key);
            }
        }
        if !group.is_empty() {
            group.sort_unstable();
            groups.push(group);
        } else if name.contains('>') {
            return Err(format!("empty key stage in {name:?}"));
        }
    }
    let total = seen.len();
    if total == 0 || total > 8 {
        return Err(format!("invalid key count in {name:?} (maximum 8)"));
    }
    Ok(Chord { mods, groups })
}

// Each | stage expands into all nonempty subsets. Parse the union first so
// duplicate keys and the eight-key limit are checked before allocating subsets.
fn expand_chords(name: &str) -> Result<Vec<Chord>, String> {
    if !name.contains('|') {
        return parse_chord(name).map(|chord| vec![chord]);
    }
    parse_chord(&name.replace('|', "+"))?;
    let mut expanded = vec![String::new()];
    for stage in name.split('>') {
        let choices = if stage.contains('|') {
            if stage.contains('+') {
                return Err(format!("cannot mix + and | in one stage: {name:?}"));
            }
            let keys: Vec<_> = stage.split('|').collect();
            for key in &keys {
                key_code(key)?; // OS modifiers cannot be optional alternatives.
            }
            (1usize..(1usize << keys.len()))
                .map(|mask| {
                    keys.iter()
                        .enumerate()
                        .filter_map(|(i, key)| (mask & (1 << i) != 0).then_some(*key))
                        .collect::<Vec<_>>()
                        .join("+")
                })
                .collect::<Vec<_>>()
        } else {
            vec![stage.to_owned()]
        };
        expanded = expanded
            .iter()
            .flat_map(|prefix| {
                choices.iter().map(move |choice| {
                    if prefix.is_empty() {
                        choice.clone()
                    } else {
                        format!("{prefix}>{choice}")
                    }
                })
            })
            .collect();
    }
    expanded
        .iter()
        .map(|pattern| parse_chord(pattern))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextOutput {
    pub text: String,
    pub convert: bool,
    pub reading: Option<String>,
    pub alternatives: Vec<String>,
}

impl From<String> for TextOutput {
    fn from(text: String) -> Self {
        Self {
            text,
            convert: true,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOutput {
    Text(TextOutput),
    Parts(Vec<TextOutput>),
    Macro(String),
}
impl From<&str> for KeyOutput {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

#[derive(Debug, Clone)]
pub struct MacroDefinition {
    pub source: Arc<[u8]>,
    pub source_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomajiRule {
    Macro(String),
    Text(TextOutput),
    Parts(Vec<TextOutput>),
    Output(String),
    Carry { output: String, pending: String },
    Final(String),                // Only at the end of the input, when committing.
    Candidates(Vec<String>), // First item is the preedit; remaining items are conversion choices.
    Pairs(Vec<(String, String)>), // Corresponding opening/closing symbols.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    Input,
    Conversion,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Convert,
    NextCandidate,
    PrevCandidate,
    SegmentShorter,
    SegmentLonger,
    FocusPrevious,
    FocusNext,
    DeleteChar,
    DeleteAll,
    ImeOff,
    ImeOn,
    Katakana,
    Commit,
    Cancel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub foreground: Option<u32>,
    pub background: Option<u32>,
}

#[derive(Default, Debug)]
pub struct Settings {
    pub romaji: HashMap<String, RomajiRule>, // Bundled Lua entries with user overrides.
    pub chords: HashMap<Chord, KeyOutput>,
    pub macros: HashMap<String, MacroDefinition>,
    pub held_keys: HashSet<u32>,
    pub user_chords: HashSet<Chord>,
    pub user_bindings: HashSet<(Chord, Context)>,
    pub max_key_len: usize,
    pub user_romaji: HashSet<String>,
    pub bindings: HashMap<(Chord, Context), Command>,
    pub dictionary: Option<Dictionary>,
    pub preedit_style: Style,
    pub converting_style: Style,
}

impl Settings {
    // Accept a symbol if it starts/completes a romaji rule following any raw suffix.
    // This covers n' as well as user-defined sequences without special casing n.
    pub fn accepts_symbol(&self, raw: &str, symbol: char) -> bool {
        if self.romaji.contains_key(&symbol.to_string()) {
            return true;
        }
        let first = raw.len().saturating_sub(self.max_key_len.saturating_sub(1));
        for start in first..raw.len() {
            let mut prefix = String::from(&raw[start..]);
            prefix.push(symbol);
            if self.romaji.keys().any(|rule| rule.starts_with(&prefix)) {
                return true;
            }
        }
        false
    }
}

fn home() -> Result<PathBuf, String> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("{key} is not set"))
}

pub fn default_path() -> Result<PathBuf, String> {
    Ok(home()?.join(".kakiume").join("settings.lua"))
}

fn resolve(path: &str, base: &Path) -> Result<PathBuf, String> {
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

// The shipped Lua file is the single source of truth for the standard layout.
const DEFAULT_ROMAJI: &str = include_str!("../../examples/romaji.lua");
const DEFAULT_BINDINGS: &str = include_str!("../../examples/bindings.lua");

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

pub(crate) fn execute_source(source: &[u8], name: &str) -> Result<Lua, String> {
    if source.len() > 1024 * 1024 {
        return Err(format!("{name}: Lua file exceeds 1 MiB"));
    }
    // No io, os, package, debug or native modules. Config should not access the filesystem itself.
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
    // Snapshot globals exist at load time; refresh them before each macro call.
    let globals = lua.globals();
    for field in ["preedit_text", "raw_text", "pending_text"] {
        globals.set(field, "").map_err(|e| e.to_string())?;
    }
    globals.set("context", "input").map_err(|e| e.to_string())?;
    for field in ["history", "held_keys"] {
        globals
            .set(field, lua.create_table().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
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
    lua.set_named_registry_value(
        "kakiume_source",
        lua.create_string(source).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(lua)
}

fn execute(path: &Path) -> Result<Lua, String> {
    let source = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    execute_source(&source, &path.display().to_string())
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
            "{name}: candidates/pairs for {key:?} must be a dense list of 1..9 entries"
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
        reading: None,
        alternatives,
    })
}

pub(crate) fn parse_parts(value: Value) -> Result<Vec<TextOutput>, String> {
    let Value::Table(table) = value else {
        return Err("parts must be a list".into());
    };
    indexed_values(table, "parts", "parts")?
        .into_iter()
        .map(|value| {
            if let Value::Table(table) = &value {
                if !matches!(
                    table.raw_get::<Value>("parts").map_err(|e| e.to_string())?,
                    Value::Nil
                ) {
                    return Err("nested parts are not supported".into());
                }
            }
            match parse_rule(value, "parts", "parts")? {
                RomajiRule::Output(text) => Ok(text.into()),
                RomajiRule::Text(text) => Ok(text),
                _ => Err("parts accepts only strings, text, or alternatives".into()),
            }
        })
        .collect()
}

fn parse_rule(value: Value, name: &str, key: &str) -> Result<RomajiRule, String> {
    match value {
        Value::String(_) => Ok(RomajiRule::Output(rule_string(value, name, key)?)),
        Value::Table(table) => {
            for field in ["alternatives", "parts"] {
                let value = table.raw_get::<Value>(field).map_err(|e| e.to_string())?;
                if !matches!(value, Value::Nil) {
                    if table.clone().pairs::<Value, Value>().count() != 1 {
                        return Err(format!("{name}: {field} accepts only its own field; use parts to combine fixed text"));
                    }
                    return if field == "alternatives" {
                        parse_alternatives(value).map(RomajiRule::Text)
                    } else {
                        parse_parts(value).map(RomajiRule::Parts)
                    }
                    .map_err(|e| format!("{name}: {key:?}: {e}"));
                }
            }
            let macro_name = table.raw_get::<Value>("macro").map_err(|e| e.to_string())?;
            if !matches!(macro_name, Value::Nil) {
                if table.clone().pairs::<Value, Value>().count() != 1 {
                    return Err(format!("{name}: macro rule for {key:?} accepts only macro"));
                }
                return Ok(RomajiRule::Macro(rule_string(macro_name, name, key)?));
            }
            let text = table.raw_get::<Value>("text").map_err(|e| e.to_string())?;
            if !matches!(text, Value::Nil) {
                for field in table.clone().pairs::<Value, Value>() {
                    let (field, _) = field.map_err(|e| e.to_string())?;
                    if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| matches!(s.as_ref(), "text" | "convert" | "reading")))
                    {
                        return Err(format!("{name}: invalid text rule for {key:?}"));
                    }
                }
                let convert = match table
                    .raw_get::<Value>("convert")
                    .map_err(|e| e.to_string())?
                {
                    Value::Nil => true,
                    Value::Boolean(value) => value,
                    _ => return Err(format!("{name}: convert for {key:?} must be a boolean")),
                };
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
                    reading,
                    alternatives: Vec::new(),
                }));
            }
            let pair_value = table.raw_get::<Value>("pairs").map_err(|e| e.to_string())?;
            if let Value::Table(values) = pair_value {
                if key.len() != 2 || !key.bytes().all(|ch| ch.is_ascii_punctuation()) {
                    return Err(format!(
                        "{name}: pairs require a two-symbol key for {key:?}"
                    ));
                }
                for field in table.clone().pairs::<Value, Value>() {
                    let (field, _) = field.map_err(|e| e.to_string())?;
                    if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| s == "pairs"))
                    {
                        return Err(format!("{name}: invalid pairs rule for {key:?}"));
                    }
                }
                let mut pairs = Vec::new();
                for pair in indexed_values(values, name, key)? {
                    let Value::Table(pair) = pair else {
                        return Err(format!(
                            "{name}: pairs for {key:?} must contain two strings"
                        ));
                    };
                    if pair.clone().pairs::<Value, Value>().count() != 2 {
                        return Err(format!(
                            "{name}: pairs for {key:?} must contain two strings"
                        ));
                    }
                    let open = rule_string(
                        pair.raw_get::<Value>(1).map_err(|e| e.to_string())?,
                        name,
                        key,
                    )?;
                    let close = rule_string(
                        pair.raw_get::<Value>(2).map_err(|e| e.to_string())?,
                        name,
                        key,
                    )?;
                    pairs.push((open, close));
                }
                if pairs.iter().collect::<HashSet<_>>().len() != pairs.len() {
                    return Err(format!("{name}: duplicate pairs for {key:?}"));
                }
                return Ok(RomajiRule::Pairs(pairs));
            } else if !matches!(pair_value, Value::Nil) {
                return Err(format!("{name}: pairs for {key:?} must be a list"));
            }
            let candidates = table
                .raw_get::<Value>("candidates")
                .map_err(|e| e.to_string())?;
            if let Value::Table(values) = candidates {
                for field in table.clone().pairs::<Value, Value>() {
                    let (field, _) = field.map_err(|e| e.to_string())?;
                    if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| s == "candidates"))
                    {
                        return Err(format!("{name}: invalid candidates rule for {key:?}"));
                    }
                }
                let choices: Vec<_> = indexed_values(values, name, key)?
                    .into_iter()
                    .map(|value| rule_string(value, name, key))
                    .collect::<Result<_, _>>()?;
                if choices.iter().collect::<HashSet<_>>().len() != choices.len() {
                    return Err(format!("{name}: duplicate candidates for {key:?}"));
                }
                return Ok(RomajiRule::Candidates(choices));
            } else if !matches!(candidates, Value::Nil) {
                return Err(format!("{name}: candidates for {key:?} must be a list"));
            }
            let final_value = table.raw_get::<Value>("final").map_err(|e| e.to_string())?;
            if !matches!(final_value, Value::Nil) {
                for field in table.clone().pairs::<Value, Value>() {
                    let (field, _) = field.map_err(|e| e.to_string())?;
                    if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| s == "final"))
                    {
                        return Err(format!("{name}: invalid final rule for {key:?}"));
                    }
                }
                return Ok(RomajiRule::Final(rule_string(final_value, name, key)?));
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
            if pending.len() >= key.len()
                || !pending
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'-' || b == b'\'')
            {
                return Err(format!("{name}: invalid pending input for {key:?}: use a shorter lowercase romaji string"));
            }
            Ok(RomajiRule::Carry { output, pending })
        }
        _ => Err(format!("{name}: invalid romaji value for {key:?}")),
    }
}

fn register_chord(result: &mut Settings, chord: &Chord) {
    if chord.groups.iter().map(Vec::len).sum::<usize>() > 1 {
        result
            .held_keys
            .extend(chord.groups.iter().flatten().copied());
    }
}

fn apply_romaji(result: &mut Settings, root: &Table, name: &str, user: bool) -> Result<(), String> {
    let map = match root.get::<Value>("romaji").map_err(|e| e.to_string())? {
        Value::Table(t) => t,
        _ => return Err(format!("{name}: expected `return {{ romaji = {{...}} }}`")),
    };
    // Reject differently ordered spellings of the same chord within one file,
    // but permit user settings to override bundled defaults.
    let mut seen = HashSet::new();
    let mut explicit = HashSet::new();
    let mut configured_pairs = Vec::new();
    for entry in map.pairs::<Value, Value>() {
        let (key, value) = entry.map_err(|e| e.to_string())?;
        let Value::String(key) = key else {
            return Err(format!("{name}: romaji keys must be strings"));
        };
        let key = key.to_str().map_err(|e| e.to_string())?.to_owned();
        let sequential = sequential_key(&key).map_err(|error| format!("{name}: {error}"))?;
        // A single named printable key can call a macro; normal outputs use the
        // sequential path, so KA and CommaA retain shortest-rule matching.
        let is_macro = matches!(&value, Value::Table(table) if table.raw_get::<Value>("macro").is_ok_and(|value| !matches!(value, Value::Nil)));
        if let Some(key) = sequential.filter(|raw| !is_macro || raw.len() > 1) {
            let rule = parse_rule(value, name, &key)?;
            if matches!(rule, RomajiRule::Macro(_)) {
                return Err(format!(
                    "{name}: macros require a single key or chord, not sequential romaji {key:?}"
                ));
            }
            if key.len() == 1 {
                let chord = Chord {
                    mods: 0,
                    groups: vec![vec![key.as_bytes()[0].to_ascii_uppercase() as u32]],
                };
                if !seen.insert(chord.clone()) {
                    return Err(format!("{name}: duplicate key after expansion: {key:?}"));
                }
                // A later text rule replaces an earlier single-key macro or
                // an alias's single-key output, not just the sequential map.
                result.chords.remove(&chord);
                if user {
                    result.user_chords.insert(chord);
                }
            }
            if user {
                explicit.insert(key.clone());
                if let RomajiRule::Pairs(ref pairs) = rule {
                    configured_pairs.push((key.clone(), pairs.clone()));
                }
            }
            if user && result.romaji.get(&key) != Some(&rule) {
                result.user_romaji.insert(key.clone());
            }
            result.max_key_len = result.max_key_len.max(key.len());
            result.romaji.insert(key, rule);
        } else {
            let chords = expand_chords(&key).map_err(|e| format!("{name}: {e}"))?;
            let output = match parse_rule(value, name, &key)? {
                RomajiRule::Output(text) => KeyOutput::Text(text.into()),
                RomajiRule::Text(output) => KeyOutput::Text(output),
                RomajiRule::Parts(parts) => KeyOutput::Parts(parts),
                RomajiRule::Macro(name) => KeyOutput::Macro(name),
                _ => {
                    return Err(format!(
                        "{name}: chords require a string or text rule for {key:?}"
                    ))
                }
            };
            for chord in chords {
                if !seen.insert(chord.clone()) {
                    return Err(format!("{name}: duplicate key after expansion: {key:?}"));
                }
                register_chord(result, &chord);
                if user {
                    result.user_chords.insert(chord.clone());
                }
                result.chords.insert(chord, output.clone());
            }
        }
    }
    // A custom pair also controls the standalone opening/closing symbols unless
    // the same user file explicitly gives either symbol its own rule.
    for (key, pairs) in configured_pairs {
        for (symbol, opening) in key.chars().zip([true, false]) {
            let symbol = symbol.to_string();
            if !explicit.contains(&symbol) {
                let mut choices = Vec::new();
                for (open, close) in &pairs {
                    let candidate = if opening { open } else { close };
                    if !choices.contains(candidate) {
                        choices.push(candidate.clone());
                    }
                }
                result
                    .romaji
                    .insert(symbol, RomajiRule::Candidates(choices));
            }
        }
    }
    Ok(())
}

fn apply_bindings(
    result: &mut Settings,
    root: &Table,
    name: &str,
    user: bool,
) -> Result<(), String> {
    let Some(table) = (match root.get::<Value>("bindings").map_err(|e| e.to_string())? {
        Value::Nil => None,
        Value::Table(t) => Some(t),
        _ => return Err(format!("{name}: bindings must be a list")),
    }) else {
        return Ok(());
    };
    let mut seen = HashSet::new();
    for item in table.sequence_values::<Table>() {
        let item = item.map_err(|e| format!("{name}: {e}"))?;
        let key = field_string(&item, "keyname")?.ok_or("bindings: missing keyname")?;
        let context = match field_string(&item, "context")?.as_deref() {
            Some("input") => Context::Input,
            Some("conversion") => Context::Conversion,
            _ => return Err(format!("{name}: invalid binding context for {key:?}")),
        };
        let command = match field_string(&item, "command")?.as_deref() {
            Some("convert") => Command::Convert,
            Some("next_candidate") => Command::NextCandidate,
            Some("prev_candidate") => Command::PrevCandidate,
            Some("segment_shorter") => Command::SegmentShorter,
            Some("segment_longer") => Command::SegmentLonger,
            Some("focus_previous") => Command::FocusPrevious,
            Some("focus_next") => Command::FocusNext,
            Some("delete_char") => Command::DeleteChar,
            Some("delete_all") => Command::DeleteAll,
            Some("ime_off") => Command::ImeOff,
            Some("ime_on") => Command::ImeOn,
            Some("katakana") => Command::Katakana,
            Some("commit") => Command::Commit,
            Some("cancel") => Command::Cancel,
            _ => return Err(format!("{name}: invalid binding command for {key:?}")),
        };
        for chord in expand_chords(&key).map_err(|e| format!("{name}: {e}"))? {
            if !seen.insert((chord.clone(), context)) {
                return Err(format!(
                    "{name}: duplicate binding after expansion: {key:?}"
                ));
            }
            register_chord(result, &chord);
            if user {
                result.user_bindings.insert((chord.clone(), context));
            }
            result.bindings.insert((chord, context), command);
        }
    }
    Ok(())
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

fn parse_style(root: &Table, field: &str) -> Result<Style, String> {
    match root.get::<Value>(field).map_err(|e| e.to_string())? {
        Value::Nil => Ok(Style::default()),
        Value::Table(t) => Ok(Style {
            foreground: color(&t, "foreground")?,
            background: color(&t, "background")?,
        }),
        _ => Err(format!("appearance.{field} must be a table")),
    }
}

pub fn defaults() -> Result<Settings, String> {
    let lua = execute_source(DEFAULT_ROMAJI.as_bytes(), "examples/romaji.lua")?;
    let root = returned_table(&lua)?;
    let mut result = Settings::default();
    apply_romaji(&mut result, &root, "examples/romaji.lua", false)?;
    let lua = execute_source(DEFAULT_BINDINGS.as_bytes(), "examples/bindings.lua")?;
    apply_bindings(
        &mut result,
        &returned_table(&lua)?,
        "examples/bindings.lua",
        false,
    )?;
    Ok(result)
}

pub fn load(path: &Path, missing_is_default: bool) -> Result<Settings, String> {
    let mut result = defaults()?;
    if missing_is_default {
        match fs::metadata(path) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(result),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    let lua = execute(path)?;
    let settings = returned_table(&lua)?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    for romaji in file_paths(
        settings.get::<Value>("romaji").map_err(|e| e.to_string())?,
        "romaji",
    )? {
        let path = resolve(&romaji, base)?;
        let romaji_lua = execute(&path)?;
        apply_romaji(
            &mut result,
            &returned_table(&romaji_lua)?,
            &path.display().to_string(),
            true,
        )?;
        collect_macros(&mut result, &romaji_lua, &path.display().to_string())?;
    }
    let bindings = settings
        .get::<Value>("bindings")
        .map_err(|e| e.to_string())?;
    let binding_paths = match &bindings {
        Value::String(_) => true,
        Value::Table(table) => table
            .clone()
            .pairs::<Value, Value>()
            .any(|entry| matches!(entry, Ok((_, Value::String(_))))),
        Value::Nil => false,
        _ => return Err("bindings must be bindings, a path, or a list of paths".into()),
    };
    if binding_paths {
        for file in file_paths(bindings, "bindings")? {
            let file = resolve(&file, base)?;
            let lua = execute(&file)?;
            apply_bindings(
                &mut result,
                &returned_table(&lua)?,
                &file.display().to_string(),
                true,
            )?;
        }
    } else {
        apply_bindings(&mut result, &settings, &path.display().to_string(), true)?;
    }
    match settings
        .get::<Value>("appearance")
        .map_err(|e| e.to_string())?
    {
        Value::Nil => (),
        Value::Table(t) => {
            result.preedit_style = parse_style(&t, "preedit")?;
            result.converting_style = parse_style(&t, "converting")?;
        }
        _ => return Err("appearance must be a table".into()),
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
                if result.dictionary.is_some() {
                    return Err("dictionaries: only one dictionary is supported".into());
                }
                let path = resolve(&path, base)?;
                result.dictionary = Some(match format.as_str() {
                    "mecab-ipadic" => Dictionary::load_ipadic(&path)?,
                    "kakiume-binary" => Dictionary::load_compiled(&path)?,
                    _ => return Err("dictionaries: unsupported format".into()),
                });
            }
        }
        _ => return Err("dictionaries must be a list".into()),
    }
    collect_macros(&mut result, &lua, &path.display().to_string())?;
    for output in result.chords.values() {
        if let KeyOutput::Macro(name) = output {
            if !result.macros.contains_key(name) {
                return Err(format!("undefined macro {name:?}"));
            }
        }
    }
    Ok(result)
}

fn file_paths(value: Value, field: &str) -> Result<Vec<String>, String> {
    let values = match value {
        Value::Nil => return Ok(Vec::new()),
        Value::String(path) => vec![Value::String(path)],
        Value::Table(table) => {
            let len = table.raw_len();
            let mut count = 0;
            for entry in table.pairs::<Value, Value>() {
                let (key, _) = entry.map_err(|e| e.to_string())?;
                if !matches!(key, Value::Integer(index) if index > 0 && (index as u64) <= len as u64)
                {
                    return Err(format!("{field}: file paths must be a dense list"));
                }
                count += 1;
            }
            if count != len {
                return Err(format!("{field}: file paths must be a dense list"));
            }
            (1..=len)
                .map(|index| table.raw_get::<Value>(index).map_err(|e| e.to_string()))
                .collect::<Result<Vec<_>, _>>()?
        }
        _ => return Err(format!("{field}: expected a path or list of paths")),
    };
    values
        .into_iter()
        .map(|value| {
            let Value::String(path) = value else {
                return Err(format!("{field}: file paths must be strings"));
            };
            let path = path.to_str().map_err(|e| e.to_string())?.to_owned();
            if path.is_empty() || path.contains('\0') {
                return Err(format!("{field}: file paths must be nonempty and NUL-free"));
            }
            Ok(path)
        })
        .collect()
}

fn collect_macros(result: &mut Settings, lua: &Lua, name: &str) -> Result<(), String> {
    let root = returned_table(lua)?;
    let macros = match root.raw_get::<Value>("macros").map_err(|e| e.to_string())? {
        Value::Nil => return Ok(()),
        Value::Table(table) => table,
        _ => return Err(format!("{name}: macros must be a table")),
    };
    let source: mlua::LuaString = lua
        .named_registry_value("kakiume_source")
        .map_err(|e| e.to_string())?;
    let source: Arc<[u8]> = Arc::from(source.as_bytes().as_ref());
    for entry in macros.pairs::<Value, Value>() {
        let (key, value) = entry.map_err(|e| e.to_string())?;
        let key = rule_string(key, name, "macros")?;
        if !matches!(value, Value::Function(_)) {
            return Err(format!("{name}: macro {key:?} must be a function"));
        }
        result.macros.insert(
            key,
            MacroDefinition {
                source: source.clone(),
                source_name: name.to_owned(),
            },
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subset_alias_expansion() {
        let actual: HashSet<_> = expand_chords("Y>W|E|R").unwrap().into_iter().collect();
        let expected: HashSet<_> = ["Y>W", "Y>E", "Y>R", "Y>W+E", "Y>W+R", "Y>E+R", "Y>W+E+R"]
            .into_iter()
            .map(|name| parse_chord(name).unwrap())
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(expand_chords("W|E>R|T").unwrap().len(), 9);
        assert_eq!(expand_chords("A|B|C|D|E|F|G|H").unwrap().len(), 255);
        assert_eq!(
            expand_chords("Pipe").unwrap(),
            vec![parse_chord("Pipe").unwrap()]
        );
        assert!(expand_chords("Ctrl+Y>W|E")
            .unwrap()
            .iter()
            .all(|chord| chord.mods == CTRL));
        for bad in [
            "Y>W|",
            "Y>|W",
            "Y>W||E",
            "Y>W|W",
            "Y>Y|W",
            "Y>W|e",
            "Y>Ctrl|W",
            "Y>W|E+R",
            "A|B|C|D|E|F|G|H|I",
        ] {
            assert!(expand_chords(bad).is_err(), "{bad}");
        }
        for source in [
            "return {romaji={['Y>W|E']='a', ['Y>W']='b'}}",
            "return {romaji={W='a', ['W|E']='b'}}",
        ] {
            let lua = execute_source(source.as_bytes(), "alias").unwrap();
            assert!(apply_romaji(
                &mut defaults().unwrap(),
                &returned_table(&lua).unwrap(),
                "alias",
                true
            )
            .unwrap_err()
            .contains("duplicate key"));
        }
        let lua = execute_source(
            b"return {bindings={{keyname='Y>W|E|R',context='input',command='delete_all'}}}",
            "alias",
        )
        .unwrap();
        let mut settings = defaults().unwrap();
        apply_bindings(&mut settings, &returned_table(&lua).unwrap(), "alias", true).unwrap();
        for chord in expected {
            assert_eq!(
                settings.bindings[&(chord.clone(), Context::Input)],
                Command::DeleteAll
            );
            assert!(settings.user_bindings.contains(&(chord, Context::Input)));
        }
    }

    #[test]
    fn canonical_key_names_and_concatenated_sequences() {
        assert_eq!(sequential_key("KA").unwrap().as_deref(), Some("ka"));
        assert_eq!(sequential_key("CommaA").unwrap().as_deref(), Some(",a"));
        assert_eq!(sequential_key("GtPlusA").unwrap().as_deref(), Some(">+a"));
        assert_eq!(
            sequential_key("LbracketRbracket").unwrap().as_deref(),
            Some("[]")
        );
        assert_eq!(sequential_key("A12").unwrap().as_deref(), Some("a12"));
        for (name, code) in KEY_NAMES {
            assert_eq!(key_code(name).unwrap(), *code);
            assert!(name.as_bytes()[0].is_ascii_uppercase());
            assert!(name.as_bytes()[1..].iter().all(u8::is_ascii_lowercase));
            assert_eq!(key_name(*code), *name);
        }
        for symbol in 33u8..=126 {
            if symbol.is_ascii_alphanumeric() {
                continue;
            }
            let name = key_name(u32::from(symbol));
            assert_eq!(
                sequential_key(&name).unwrap(),
                Some((symbol as char).to_string())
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
            assert!(sequential_key(bad).is_err(), "{bad}");
        }
        for bad in ["a", "Space+a", "Shift+?", ">", "+", "L>>D", "Gt+gt"] {
            assert!(parse_chord(bad).is_err(), "{bad}");
        }
        assert!(sequential_key("EnterA").is_err());
        let lua = execute_source(b"return {romaji={KA='ka', CommaA='small'}}", "names").unwrap();
        let mut settings = defaults().unwrap();
        apply_romaji(&mut settings, &returned_table(&lua).unwrap(), "names", true).unwrap();
        assert_eq!(crate::render(",", false, &settings), "、");
        assert_eq!(crate::render(",a", false, &settings), "small");
        assert_eq!(crate::render("ka", false, &settings), "ka");
    }

    #[test]
    fn multiple_mapping_and_binding_files_override_in_order() {
        let dir =
            std::env::temp_dir().join(format!("kakiume-multiple-files-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        let path = dir.join("settings.lua");
        fs::write(dir.join("first.lua"), "return {romaji={KA='甲',SA='左',A={macro='old'},B='旧',['Y>W|E']={macro='shared'}},macros={old=function() return '古' end,shared=function() return '一' end}}").unwrap();
        fs::write(dir.join("sub/second.lua"), "return {romaji={KA='乙',A='新',B={macro='shared'},['Y>W']={text='変更',convert=false}},macros={shared=function() return '二' end}}").unwrap();
        fs::write(dir.join("bindings.lua"), "return {bindings={{keyname='Enter',context='input',command='delete_all'},{keyname='Left',context='input',command='delete_char'}}}").unwrap();
        fs::write(
            dir.join("bindings2.lua"),
            "return {bindings={{keyname='Enter',context='input',command='convert'}}}",
        )
        .unwrap();
        fs::write(&path, "return {romaji={'first.lua','sub/second.lua'},bindings={'bindings.lua','bindings2.lua'}}").unwrap();
        let settings = load(&path, false).unwrap();
        assert_eq!(crate::render("ka", false, &settings), "乙");
        assert_eq!(crate::render("sa", false, &settings), "左");
        assert_eq!(crate::render("a", false, &settings), "新");
        assert!(!settings.chords.contains_key(&parse_chord("A").unwrap()));
        assert_eq!(
            settings.chords[&parse_chord("B").unwrap()],
            KeyOutput::Macro("shared".into())
        );
        assert_eq!(
            settings.chords[&parse_chord("Y>W").unwrap()],
            KeyOutput::Text(TextOutput {
                text: "変更".into(),
                convert: false,
                reading: None,
                alternatives: Vec::new()
            })
        );
        for name in ["Y>E", "Y>W+E"] {
            assert_eq!(
                settings.chords[&parse_chord(name).unwrap()],
                KeyOutput::Macro("shared".into())
            );
        }
        assert!(settings.macros["shared"]
            .source_name
            .ends_with("sub/second.lua"));
        assert!(settings.macros["old"].source_name.ends_with("first.lua"));
        assert_eq!(
            settings.bindings[&(parse_chord("Enter").unwrap(), Context::Input)],
            Command::Convert
        );
        assert_eq!(
            settings.bindings[&(parse_chord("Left").unwrap(), Context::Input)],
            Command::DeleteChar
        );
        fs::write(&path, "return {romaji={'sub/second.lua','first.lua'}}").unwrap();
        let reversed = load(&path, false).unwrap();
        assert_eq!(crate::render("ka", false, &reversed), "甲");
        assert_eq!(
            reversed.chords[&parse_chord("A").unwrap()],
            KeyOutput::Macro("old".into())
        );
        for source in [
            "return {romaji={'first.lua',17}}",
            "return {romaji={[1]='first.lua',[3]='sub/second.lua'}}",
            "return {romaji={extra='first.lua'}}",
            "return {romaji={''}}",
            "return {bindings={'bindings.lua', {keyname='Enter'}}}",
            "return {bindings={[2]='bindings.lua'}}",
        ] {
            fs::write(&path, source).unwrap();
            assert!(load(&path, false).is_err(), "{source}");
        }
        fs::write(&path, "return {romaji={'first.lua','missing.lua'}}").unwrap();
        assert!(load(&path, false).unwrap_err().contains("missing.lua"));
        fs::write(&path, "return {romaji={}}").unwrap();
        assert_eq!(
            crate::render("ka", false, &load(&path, false).unwrap()),
            "か"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_and_errors() {
        let bundled = defaults().unwrap();
        assert!(bundled.romaji.len() > 180); // Basic syllables and continuation rules live in Lua.
        assert_eq!(bundled.romaji["do"], RomajiRule::Output("ど".into()));
        assert_eq!(
            bundled.romaji["-"],
            RomajiRule::Candidates(vec!["ー".into(), "－".into()])
        );
        assert_eq!(bundled.romaji["xtsu"], RomajiRule::Output("っ".into()));
        assert_eq!(bundled.romaji["n"], RomajiRule::Final("ん".into()));
        assert_eq!(
            bundled.romaji["kk"],
            RomajiRule::Carry {
                output: "っ".into(),
                pending: "k".into()
            }
        );
        assert_eq!(
            bundled.romaji["nk"],
            RomajiRule::Carry {
                output: "ん".into(),
                pending: "k".into()
            }
        );
        assert!(!bundled.held_keys.contains(&(b' ' as u32)));
        let dir = env::temp_dir().join(format!(
            "kakiume-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            load(&dir.join("absent.lua"), true).unwrap().romaji,
            bundled.romaji
        );
        assert!(load(&dir.join("absent.lua"), false).is_err());
        fs::write(
            dir.join("romaji.lua"),
            "return {romaji = {KA = 'カ', NYA = 'にゃ', [\"Period\"] = '。', [\"Space+E\"] = 'き', [\"Ctrl+J\"] = 'じ', [\"Space+Minus\"] = '〜'}}",
        )
        .unwrap();
        let path = dir.join("settings.lua");
        fs::write(&path, "return {romaji = 'romaji.lua', dictionaries = {}}").unwrap();
        let lua = execute(&path).unwrap();
        for name in [
            "dofile", "loadfile", "require", "io", "os", "package", "debug",
        ] {
            assert!(
                matches!(lua.globals().get::<Value>(name).unwrap(), Value::Nil),
                "{name}"
            );
        }
        let settings = load(&path, false).unwrap();
        assert_eq!(settings.romaji["ka"], RomajiRule::Output("カ".into()));
        assert_eq!(settings.romaji["shi"], RomajiRule::Output("し".into())); // Unspecified keys retain defaults.
        assert_eq!(settings.romaji["nya"], RomajiRule::Output("にゃ".into()));
        assert_eq!(settings.romaji["."], RomajiRule::Output("。".into()));
        for symbol in "1234567890!\"#$%&'()=~|\\@[`+?;><_".chars() {
            assert!(
                settings.romaji.contains_key(&symbol.to_string()),
                "missing {symbol}"
            );
        }
        assert_eq!(
            settings.chords[&parse_chord("Space+Minus").unwrap()],
            KeyOutput::from("〜")
        );
        assert_eq!(
            parse_chord("Ctrl+Period").unwrap().groups[0][0],
            b'.' as u32
        );
        assert_eq!(parse_chord("Ctrl+Minus").unwrap().groups[0][0], b'-' as u32);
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
        assert!(parse_chord("A+B+C+D+E+F+G+H+I").is_err());
        assert_eq!(parse_chord("A").unwrap().groups[0][0], b'A' as u32);
        assert_eq!(parse_chord("Henkan").unwrap().groups[0][0], HENKAN_KEY);
        assert!(parse_chord("Ctrl+Hyphen").is_err());
        assert!(settings.held_keys.contains(&(b' ' as u32)));
        assert_eq!(
            settings.chords[&parse_chord("Space+E").unwrap()],
            KeyOutput::from("き")
        );
        assert_eq!(
            settings.chords[&parse_chord("Ctrl+J").unwrap()],
            KeyOutput::from("じ")
        );
        assert!(parse_chord("Space+Space").is_err());
        assert!(parse_chord("Ctrl+Foo").is_err());
        assert_eq!(
            parse_chord("Shift+Ctrl+J").unwrap(),
            parse_chord("Ctrl+Shift+J").unwrap()
        );
        for (source, error) in [
            ("return {romaji = {[\"L>D\"] = {macro = 'missing'}}}", "undefined macro"),
            ("return {romaji = {[\"L>D\"] = {macro = 'x', text = 'ない'}}}", "only macro"),
            ("return {romaji = {ZZ = {macro = 'x'}}, macros = {x = function() return 'ない' end}}", "not sequential romaji"),
            ("return {romaji = {}, macros = {x = 'not a function'}}", "must be a function"),
            (
                "return {romaji = {ZZ = {text = ''}}}",
                "invalid romaji value",
            ),
            (
                "return {romaji = {ZZ = {text = 'ない', convert = 'false'}}}",
                "boolean",
            ),
            (
                "return {romaji = {ZZ = {text = '漢字', reading = 'かんじ'}}}",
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
                "return {romaji = {N = {final = 'ん', extra = 'x'}}}",
                "final rule",
            ),
            (
                "return {romaji = {[\"Ctrl+J\"] = {'じ', 'j'}}}",
                "chords require",
            ),
            (
                "return {romaji = {[\"Exclam\"] = {candidates = {}}}}",
                "candidates",
            ),
            (
                "return {romaji = {[\"Exclam\"] = {candidates = {'！', '！'}}}}",
                "duplicate candidates",
            ),
            (
                "return {romaji = {[\"Exclam\"] = {candidates = {[2] = '！'}}}}",
                "dense list",
            ),
            (
                "return {romaji = {[\"Exclam\"] = {candidates = {'！'}, final = '!' }}}",
                "invalid candidates rule",
            ),
            ("return {romaji = {[\"LbracketRbracket\"] = {pairs = {}}}}", "dense list"),
            (
                "return {romaji = {[\"LbracketRbracket\"] = {pairs = {{'「'}}}}}",
                "two strings",
            ),
            (
                "return {romaji = {[\"LbracketRbracket\"] = {pairs = {{'「', '」', '余'}}}}}",
                "two strings",
            ),
            (
                "return {romaji = {[\"A\"] = {pairs = {{'「', '」'}}}}}",
                "two-symbol key",
            ),
            (
                "return {romaji = {[\"LbracketRbracket\"] = {pairs = {{'「', '」'}}, final = '？'}}}",
                "invalid pairs rule",
            ),
        ] {
            fs::write(dir.join("romaji.lua"), source).unwrap();
            assert!(load(&path, false).unwrap_err().contains(error), "{source}");
        }
        fs::write(&path, "return {bindings = {{keyname=\"Space\", context='input', command='commit'}, {keyname=\"Ctrl+Enter\", context='conversion', command='cancel'}}, appearance={preedit={foreground='#123456', background='#F0F0F0'}}}").unwrap();
        let customized = load(&path, false).unwrap();
        assert_eq!(
            customized.bindings[&(parse_chord("Space").unwrap(), Context::Input)],
            Command::Commit
        );
        assert_eq!(
            customized.bindings[&(parse_chord("Ctrl+Enter").unwrap(), Context::Conversion)],
            Command::Cancel
        );
        assert_eq!(customized.preedit_style.foreground, Some(0x123456));
        fs::write(
            dir.join("bindings.lua"),
            "return {bindings={{keyname=\"Ctrl+J\",context='input',command='convert'}, {keyname=\"Space+E\",context='input',command='convert'}}}",
        )
        .unwrap();
        fs::write(&path, "return {bindings='bindings.lua'}").unwrap();
        let external_bindings = load(&path, false).unwrap();
        assert_eq!(
            external_bindings.bindings[&(parse_chord("Ctrl+J").unwrap(), Context::Input)],
            Command::Convert
        );
        assert!(external_bindings.held_keys.contains(&(b' ' as u32)));
        fs::write(&path, "return {appearance={preedit={foreground='red'}}}").unwrap();
        assert!(load(&path, false).unwrap_err().contains("#RRGGBB"));
        fs::write(&path, "return {romaji = 'missing.lua'}").unwrap();
        assert!(load(&path, false).unwrap_err().contains("missing.lua"));
        fs::write(
            &path,
            "return {dictionaries = {{format='mecab-ipadic',path='dict'}}}",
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
            "return {dictionaries={{format='kakiume-binary',path='mini.kdict'}}}",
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
        fs::write(&path, "while true do end").unwrap();
        assert!(load(&path, false)
            .unwrap_err()
            .contains("instruction limit"));
        fs::remove_dir_all(dir).unwrap();
    }
}
