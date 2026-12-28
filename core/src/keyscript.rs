//! A persistent, sandboxed Lua VM per input context. Callbacks build bounded
//! operation lists; the core applies the whole logical input transactionally.
use crate::config::{self, Command, KeyOutput, KeyScript, RomajiRule};
use mlua::chunk::ChunkMode;
use mlua::{Lua, MultiValue, Table, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What is wrong in a key script, found by the same Lua and the same steps as the input
/// method's loading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    /// The line of the script it is about, when known.
    pub line: Option<u32>,
    /// The text is not Lua (found without running any of it); else loading it failed.
    pub syntax: bool,
    /// What Lua or the check says, without the file and the line.
    pub message: String,
}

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
    /// `default {mode = ...}`: this key is typed in a dictionary mode.
    DefaultInMode(String),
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
    pub mode: Option<String>,
}

pub(crate) struct Runtime {
    lua: Lua,
    queue: Rc<RefCell<Queue>>,
    passthrough: Option<Vec<u32>>,
    ignore: Option<Vec<u32>>,
    trigger_on_press: Option<bool>,
    name: String,
    /// The latest callback error as one line for the screen (`take_problem`).
    problem: Option<String>,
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

// The name Lua puts before a line number: the file name, without its folders.
fn chunk_file(source_name: &str) -> &str {
    source_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(source_name)
}
fn chunk_name(source_name: &str) -> String {
    format!("@{}", chunk_file(source_name))
}

// The line Lua names in `text` ("keyevent.lua:3: ..."), and where the message after it starts.
fn located(text: &str, file: &str) -> Option<(u32, usize)> {
    // Lua shortens a long chunk name from the front ("...").
    let mut start = file.len().saturating_sub(40);
    while !file.is_char_boundary(start) {
        start += 1;
    }
    let marker = format!("{}:", &file[start..]);
    for (at, _) in text.match_indices(&marker) {
        let rest = &text[at + marker.len()..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 && rest[digits..].starts_with(':') {
            return Some((rest[..digits].parse().ok()?, at + marker.len() + digits + 1));
        }
    }
    None
}

fn describe(error: &mlua::Error, file: &str) -> ScriptError {
    // An error from one of the functions of `host` has the place in its traceback.
    let (mut cause, mut traceback) = (error, None);
    while let mlua::Error::CallbackError {
        cause: inner,
        traceback: trace,
    } = cause
    {
        (cause, traceback) = (inner, Some(trace.as_str()));
    }
    let (text, syntax) = match cause {
        mlua::Error::SyntaxError { message, .. } => (message.clone(), true),
        mlua::Error::RuntimeError(message) => (message.clone(), false),
        other => (other.to_string(), false),
    };
    let text = text.split("\nstack traceback:").next().unwrap_or_default();
    let (line, message) = match located(text, file) {
        Some((line, at)) => (Some(line), &text[at..]),
        None => (
            traceback
                .and_then(|trace| located(trace, file))
                .map(|(line, _)| line),
            text,
        ),
    };
    ScriptError {
        line,
        syntax,
        message: message.replace('\n', " ").trim().to_owned(),
    }
}

// The line that assigns `global`, for an error Lua gives no line for (a value of the wrong
// kind): the top level runs once more, in a new sandbox that notes where it was assigned.
fn assignment_line(script: &KeyScript, global: &'static str) -> Option<u32> {
    let lua = config::sandbox().ok()?;
    host(&lua, &Rc::default()).ok()?;
    let line = Rc::new(Cell::new(None));
    let found = line.clone();
    let note = lua
        .create_function(move |lua, (table, key, value): (Table, Value, Value)| {
            if let Value::String(ref name) = key {
                if name.to_str().is_ok_and(|name| &*name == global) {
                    let at = lua.inspect_stack(1, |debug| debug.current_line()).flatten();
                    found.set(at.and_then(|at| u32::try_from(at).ok()));
                }
            }
            table.raw_set(key, value)
        })
        .ok()?;
    let meta = lua.create_table().ok()?;
    meta.raw_set("__newindex", note).ok()?;
    lua.globals().set_metatable(Some(meta)).ok()?;
    // It fails or succeeds as before; only the line is wanted.
    let _ = lua
        .load(script.source.as_ref())
        .set_name(chunk_name(&script.source_name))
        .set_mode(ChunkMode::Text)
        .exec();
    line.get()
}

/// Checks a key script as the input method loads it (`Runtime::load`). Lua compiles the
/// whole text before it runs any of it, so a syntax error is found without running the
/// script. Otherwise its top level runs as it does there, in the sandbox (no files, no
/// processes, no input); `keyevent()` and the other callbacks are not called.
pub(crate) fn check(script: &KeyScript) -> Result<(), ScriptError> {
    let Err((global, error)) = Runtime::build(script) else {
        return Ok(());
    };
    let mut found = describe(&error, chunk_file(&script.source_name));
    if found.line.is_none() {
        found.line = global.and_then(|global| assignment_line(script, global));
    }
    Err(found)
}

// The functions and variables a script finds when it is loaded.
fn host(lua: &Lua, queue: &Rc<RefCell<Queue>>) -> mlua::Result<()> {
    let globals = lua.globals();
    let q = queue.clone();
    globals.set(
        "default",
        lua.create_function(move |_, mut args: MultiValue| {
            if let (1, Some(Value::Table(table))) = (args.len(), args.front()) {
                if let Value::String(mode) = table.raw_get::<Value>("mode")? {
                    let mode = mode.to_str()?.to_string();
                    if table.clone().pairs::<Value, Value>().count() != 1
                        || crate::modes::mode_name_problem(&mode).is_some()
                    {
                        return Err(mlua::Error::runtime(
                            "default accepts {mode = \"name\"} alone",
                        ));
                    }
                    return q.borrow_mut().push(Operation::DefaultInMode(mode));
                }
            }
            let script = match args.pop_front() {
                None => None,
                Some(Value::Table(table)) if args.is_empty() => {
                    for field in table.clone().pairs::<Value, Value>() {
                        let (field, _) = field?;
                        if !matches!(field, Value::String(ref s) if s.to_str().is_ok_and(|s| matches!(s.as_ref(), "script" | "capital")))
                        {
                            return Err(mlua::Error::runtime(
                                "default accepts {script = ..., capital = ...} or {mode = ...}",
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
            let check = |s: &str| !s.is_empty() && !s.contains('\0') && s.len() <= 16 * 1024;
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
    Ok(())
}

impl Runtime {
    pub fn load(script: &KeyScript) -> Result<Self, String> {
        Self::build(script).map_err(|(_, e)| format!("{}: {e}", script.source_name))
    }
    // The script in a new sandbox; on failure also the variable at fault, for the errors
    // that name no line.
    fn build(script: &KeyScript) -> Result<Self, (Option<&'static str>, mlua::Error)> {
        let mut at_fault = None;
        let mut run = || -> mlua::Result<Self> {
            if script.source.len() > 1024 * 1024 {
                return Err(mlua::Error::runtime("Lua file exceeds 1 MiB"));
            }
            let lua = config::sandbox().map_err(mlua::Error::runtime)?;
            let queue = Rc::new(RefCell::new(Queue::default()));
            host(&lua, &queue)?;
            let globals = lua.globals();
            lua.load(script.source.as_ref())
                .set_name(chunk_name(&script.source_name))
                .set_mode(ChunkMode::Text)
                .exec()?;
            for name in ["keyevent", "before_bindings", "after_bindings"] {
                at_fault = Some(name);
                match globals.raw_get::<Value>(name)? {
                    Value::Function(_) => (),
                    Value::Nil if name != "keyevent" => (),
                    _ => return Err(mlua::Error::runtime(format!("{name} must be a function"))),
                }
            }
            at_fault = Some("macros");
            if !matches!(globals.raw_get::<Value>("macros")?, Value::Nil) {
                return Err(mlua::Error::runtime(
                    "macros has been removed; define keyevent()",
                ));
            }
            at_fault = Some("bindings");
            if !matches!(globals.raw_get::<Value>("bindings")?, Value::Nil) {
                return Err(mlua::Error::runtime(
                    "bindings has moved to bindings.tsv (settings.jsonc: \"bindings\": \"bindings.tsv\")",
                ));
            }
            at_fault = Some("passthrough");
            let passthrough = Self::parse_key_list(&lua, "passthrough")?;
            at_fault = Some("ignore");
            let ignore = Self::parse_key_list(&lua, "ignore")?;
            at_fault = Some("trigger");
            let trigger_on_press = Self::parse_trigger(&lua)?;
            Ok(Self {
                lua,
                queue,
                passthrough,
                ignore,
                trigger_on_press,
                name: script.source_name.clone(),
                problem: None,
            })
        };
        run().map_err(|e| (at_fault, e))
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
            let name = name.map_err(|e| mlua::Error::runtime(format!("{global}: {e}")))?;
            let chord = config::parse_chord(&name)
                .map_err(|e| mlua::Error::runtime(format!("{global}: {e}")))?;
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
    #[cfg(test)]
    pub(super) fn lua(&self) -> &Lua {
        &self.lua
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
    /// The callback error `call` returned last, as "keyevent.lua 3 行目: ...".
    pub fn take_problem(&mut self) -> Option<String> {
        self.problem.take()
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
            g.set("mode_name", s.mode)?;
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
        let result = run();
        result.map_err(|e| {
            let file = chunk_file(&self.name);
            let found = describe(&e, file);
            let line = found
                .line
                .map(|line| format!(" {line} 行目"))
                .unwrap_or_default();
            self.problem = Some(format!("{file}{line}: {}", found.message));
            format!("{}: {name}: {e}", self.name)
        })
    }
}
