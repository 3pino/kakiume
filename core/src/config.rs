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

pub fn punctuation(key: u32) -> bool {
    key <= 0x7f && b"-=,./;'[]\\`".contains(&(key as u8))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: u32, // Uppercase A-Z, 0-9, Space or normalized OEM symbol.
    pub mods: u32,
    pub space: bool,
}

fn parse_chord(name: &str) -> Result<Chord, String> {
    let mut tokens = name.split('+').collect::<Vec<_>>();
    if tokens.len() < 2 {
        return Err(format!("invalid chord: {name:?}"));
    }
    let key = tokens.pop().unwrap();
    let key = if key.len() == 1
        && key
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        key.as_bytes()[0] as u32
    } else {
        match key {
            "Space" => b' ' as u32,
            "Minus" => b'-' as u32,
            "Equal" => b'=' as u32,
            "Comma" => b',' as u32,
            "Period" => b'.' as u32,
            "Slash" => b'/' as u32,
            "Semicolon" => b';' as u32,
            "Quote" => b'\'' as u32,
            "BracketLeft" => b'[' as u32,
            "BracketRight" => b']' as u32,
            "Backslash" => b'\\' as u32,
            "Backquote" => b'`' as u32,
            "IntlBackslash" => INTL_BACKSLASH,
            _ => return Err(format!("unsupported chord key in {name:?}")),
        }
    };
    let (mut mods, mut space) = (0, false);
    for token in tokens {
        let bit = match token {
            "Shift" => SHIFT,
            "Ctrl" => CTRL,
            "Alt" => ALT,
            "Win" => WIN,
            "Space" if !space && key != 0x20 => {
                space = true;
                continue;
            }
            _ => return Err(format!("invalid modifier in {name:?}")),
        };
        if mods & bit != 0 {
            return Err(format!("duplicate modifier in {name:?}"));
        }
        mods |= bit;
    }
    Ok(Chord { key, mods, space })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomajiRule {
    Output(String),
    Carry { output: String, pending: String },
    Final(String), // Only at the end of the input, when committing.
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
    pub chords: HashMap<Chord, String>,
    pub space_shift: bool,
    pub max_key_len: usize,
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

fn execute_source(source: &[u8], name: &str) -> Result<Lua, String> {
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
    .map_err(|e| e.to_string())?;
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

fn execute(path: &Path) -> Result<Lua, String> {
    let source = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    execute_source(&source, &path.display().to_string())
}

fn returned_table(lua: &Lua) -> Result<Table, String> {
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

fn parse_rule(value: Value, name: &str, key: &str) -> Result<RomajiRule, String> {
    match value {
        Value::String(_) => Ok(RomajiRule::Output(rule_string(value, name, key)?)),
        Value::Table(table) => {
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

fn apply_romaji(result: &mut Settings, root: &Table, name: &str) -> Result<(), String> {
    let map = match root.get::<Value>("romaji").map_err(|e| e.to_string())? {
        Value::Table(t) => t,
        _ => return Err(format!("{name}: expected `return {{ romaji = {{...}} }}`")),
    };
    // Reject differently ordered spellings of the same chord within one file,
    // but permit user settings to override bundled defaults.
    let mut seen = HashSet::new();
    for entry in map.pairs::<Value, Value>() {
        let (key, value) = entry.map_err(|e| e.to_string())?;
        let Value::String(key) = key else {
            return Err(format!("{name}: romaji keys must be strings"));
        };
        let key = key.to_str().map_err(|e| e.to_string())?.to_owned();
        if key.contains('+') {
            let chord = parse_chord(&key).map_err(|e| format!("{name}: {e}"))?;
            if !seen.insert(chord) {
                return Err(format!("{name}: duplicate chord: {key:?}"));
            }
            result.space_shift |= chord.space;
            result.chords.insert(chord, rule_string(value, name, &key)?);
        } else {
            let symbol = key.len() == 1 && punctuation(key.as_bytes()[0] as u32);
            let roman = key.len() <= 8
                && key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'-' || b == b'\'');
            if key.is_empty() || !(symbol || roman) {
                return Err(format!("{name}: invalid romaji key: {key:?}"));
            }
            let rule = parse_rule(value, name, &key)?;
            result.max_key_len = result.max_key_len.max(key.len());
            result.romaji.insert(key, rule);
        }
    }
    Ok(())
}

fn binding_key(name: &str) -> Result<Chord, String> {
    let (prefix, key) = name.rsplit_once('+').unwrap_or(("", name));
    let special = match key {
        "Enter" => Some(ENTER_KEY),
        "Backspace" => Some(BACKSPACE_KEY),
        "Escape" => Some(ESCAPE_KEY),
        "Up" => Some(UP_KEY),
        "Down" => Some(DOWN_KEY),
        "Left" => Some(LEFT_KEY),
        "Right" => Some(RIGHT_KEY),
        "Muhenkan" => Some(MUHENKAN_KEY),
        "Henkan" => Some(HENKAN_KEY),
        _ => None,
    };
    let parse_name = if special.is_some() {
        if prefix.is_empty() {
            "Ctrl+A".to_owned()
        } else {
            format!("{prefix}+A")
        }
    } else if prefix.is_empty() {
        format!("Ctrl+{key}")
    } else {
        name.to_owned()
    };
    let mut chord = parse_chord(&parse_name)?;
    if prefix.is_empty() {
        chord.mods = 0;
    }
    if let Some(code) = special {
        chord.key = code;
    }
    Ok(chord)
}

fn apply_bindings(result: &mut Settings, root: &Table, name: &str) -> Result<(), String> {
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
            Some("delete_char") => Command::DeleteChar,
            Some("delete_all") => Command::DeleteAll,
            Some("ime_off") => Command::ImeOff,
            Some("ime_on") => Command::ImeOn,
            Some("katakana") => Command::Katakana,
            Some("commit") => Command::Commit,
            Some("cancel") => Command::Cancel,
            _ => return Err(format!("{name}: invalid binding command for {key:?}")),
        };
        let chord = binding_key(&key).map_err(|e| format!("{name}: {e}"))?;
        if !seen.insert((chord, context)) {
            return Err(format!("{name}: duplicate binding: {key:?}"));
        }
        result.space_shift |= chord.space;
        result.bindings.insert((chord, context), command);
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
    apply_romaji(&mut result, &root, "examples/romaji.lua")?;
    let lua = execute_source(DEFAULT_BINDINGS.as_bytes(), "examples/bindings.lua")?;
    apply_bindings(&mut result, &returned_table(&lua)?, "examples/bindings.lua")?;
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
    if let Some(romaji) = field_string(&settings, "romaji")? {
        let path = resolve(&romaji, base)?;
        let romaji_lua = execute(&path)?;
        apply_romaji(
            &mut result,
            &returned_table(&romaji_lua)?,
            &path.display().to_string(),
        )?;
    }
    match settings
        .get::<Value>("bindings")
        .map_err(|e| e.to_string())?
    {
        Value::String(path) => {
            let path = resolve(path.to_str().map_err(|e| e.to_string())?.as_ref(), base)?;
            let lua = execute(&path)?;
            apply_bindings(
                &mut result,
                &returned_table(&lua)?,
                &path.display().to_string(),
            )?;
        }
        Value::Table(_) | Value::Nil => {
            apply_bindings(&mut result, &settings, &path.display().to_string())?
        }
        _ => return Err("bindings must be a list or path".into()),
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
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_errors() {
        let bundled = defaults().unwrap();
        assert!(bundled.romaji.len() > 180); // Basic syllables and continuation rules live in Lua.
        assert_eq!(bundled.romaji["do"], RomajiRule::Output("ど".into()));
        assert_eq!(bundled.romaji["-"], RomajiRule::Output("ー".into()));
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
        assert!(!bundled.space_shift);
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
            "return {romaji = {ka = 'カ', nya = 'にゃ', ['.'] = '。', ['Space+E'] = 'き', ['Ctrl+J'] = 'じ', ['Space+Minus'] = '〜'}}",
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
        assert_eq!(settings.chords[&parse_chord("Space+Minus").unwrap()], "〜");
        assert_eq!(parse_chord("Ctrl+Period").unwrap().key, b'.' as u32);
        assert!(parse_chord("Ctrl+-").is_err());
        assert!(parse_chord("Ctrl+Hyphen").is_err());
        assert!(settings.space_shift);
        assert_eq!(
            settings.chords[&Chord {
                key: b'E' as u32,
                mods: 0,
                space: true
            }],
            "き"
        );
        assert_eq!(
            settings.chords[&Chord {
                key: b'J' as u32,
                mods: CTRL,
                space: false
            }],
            "じ"
        );
        assert!(parse_chord("Space+Space").is_err());
        assert!(parse_chord("Ctrl+Foo").is_err());
        assert_eq!(
            parse_chord("Shift+Ctrl+J").unwrap(),
            parse_chord("Ctrl+Shift+J").unwrap()
        );
        for (source, error) in [
            ("return {romaji = {kk = {'っ', 'kk'}}}", "pending input"),
            ("return {romaji = {kk = {'っ', 'K'}}}", "pending input"),
            (
                "return {romaji = {kk = {'っ', 'k', 'extra'}}}",
                "carry rule",
            ),
            (
                "return {romaji = {n = {final = 'ん', extra = 'x'}}}",
                "final rule",
            ),
            (
                "return {romaji = {['Ctrl+J'] = {'じ', 'j'}}}",
                "expected string",
            ),
        ] {
            fs::write(dir.join("romaji.lua"), source).unwrap();
            assert!(load(&path, false).unwrap_err().contains(error), "{source}");
        }
        fs::write(&path, "return {bindings = {{keyname='Space', context='input', command='commit'}, {keyname='Ctrl+Enter', context='conversion', command='cancel'}}, appearance={preedit={foreground='#123456', background='#F0F0F0'}}}").unwrap();
        let customized = load(&path, false).unwrap();
        assert_eq!(
            customized.bindings[&(binding_key("Space").unwrap(), Context::Input)],
            Command::Commit
        );
        assert_eq!(
            customized.bindings[&(binding_key("Ctrl+Enter").unwrap(), Context::Conversion)],
            Command::Cancel
        );
        assert_eq!(customized.preedit_style.foreground, Some(0x123456));
        fs::write(
            dir.join("bindings.lua"),
            "return {bindings={{keyname='Ctrl+J',context='input',command='convert'}, {keyname='Space+E',context='input',command='convert'}}}",
        )
        .unwrap();
        fs::write(&path, "return {bindings='bindings.lua'}").unwrap();
        let external_bindings = load(&path, false).unwrap();
        assert_eq!(
            external_bindings.bindings[&(binding_key("Ctrl+J").unwrap(), Context::Input)],
            Command::Convert
        );
        assert!(external_bindings.space_shift);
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
