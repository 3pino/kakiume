//! The settings of the IME are read again when their files change, for the input which starts next: what is saved
//! here, arrives from another device (Pinohub Sync) or is edited by hand takes effect without restarting the IME or
//! the applications it types into. Nothing watches the files or counts time: they are looked at when an input starts.
//! Other dictionaries are loaded beside the ones in use and take their place once ready (`Settings::keep_loaded`).

use crate::config::{self, LazyDictionary, Settings};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Files as they were: the path, then its length and time, or `None` when it was not there.
pub(crate) type Stamp = Vec<(PathBuf, Option<(u64, Option<SystemTime>)>)>;

/// The folders of the settings folder whose files the settings name, in both layouts.
const FOLDERS: [&str; 8] = [
    "",
    "user",
    "user/special-characters",
    "user/custom-dictionaries",
    "app/dictionaries",
    "dictionaries",
    "special-characters",
    "custom-dictionaries",
];
/// Files there which are read while the IME runs anyway.
const FOLLOWED: [&str; 3] = ["learning.tsv", "mode_learning.tsv", "user_dictionary.tsv"];

/// How often other settings took the place of those read before: the adapters then let the contexts in which
/// nothing is typed follow too, so that none of them keeps a dictionary or a model which was replaced.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

pub(crate) fn add_stamp(stamp: &mut Stamp, path: &Path) {
    let seen = fs::metadata(path)
        .ok()
        .map(|meta| (meta.len(), meta.modified().ok()));
    stamp.push((path.to_owned(), seen));
}

struct Read {
    /// The files of the settings folder.
    folder: Stamp,
    /// The files the settings name, wherever they are.
    named: Stamp,
    settings: Result<Arc<Settings>, String>,
    /// Other dictionaries, being loaded to take the place of the ones in use.
    next: Option<Arc<LazyDictionary>>,
}

impl Read {
    fn current(&self, folder: &Stamp) -> bool {
        let mut named = Stamp::new();
        for (path, _) in &self.named {
            add_stamp(&mut named, path);
        }
        self.folder == *folder
            && self.named == named
            && !self.next.as_ref().is_some_and(|next| next.ready())
    }
}

pub(crate) struct Reloading {
    path: PathBuf,
    read: Mutex<Option<Read>>,
}

impl Reloading {
    /// `path`: `settings.jsonc`. Nothing is read until [`Reloading::settings`].
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            read: Mutex::new(None),
        }
    }

    /// The settings as the files say now. Files which cannot be read (being written, or one they name still on its
    /// way) leave the settings as they were, until the files change again.
    pub(crate) fn settings(&self) -> Result<Arc<Settings>, String> {
        let folder = stamp(&self.path);
        let mut read = self.read.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(read) = read.as_ref().filter(|read| read.current(&folder)) {
            return read.settings.clone();
        }
        let (before, mut next) = match read.take() {
            Some(read) => (Some(read.settings), read.next),
            None => (None, None),
        };
        // Each is stamped before it is read, so that a change while reading is seen at the next look.
        let mut named = Stamp::new();
        let settings = match (config::load_naming(&self.path, &mut named), before) {
            (Ok(mut new), before) => {
                if let Some(Ok(old)) = &before {
                    new.keep_loaded(old, &mut next);
                }
                if before.is_some() {
                    crate::neural::follow_model(&new);
                    GENERATION.fetch_add(1, Ordering::AcqRel);
                }
                log_loaded(&new, before.is_some());
                Ok(Arc::new(new))
            }
            (Err(_), Some(Ok(old))) => {
                crate::diag::warn("settings_reload_failed");
                next = None;
                Ok(old)
            }
            (Err(error), _) => {
                crate::diag::error("settings_load_failed");
                Err(error)
            }
        };
        *read = Some(Read {
            folder,
            named,
            settings: settings.clone(),
            next,
        });
        settings
    }
}

fn log_loaded(settings: &Settings, again: bool) {
    crate::diag::info(&format!(
        "settings_loaded again={again} policy={} trigger={} bindings={} backend={:?}",
        if settings.modifiers_pass {
            "pass"
        } else {
            "hold"
        },
        if settings.trigger_on_press {
            "press"
        } else {
            "release"
        },
        settings.bindings.len(),
        settings.conversion.backend,
    ));
}

fn stamp(settings: &Path) -> Stamp {
    let mut stamp = Stamp::new();
    let mut add = |path: PathBuf| {
        // through a link, as the settings are read
        if let Ok(meta) = fs::metadata(&path) {
            if meta.is_file() {
                stamp.push((path, Some((meta.len(), meta.modified().ok()))));
            }
        }
    };
    add(settings.to_owned());
    let base = settings.parent().unwrap_or_else(|| Path::new("."));
    for folder in FOLDERS {
        let Ok(entries) = fs::read_dir(base.join(folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let named = path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| ["tsv", "lua", "kdict"].contains(&ext));
            if named
                && !name.to_str().is_some_and(|name| {
                    name.starts_with('.') || FOLLOWED.contains(&name)
                })
            {
                add(path);
            }
        }
    }
    stamp.sort();
    stamp
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod tests;
