//! What `kakiume-dict check` reports: what keeps the input method from reading the settings and the files they
//! name as written.

use crate::config;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct CheckReport {
    /// The tables and the script `settings.jsonc` names: (setting, file).
    pub files: Vec<(&'static str, PathBuf)>,
    /// What the input method cannot read, or leaves out.
    pub errors: Vec<String>,
    /// Names in `settings.jsonc` which nothing reads.
    pub warnings: Vec<String>,
}

/// The names at the top of `settings.jsonc`. A test holds them to what the loader reads.
const KEYS: [&str; 14] = [
    "romaji",
    "final",
    "symbols",
    "bindings",
    "keyevent",
    "modifiers_policy",
    "appearance",
    "conversion",
    "dictionaries",
    "disabled_dictionaries",
    "learning",
    "user_dictionary",
    "modes",
    "mode_options",
];

type TableCheck = fn(&str, &str) -> Result<(), String>;

pub fn check_all(settings: &Path) -> CheckReport {
    let mut report = CheckReport::default();
    let name = settings.display().to_string();
    let json = match fs::read(settings)
        .map_err(|error| format!("{name}: {error}"))
        .and_then(|bytes| config::parse_jsonc(&bytes, &name))
    {
        Ok(json) => json,
        Err(error) => {
            report.errors.push(error);
            return report;
        }
    };
    report.warnings = unknown_names(&json, &name);
    // Everything the input method loads when it starts; it stops at the first thing it cannot read.
    if let Err(error) = config::check_settings(settings) {
        report.errors.push(error);
    }
    let base = settings.parent().unwrap_or_else(|| Path::new("."));
    // Each table by itself as well: every one of them is reported, and assignments which loading leaves out.
    let tables: [(&str, Option<TableCheck>); 4] = [
        ("romaji", Some(config::check_romaji)),
        ("final", None),
        ("symbols", Some(config::check_symbols)),
        ("bindings", Some(config::check_bindings)),
    ];
    for (setting, check) in tables {
        let Some(file) = json.get(setting).and_then(Value::as_str) else { continue };
        let Ok(path) = config::resolve(file, base) else { continue };
        report.files.push((setting, path.clone()));
        let (Some(check), Ok(source)) = (check, fs::read_to_string(&path)) else { continue };
        let file = path.display().to_string();
        let mut found: Vec<String> = check(&source, &file).err().into_iter().collect();
        if setting == "bindings" {
            let lists = crate::invoked::runnable("`3pino-works kakiume commands`");
            found.extend(crate::bindings_tsv::unknown_commands(&source).into_iter().map(|(line, command)| {
                format!("{file}:{line}: unknown command {command:?} ({lists} lists them)")
            }));
        }
        for error in found {
            if !report.errors.contains(&error) {
                report.errors.push(error);
            }
        }
    }
    if let Ok(Some(script)) = config::check_key_script(settings) {
        report.files.push(("keyevent", script.path.clone()));
        let file = script.path.display().to_string();
        if let Some(error) = script.error {
            // Loading may have said it already, in Lua's words.
            if !report.errors.iter().any(|known| known.contains(&file)) {
                let line = error.line.map_or(String::new(), |line| format!(":{line}"));
                report.errors.push(format!("{file}{line}: {}", error.message));
            }
        }
    }
    report
}

/// The names nothing reads: the loader passes them over in silence. (In `conversion`, `learning`,
/// `user_dictionary` and the modes it refuses them.)
fn unknown_names(json: &Value, name: &str) -> Vec<String> {
    const STYLE: [&str; 3] = ["foreground", "background", "underline"];
    let mut out = Vec::new();
    let mut of = |value: &Value, at: &str, known: &[&str]| {
        for key in value.as_object().into_iter().flat_map(|map| map.keys()) {
            if !known.contains(&key.as_str()) {
                out.push(format!("{name}: unknown setting {:?}", format!("{at}{key}")));
            }
        }
    };
    of(json, "", &KEYS);
    let appearance = &json["appearance"];
    of(appearance, "appearance.", &["preedit", "converting"]);
    of(&appearance["preedit"], "appearance.preedit.", &STYLE);
    of(&appearance["converting"], "appearance.converting.", &STYLE);
    for dictionary in json["dictionaries"].as_array().into_iter().flatten() {
        of(dictionary, "dictionaries[].", &["format", "path"]);
    }
    out
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
