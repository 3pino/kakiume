//! Moving `~/.kakiume` to `~/.3pino-works/kakiume` (`kakiume_core::data_dir`): the tool is the program that does it,
//! at its start, before `--reload-ime` and for `--migrate` (the installers). Nothing is shown: while the move cannot
//! be made, the old folder stays in use. At the same times, the bundled tables in the folder are brought up to date,
//! and its files move into `user/` and `app/` (`kakiume_core::layout_move`), also after a reload.
use kakiume_core::data_dir::{self, Outcome};

/// `--migrate`: the exit code when the folder stays where it is.
const EXIT_KEPT: i32 = 3;

/// Moves the files into `user/` and `app/`, once nothing runs that would not find them there.
pub fn move_layout() {
    match kakiume_core::layout_move::move_into_layout(crate::ime::old_version_running) {
        Ok(moved) if moved == Default::default() => {}
        Ok(moved) => kakiume_core::diag::info(&format!(
            "layout: {} moved, {} kept where they are",
            moved.moved, moved.left
        )),
        Err(why) => kakiume_core::diag::warn(&format!("layout: not moved: {why}")),
    }
    // Pinohub Sync waits for this: the files are where it looks for them (checked there), and no older Kakiume reads
    // them.
    if !crate::ime::old_version_running() {
        data_dir::record_sync();
    }
}

pub fn migrate() -> Outcome {
    let outcome = data_dir::migrate();
    // This log takes no paths and no error messages (kakiume_core::diag)
    match &outcome {
        Outcome::Nothing => {}
        Outcome::Moved => kakiume_core::diag::info("data folder: moved"),
        Outcome::Kept(why) => kakiume_core::diag::warn(&format!("data folder: not moved: {why}")),
    }
    move_layout();
    if let Ok(folder) = data_dir::data_dir() {
        if let Err(error) = kakiume_core::update_bundled_tables(&folder.join("settings.jsonc")) {
            kakiume_core::diag::warn(&format!("bundled tables: not updated ({:?})", error.kind()));
        }
    }
    outcome
}

/// A start of the tool's window: the move, and then the removal of the copies which an earlier run's move made.
pub fn migrate_at_start() {
    let earlier = data_dir::earlier_move();
    migrate();
    if let Some(line) = data_dir::remove_copies(earlier) {
        kakiume_core::diag::info(&line);
    }
}

/// `kakiume-tool --migrate`: only the move.
pub fn from_command_line() -> i32 {
    match migrate() {
        Outcome::Nothing | Outcome::Moved => 0,
        Outcome::Kept(_) => EXIT_KEPT,
    }
}
