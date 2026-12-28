//! Moving `~/.kakiume` to `~/.3pino-works/kakiume` (`kakiume_core::data_dir`): the tool is the program that does it,
//! at its start, before `--reload-ime` and for `--migrate` (the installers). Nothing is shown: while the move cannot
//! be made, the old folder stays in use. At the same times, the bundled tables in the folder are brought up to date.
use kakiume_core::data_dir::{self, Outcome};

/// `--migrate`: the exit code when the folder stays where it is.
const EXIT_KEPT: i32 = 3;

pub fn migrate() -> Outcome {
    let outcome = data_dir::migrate();
    // This log takes no paths and no error messages (kakiume_core::diag)
    match &outcome {
        Outcome::Nothing => {}
        Outcome::Moved => kakiume_core::diag::info("data folder: moved"),
        Outcome::Kept(why) => kakiume_core::diag::warn(&format!("data folder: not moved: {why}")),
    }
    if let Ok(folder) = data_dir::data_dir() {
        if let Err(error) = kakiume_core::update_bundled_tables(&folder.join("settings.jsonc")) {
            kakiume_core::diag::warn(&format!("bundled tables: not updated ({:?})", error.kind()));
        }
    }
    outcome
}

/// `kakiume-tool --migrate`: only the move.
pub fn from_command_line() -> i32 {
    match migrate() {
        Outcome::Nothing | Outcome::Moved => 0,
        Outcome::Kept(_) => EXIT_KEPT,
    }
}
