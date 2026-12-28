//! The key script (`keyevent.lua`) that `settings.jsonc` names: what keeps the input method from
//! loading it, checked with the same Lua (kakiume_core). The tool has no editor for it.
use crate::commands::{open_text_file, Files};
use serde::Serialize;
use std::path::Path;
use tauri::State;

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct KeyScript {
    /// The file name, for the messages.
    name: String,
    path: String,
    error: Option<Problem>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Problem {
    /// `syntax`, `load` (it is Lua, but loading it failed) or `missing` (no such file).
    kind: &'static str,
    line: Option<u32>,
    /// That line of the file.
    source: Option<String>,
    message: String,
}

fn check(settings: &Path) -> Option<KeyScript> {
    // A settings.jsonc that cannot be read is reported as such, not here.
    let found = kakiume_core::check_key_script(settings).ok()??;
    let error = found.error.map(|error| {
        let text = std::fs::read(&found.path);
        let source = error.line.zip(text.as_ref().ok()).and_then(|(line, text)| {
            let index = usize::try_from(line).ok()?.checked_sub(1)?;
            let line = String::from_utf8_lossy(text).lines().nth(index)?.trim().to_owned();
            Some(line).filter(|line| !line.is_empty())
        });
        Problem {
            kind: if !found.path.is_file() {
                "missing"
            } else if error.syntax {
                "syntax"
            } else {
                "load"
            },
            line: error.line,
            source,
            message: error.message,
        }
    });
    Some(KeyScript {
        name: found
            .path
            .file_name()
            .unwrap_or(found.path.as_os_str())
            .to_string_lossy()
            .into_owned(),
        path: found.path.display().to_string(),
        error,
    })
}

/// `None` when the settings name no script (the bundled one is used).
#[tauri::command]
pub fn keyevent_check(files: State<Files>) -> Option<KeyScript> {
    check(files.settings_path.as_deref()?)
}

/// Opens the script with the desktop's default program.
#[tauri::command]
pub fn keyevent_open(files: State<Files>) -> Result<(), String> {
    let found = files
        .settings_path
        .as_deref()
        .and_then(check)
        .ok_or("settings.jsonc に \"keyevent\" の指定がありません。")?;
    open_text_file(Path::new(&found.path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_script_is_checked_with_the_line_as_written() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-keyevent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.jsonc");
        std::fs::write(&settings, "{}").unwrap();
        assert_eq!(check(&settings), None);
        std::fs::write(&settings, "{\"keyevent\": \"keys.lua\"}").unwrap();
        assert_eq!(check(&settings).unwrap().error.unwrap().kind, "missing");
        let script = dir.join("keys.lua");
        std::fs::write(&script, "function keyevent()\n  if key == 'A' default() end\nend\n").unwrap();
        let found = check(&settings).unwrap();
        assert_eq!(found.name, "keys.lua");
        let error = found.error.unwrap();
        assert_eq!((error.kind, error.line), ("syntax", Some(2)));
        assert_eq!(error.source.as_deref(), Some("if key == 'A' default() end"));
        std::fs::write(&script, "function keyevent() end\ntrigger = 'pres'\n").unwrap();
        let error = check(&settings).unwrap().error.unwrap();
        assert_eq!((error.kind, error.line), ("load", Some(2)));
        assert_eq!(error.source.as_deref(), Some("trigger = 'pres'"));
        std::fs::write(&script, "function keyevent() default() end\n").unwrap();
        assert_eq!(check(&settings).unwrap().error, None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
