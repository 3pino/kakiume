//! Per-input-session Lua state. Shared Settings contain source, never mutable VMs.
use crate::config::{self, MacroDefinition, TextOutput};
use mlua::{Lua, Table, Value};
use std::collections::HashMap;

pub(crate) fn key_name(key: u32) -> String {
    config::key_name(key)
}

#[derive(Default)]
pub(crate) struct Runtime {
    vms: HashMap<String, Lua>,
}

#[derive(Clone)]
pub(crate) struct HistoryEntry {
    pub keys: Vec<String>,
    pub chord: bool,
}

pub(crate) struct Snapshot {
    pub preedit_text: String,
    pub raw_text: String,
    pub pending_text: String,
    pub context: &'static str,
    pub history: Vec<HistoryEntry>,
    pub held_keys: Vec<String>,
}

pub(crate) enum Insertion {
    Parts(Vec<TextOutput>),
    Romaji(String),
    Text(TextOutput),
}
pub(crate) struct Action {
    pub delete: usize,
    pub insertion: Option<Insertion>,
}

fn entry(lua: &Lua, value: &HistoryEntry) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.set("kind", if value.chord { "chord" } else { "key" })?;
    table.set("keys", lua.create_sequence_from(value.keys.clone())?)?;
    if !value.chord {
        table.set("key", value.keys.first().cloned())?;
    }
    Ok(table)
}

impl Runtime {
    pub fn call(
        &mut self,
        name: &str,
        definition: &MacroDefinition,
        snapshot: Snapshot,
    ) -> Result<Vec<Action>, String> {
        if !self.vms.contains_key(&definition.source_name) {
            let lua = config::execute_source(&definition.source, &definition.source_name)?;
            self.vms.insert(definition.source_name.clone(), lua);
        }
        let lua = &self.vms[&definition.source_name];
        config::reset_instruction_limit(lua)?;
        let run = || -> mlua::Result<Value> {
            let globals = lua.globals();
            globals.set("preedit_text", snapshot.preedit_text)?;
            globals.set("raw_text", snapshot.raw_text)?;
            globals.set("pending_text", snapshot.pending_text)?;
            globals.set("context", snapshot.context)?;
            let history = lua.create_table()?;
            for (index, value) in snapshot.history.iter().enumerate() {
                history.set(index + 1, entry(lua, value)?)?;
            }
            globals.set("history", history)?;
            globals.set("held_keys", lua.create_sequence_from(snapshot.held_keys)?)?;
            let root = config::returned_table(lua).map_err(mlua::Error::RuntimeError)?;
            let macros: Table = root.raw_get("macros")?;
            let function: mlua::Function = macros.raw_get(name)?;
            function.call(())
        };
        let value = run().map_err(|error| format!("macro {name:?}: {error}"))?;
        parse_actions(value).map_err(|error| format!("macro {name:?}: {error}"))
    }
}

fn string(value: Value) -> Result<String, String> {
    let Value::String(value) = value else {
        return Err("expected a string".into());
    };
    let value = value
        .to_str()
        .map_err(|error| error.to_string())?
        .to_owned();
    if value.is_empty() || value.contains('\0') || value.len() > 16 * 1024 {
        return Err("output must be nonempty UTF-8 without NUL, at most 16 KiB".into());
    }
    Ok(value)
}

fn parse_action(table: Table) -> Result<Action, String> {
    for field in table.clone().pairs::<Value, Value>() {
        let (key, _) = field.map_err(|error| error.to_string())?;
        if !matches!(key, Value::String(ref key) if key.to_str().is_ok_and(|key| matches!(key.as_ref(), "delete" | "romaji" | "text" | "reading" | "convert" | "alternatives" | "parts")))
        {
            return Err("unknown action field".into());
        }
    }
    let get = |key| {
        table
            .raw_get::<Value>(key)
            .map_err(|error| error.to_string())
    };
    let delete = match get("delete")? {
        Value::Nil => 0,
        Value::Integer(value) if (0..=256).contains(&value) => value as usize,
        _ => return Err("delete must be an integer in 0..256".into()),
    };
    let romaji = get("romaji")?;
    let text = get("text")?;
    let reading = get("reading")?;
    let convert = get("convert")?;
    let alternatives = get("alternatives")?;
    let parts = get("parts")?;
    let insertion = if !matches!(alternatives, Value::Nil) || !matches!(parts, Value::Nil) {
        if !matches!(romaji, Value::Nil)
            || !matches!(text, Value::Nil)
            || !matches!(reading, Value::Nil)
            || !matches!(convert, Value::Nil)
        {
            return Err(
                "alternatives/parts cannot be combined with romaji, text, reading, or convert"
                    .into(),
            );
        }
        if !matches!(alternatives, Value::Nil) && !matches!(parts, Value::Nil) {
            return Err("alternatives and parts cannot be combined".into());
        }
        if !matches!(alternatives, Value::Nil) {
            Some(Insertion::Text(config::parse_alternatives(alternatives)?))
        } else {
            let parts = config::parse_parts(parts)?;
            if parts.iter().any(|part| {
                part.text.len() > 16 * 1024
                    || part
                        .reading
                        .as_ref()
                        .is_some_and(|reading| reading.len() > 16 * 1024)
            }) {
                return Err("output exceeds 16 KiB".into());
            }
            Some(Insertion::Parts(parts))
        }
    } else if !matches!(romaji, Value::Nil) {
        if !matches!(text, Value::Nil)
            || !matches!(reading, Value::Nil)
            || !matches!(convert, Value::Nil)
        {
            return Err("romaji cannot be combined with text/reading/convert".into());
        }
        let romaji = string(romaji)?;
        if !romaji
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch.is_ascii_punctuation())
        {
            return Err("romaji requires lowercase ASCII letters, digits or punctuation".into());
        }
        Some(Insertion::Romaji(romaji))
    } else if !matches!(text, Value::Nil) {
        let convert = match convert {
            Value::Nil => true,
            Value::Boolean(value) => value,
            _ => return Err("convert must be a boolean".into()),
        };
        let reading = match reading {
            Value::Nil => None,
            value => Some(string(value)?),
        };
        if convert && reading.is_some() {
            return Err("reading requires convert=false".into());
        }
        Some(Insertion::Text(TextOutput {
            text: string(text)?,
            convert,
            reading,
            alternatives: Vec::new(),
        }))
    } else {
        if !matches!(reading, Value::Nil) || !matches!(convert, Value::Nil) {
            return Err("reading/convert require text".into());
        }
        None
    };
    if delete == 0 && insertion.is_none() {
        return Err("empty action; return nil for no operation".into());
    }
    Ok(Action { delete, insertion })
}

fn parse_actions(value: Value) -> Result<Vec<Action>, String> {
    match value {
        Value::Nil => Ok(Vec::new()),
        Value::String(_) => Ok(vec![Action {
            delete: 0,
            insertion: Some(Insertion::Text(string(value)?.into())),
        }]),
        Value::Table(table) => {
            if !matches!(
                table.raw_get::<Value>(1).map_err(|e| e.to_string())?,
                Value::Nil
            ) {
                let mut values = Vec::new();
                for item in table.pairs::<Value, Value>() {
                    let (index, value) = item.map_err(|e| e.to_string())?;
                    let Value::Integer(index) = index else {
                        return Err("action list must have only numeric indices".into());
                    };
                    if !(1..=32).contains(&index) {
                        return Err("action list supports 1..32 entries".into());
                    }
                    let Value::Table(action) = value else {
                        return Err("action list entries must be tables".into());
                    };
                    values.push((index, parse_action(action)?));
                }
                values.sort_by_key(|(index, _)| *index);
                if values
                    .iter()
                    .enumerate()
                    .any(|(i, (index, _))| *index != (i + 1) as i64)
                {
                    return Err("action list must be dense".into());
                }
                Ok(values.into_iter().map(|(_, action)| action).collect())
            } else {
                Ok(vec![parse_action(table)?])
            }
        }
        _ => Err("return nil, a string, an action table or an action list".into()),
    }
}
