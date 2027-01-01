//! Removes the copies which the move of `~/.kakiume` made of the files before it (`app/local/before-move-*/`), at a
//! start after the one which moved. The conditions which hold for every file are `app_paths::old`'s.
//!
//! A copy stays while the folder has nothing that stands in for it: it may be the only one left.

use super::{Places, ID, SETTINGS, WORDS};
use crate::config::parse_jsonc;
use app_paths::old::{self, Earlier, Item, Refused, Removed};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

const COPY: &str = "before-move-";
/// Where the move into the layout puts Kakiume's own files, and under it those which are read no more.
const APP_FOLDER: &str = "app";

/// Whether the move was recorded before this run. Asked before the run's own move.
pub fn earlier_move() -> Option<Earlier> {
    let app = Places::from_env().ok()?.app?;
    Some(Earlier::read(&app, ID))
}

/// For a start of the tool. Returns a line for the log when there is something to tell.
pub fn remove_copies(earlier: Option<Earlier>) -> Option<String> {
    let places = Places::from_env().ok()?;
    match places.remove_copies(earlier?, &old::process_env) {
        Ok(done) if done.removed == 0 && done.failed.is_empty() => None,
        Ok(done) => Some(format!("old copies: removed {}, failed {}", done.removed, done.failed.len())),
        Err(Refused::Replaced | Refused::NotMoved) => None,
        Err(why) => Some(format!("old copies: not removed ({why:?})")),
    }
}

impl Places {
    pub(super) fn remove_copies(
        &self,
        earlier: Earlier,
        env: &dyn Fn(&str) -> Option<OsString>,
    ) -> Result<Removed, Refused> {
        let Some(app) = &self.app else {
            return Ok(Removed::default());
        };
        let mut items = Vec::new();
        // Either layout's `local/` may hold them
        for local in crate::layout::places(app.root(), "local") {
            for entry in fs::read_dir(&local).into_iter().flatten().flatten() {
                let copy = entry.path();
                let ours = entry.file_name().to_string_lossy().starts_with(COPY);
                // A link is the user's own
                if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    self.list(app.root(), &local, &copy, &copy, &mut items);
                }
            }
        }
        if items.is_empty() {
            return Ok(Removed::default());
        }
        let places = old::Places {
            app,
            earlier,
            home: &self.home,
            overrides: &[],
            env,
        };
        old::remove(&places, &items)
    }

    /// The files of `folder`, and then the folder, which goes once it is empty. Nothing behind a link.
    fn list(&self, root: &Path, local: &Path, copy: &Path, folder: &Path, items: &mut Vec<Item>) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => self.list(root, local, copy, &path, items),
                Ok(kind) if kind.is_file() => {
                    let ready = path.strip_prefix(copy).is_ok_and(|name| stands_in(root, name, &path));
                    items.push(Item::file(local, path, ready));
                }
                _ => {}
            }
        }
        items.push(Item::empty_folder(local, folder));
    }
}

/// Whether the folder has a file which stands in for the copy of `name`, in any place the move or the move into the
/// layout puts it: the same content, or one which can be read and was not emptied.
fn stands_in(root: &Path, name: &Path, copy: &Path) -> bool {
    let places: [PathBuf; 4] = [
        root.join(name),
        root.join("user").join(name),
        root.join(APP_FOLDER).join(name),
        root.join(APP_FOLDER).join("old").join(name),
    ];
    // Only the first place which has the file is the one read
    let Some(file) = places.into_iter().find(|path| path.is_file()) else {
        return false;
    };
    let Ok(bytes) = fs::read(&file) else {
        return false;
    };
    if fs::read(copy).is_ok_and(|copy| copy == bytes) {
        return true;
    }
    if name == Path::new(SETTINGS) {
        return parse_jsonc(&bytes, SETTINGS).is_ok();
    }
    if name == Path::new(WORDS) {
        return crate::userdict::is_complete(&file);
    }
    !bytes.is_empty()
}
