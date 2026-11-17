//! A persistent, sandboxed Lua VM per input context. Callbacks build bounded
//! operation lists; the core applies the whole logical input transactionally.
use crate::config::{self, Chord, Command, Context, KeyOutput, KeyScript, RomajiRule};
use mlua::chunk::ChunkMode;
use mlua::{Lua, MultiValue, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

type Bindings = HashMap<(Chord, Context), Command>;
/// How `default {script = ...}` writes the text of the current key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScriptKind {
    Hiragana,
    Katakana,
    HalfKatakana,
    Alphabet,
    HalfAlphabet,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Script {
    pub kind: ScriptKind,
    /// Alphabet case; `None` follows Shift.
    pub capital: Option<bool>,
}

#[derive(Clone, Debug)]
pub(crate) enum Operation {
    /// `default()`; with a script, the key's romaji output is written in that script.
    Default(Option<Script>),
    Romaji(String),
    Insert(KeyOutput),
    Command(Command),
    /// Make every other key held right now ignore its own release (see `pressed`).
    IgnorePressed,
    /// Deliver a key as `default()` would, without bindings or hooks.
    Press(u32),
}
#[derive(Default)]
struct Queue {
    active: bool,
    used: usize,
    actions: Vec<Operation>,
}
impl Queue {
    fn push(&mut self, op: Operation) -> mlua::Result<()> {
        if !self.active {
            return Err(mlua::Error::runtime(
                "input operations are only available in callbacks",
            ));
        }
        if self.used >= 32 {
            return Err(mlua::Error::runtime(
                "at most 32 operations per logical input",
            ));
        }
        self.used += 1;
        self.actions.push(op);
        Ok(())
    }
}

pub(crate) struct Snapshot {
    pub key: String,
    pub modifiers: Vec<String>,
    pub modifiers_lr: Vec<String>,
    pub pressed: Vec<String>,
    pub binding: Option<&'static str>,
    pub executed: bool,
    pub repeat: bool,
    pub preedit: String,
    pub raw: String,
    pub pending: String,
    pub context: &'static str,
    pub ime_enabled: bool,
}

pub(crate) struct Runtime {
    lua: Lua,
    queue: Rc<RefCell<Queue>>,
    bindings: Option<Bindings>,
    passthrough: Option<Vec<u32>>,
    ignore: Option<Vec<u32>>,
    trigger_on_press: Option<bool>,
    name: String,
}
fn argument(mut args: MultiValue) -> mlua::Result<Value> {
    if args.len() != 1 {
        return Err(mlua::Error::runtime("expected exactly one argument"));
    }
    Ok(args.pop_front().unwrap())
}
fn text(value: Value) -> mlua::Result<String> {
    let Value::String(s) = value else {
        return Err(mlua::Error::runtime("expected a string"));
    };
    let s = s.to_str()?.to_string();
    if s.is_empty() || s.contains('\0') || s.len() > 16 * 1024 {
        return Err(mlua::Error::runtime(
            "expected nonempty UTF-8 without NUL, at most 16 KiB",
        ));
    }
    Ok(s)
}

impl Runtime {
    pub fn load(script: &KeyScript) -> Result<Self, String> {
        let run = || -> mlua::Result<Self> {
            if script.source.len() > 1024 * 1024 {
                return Err(mlua::Error::runtime("Lua file exceeds 1 MiB"));
            }
            let lua = config::sandbox().map_err(mlua::Error::runtime)?;
            let queue = Rc::new(RefCell::new(Queue::default()));
            let globals = lua.globals();
            let q = queue.clone();
            globals.set(
                "default",
                lua.create_function(move |_, mut args: MultiValue| {
                    let script = match args.pop_front() {
                        None => None,
                        Some(Value::Table(table)) if args.is_empty() => {
                            for field in table.clone().pairs::<Value, Value>() {
                                let (field, _) = field?;
                                if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| matches!(s.as_ref(), "script" | "capital")))
                                {
                                    return Err(mlua::Error::runtime(
                                        "default accepts {script = ..., capital = ...}",
                                    ));
                                }
                            }
                            let kind = match table.raw_get::<Value>("script")? {
                                Value::String(name) => match name.to_str()?.as_ref() {
                                    "hiragana" => ScriptKind::Hiragana,
                                    "katakana" => ScriptKind::Katakana,
                                    "half_katakana" => ScriptKind::HalfKatakana,
                                    "alphabet" => ScriptKind::Alphabet,
                                    "half_alphabet" => ScriptKind::HalfAlphabet,
                                    _ => return Err(mlua::Error::runtime(
                                        "script must be hiragana, katakana, half_katakana, alphabet or half_alphabet",
                                    )),
                                },
                                _ => return Err(mlua::Error::runtime("default requires script")),
                            };
                            let capital = match table.raw_get::<Value>("capital")? {
                                Value::Nil => None,
                                Value::Boolean(value) => Some(value),
                                _ => return Err(mlua::Error::runtime("capital must be a boolean")),
                            };
                            Some(Script { kind, capital })
                        }
                        Some(_) => {
                            return Err(mlua::Error::runtime(
                                "default takes no arguments or {script = ..., capital = ...}",
                            ))
                        }
                    };
                    q.borrow_mut().push(Operation::Default(script))
                })?,
            )?;
            let q = queue.clone();
            globals.set(
                "romaji",
                lua.create_function(move |_, args: MultiValue| {
                    let s = text(argument(args)?)?;
                    if !s.bytes().all(|b| b.is_ascii_graphic()) {
                        return Err(mlua::Error::runtime(
                            "romaji accepts ASCII letters, digits and punctuation",
                        ));
                    }
                    q.borrow_mut()
                        .push(Operation::Romaji(s.to_ascii_lowercase()))
                })?,
            )?;
            let q = queue.clone();
            globals.set(
                "insert",
                lua.create_function(move |_, args: MultiValue| {
                    let value = argument(args)?;
                    let output = match config::parse_rule(value, "insert", "insert")
                        .map_err(mlua::Error::runtime)?
                    {
                        RomajiRule::Output(s) => KeyOutput::Text(s.into()),
                        RomajiRule::Text(s) => KeyOutput::Text(s),
                        _ => {
                            return Err(mlua::Error::runtime(
                                "insert accepts text, fixed text or alternatives",
                            ))
                        }
                    };
                    let check =
                        |s: &str| !s.is_empty() && !s.contains('\0') && s.len() <= 16 * 1024;
                    let valid = |t: &config::TextOutput| {
                        check(&t.text)
                            && t.reading.as_deref().is_none_or(check)
                            && t.alternatives.iter().all(|s| check(s))
                    };
                    let ok = match &output {
                        KeyOutput::Text(t) => valid(t),
                    };
                    if !ok {
                        return Err(mlua::Error::runtime("insert output exceeds 16 KiB"));
                    }
                    q.borrow_mut().push(Operation::Insert(output))
                })?,
            )?;
            let q = queue.clone();
            globals.set(
                "command",
                lua.create_function(move |_, args: MultiValue| {
                    let name = text(argument(args)?)?;
                    let cmd = Command::parse(&name).map_err(mlua::Error::runtime)?;
                    q.borrow_mut().push(Operation::Command(cmd))
                })?,
            )?;
            let q = queue.clone();
            globals.set(
                "ignore_keyevent_pressed",
                lua.create_function(move |_, args: MultiValue| {
                    if !args.is_empty() {
                        return Err(mlua::Error::runtime(
                            "ignore_keyevent_pressed takes no arguments",
                        ));
                    }
                    q.borrow_mut().push(Operation::IgnorePressed)
                })?,
            )?;
            let q = queue.clone();
            globals.set(
                "press",
                lua.create_function(move |_, args: MultiValue| {
                    let name = text(argument(args)?)?;
                    let key = config::key_code(&name).map_err(mlua::Error::runtime)?;
                    if crate::keyboard::modifier(key) != 0 {
                        return Err(mlua::Error::runtime("press cannot send a modifier key"));
                    }
                    q.borrow_mut().push(Operation::Press(key))
                })?,
            )?;
            for key in ["key", "preedit_text", "raw_text", "pending_text"] {
                globals.set(key, "")?;
            }
            for key in ["modifiers", "modifierslr", "pressed"] {
                globals.set(key, lua.create_table()?)?;
            }
            globals.set("context", "input")?;
            globals.set("ime_enabled", true)?;
            globals.set("is_repeat", false)?;
            globals.set("binding_executed", false)?;
            lua.load(script.source.as_ref())
                .set_name(&script.source_name)
                .set_mode(ChunkMode::Text)
                .exec()?;
            for name in ["keyevent", "before_bindings", "after_bindings"] {
                match globals.raw_get::<Value>(name)? {
                    Value::Function(_) => (),
                    Value::Nil if name != "keyevent" => (),
                    _ => return Err(mlua::Error::runtime(format!("{name} must be a function"))),
                }
            }
            if !matches!(globals.raw_get::<Value>("macros")?, Value::Nil) {
                return Err(mlua::Error::runtime(
                    "macros has been removed; define keyevent()",
                ));
            }
            let bindings = Self::parse_bindings(&lua)?;
            let passthrough = Self::parse_key_list(&lua, "passthrough")?;
            let ignore = Self::parse_key_list(&lua, "ignore")?;
            let trigger_on_press = Self::parse_trigger(&lua)?;
            Ok(Self {
                lua,
                queue,
                bindings,
                passthrough,
                ignore,
                trigger_on_press,
                name: script.source_name.clone(),
            })
        };
        run().map_err(|e| format!("{}: {e}", script.source_name))
    }
    // `trigger = "press"` runs plain keys when pressed; "release" (the default) when released.
    fn parse_trigger(lua: &Lua) -> mlua::Result<Option<bool>> {
        match lua.globals().raw_get::<Value>("trigger")? {
            Value::Nil => Ok(None),
            Value::String(text) => match &*text.to_str()? {
                "press" => Ok(Some(true)),
                "release" => Ok(Some(false)),
                _ => Err(mlua::Error::runtime(
                    "trigger must be \"press\" or \"release\"",
                )),
            },
            _ => Err(mlua::Error::runtime(
                "trigger must be \"press\" or \"release\"",
            )),
        }
    }
    // A list of main-key names (`passthrough`, `ignore`). Modifiers are not allowed:
    // the key matches with any modifier state when no input binding claims the stroke.
    fn parse_key_list(lua: &Lua, global: &str) -> mlua::Result<Option<Vec<u32>>> {
        let value = lua.globals().raw_get::<Value>(global)?;
        let Value::Table(table) = value else {
            if matches!(value, Value::Nil) {
                return Ok(None);
            }
            return Err(mlua::Error::runtime(format!(
                "{global} must be a list of key names"
            )));
        };
        let mut keys = Vec::new();
        for name in table.sequence_values::<String>() {
            let name = name?;
            let chord = config::parse_chord(&name).map_err(mlua::Error::runtime)?;
            let [group] = chord.groups.as_slice() else {
                return Err(mlua::Error::runtime(format!(
                    "{global} takes one key, not a combination: {name}"
                )));
            };
            let [key] = group.as_slice() else {
                return Err(mlua::Error::runtime(format!(
                    "{global} takes one key, not a combination: {name}"
                )));
            };
            if crate::keyboard::modifier(*key) != 0 {
                return Err(mlua::Error::runtime(format!(
                    "{global} cannot name a modifier key: {name}"
                )));
            }
            if keys.contains(key) {
                return Err(mlua::Error::runtime(format!(
                    "duplicate {global} key: {name}"
                )));
            }
            keys.push(*key);
        }
        keys.sort_unstable();
        Ok(Some(keys))
    }
    fn parse_bindings(lua: &Lua) -> mlua::Result<Option<Bindings>> {
        let Value::Table(table) = lua.globals().raw_get::<Value>("bindings")? else {
            if matches!(lua.globals().raw_get::<Value>("bindings")?, Value::Nil) {
                return Ok(None);
            }
            return Err(mlua::Error::runtime(
                "bindings must be a context-keyed table",
            ));
        };
        let mut out = HashMap::new();
        for pair in table.pairs::<String, mlua::Table>() {
            let (ctx, map) = pair?;
            let ctx = match ctx.as_str() {
                "input" => Context::Input,
                "conversion" => Context::Conversion,
                "imeoff" => Context::ImeOff,
                _ => return Err(mlua::Error::runtime("unknown binding context")),
            };
            for pair in map.pairs::<String, String>() {
                let (key, command) = pair?;
                let command = Command::parse(&command).map_err(mlua::Error::runtime)?;
                let chord = config::parse_chord(&key).map_err(mlua::Error::runtime)?;
                if out.insert((chord, ctx), command).is_some() {
                    return Err(mlua::Error::runtime(format!("duplicate binding: {key}")));
                }
            }
        }
        Ok(Some(out))
    }
    #[cfg(test)]
    pub(super) fn lua(&self) -> &Lua {
        &self.lua
    }
    pub fn bindings(&self) -> Option<&Bindings> {
        self.bindings.as_ref()
    }
    pub fn passthrough(&self) -> Option<&Vec<u32>> {
        self.passthrough.as_ref()
    }
    pub fn ignore(&self) -> Option<&Vec<u32>> {
        self.ignore.as_ref()
    }
    pub fn trigger_on_press(&self) -> Option<bool> {
        self.trigger_on_press
    }
    pub fn begin(&mut self) -> Result<(), String> {
        self.queue.borrow_mut().used = 0;
        config::reset_instruction_limit(&self.lua)
    }
    pub fn call(&mut self, name: &str, s: Snapshot) -> Result<Vec<Operation>, String> {
        let run = || -> mlua::Result<Vec<Operation>> {
            let g = self.lua.globals();
            g.set("key", s.key)?;
            for (name, keys) in [
                ("modifiers", s.modifiers),
                ("modifierslr", s.modifiers_lr),
                ("pressed", s.pressed),
            ] {
                let t = self.lua.create_table()?;
                for key in keys {
                    t.raw_set(key, true)?;
                }
                g.set(name, t)?;
            }
            g.set("binding_command", s.binding)?;
            g.set("binding_executed", s.executed)?;
            g.set("is_repeat", s.repeat)?;
            g.set("context", s.context)?;
            g.set("ime_enabled", s.ime_enabled)?;
            g.set("preedit_text", s.preedit)?;
            g.set("raw_text", s.raw)?;
            g.set("pending_text", s.pending)?;
            let function = match g.raw_get::<Value>(name)? {
                Value::Nil => return Ok(Vec::new()),
                Value::Function(f) => f,
                _ => return Err(mlua::Error::runtime(format!("{name} must be a function"))),
            };
            self.queue.borrow_mut().actions.clear();
            self.queue.borrow_mut().active = true;
            let result = function.call::<Value>(());
            self.queue.borrow_mut().active = false;
            if !matches!(result?, Value::Nil) {
                return Err(mlua::Error::runtime(
                    "callbacks must not return macro actions; call insert/command/default",
                ));
            }
            Ok(std::mem::take(&mut self.queue.borrow_mut().actions))
        };
        run().map_err(|e| format!("{}: {name}: {e}", self.name))
    }
}
