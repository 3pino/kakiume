//! The settings of the IME are read again when their files change, for the input which starts next: what arrives
//! from another device (Pinohub Sync) or is edited by hand takes effect without restarting the IME. The dictionaries
//! which are loaded stay until then (`Settings::keep_loaded`).

use crate::config::{self, Settings};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// The files the settings are read from, as they were: path, length and time.
type Stamp = Vec<(PathBuf, u64, Option<SystemTime>)>;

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

struct Read {
    stamp: Stamp,
    settings: Result<Arc<Settings>, String>,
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
        let stamp = stamp(&self.path);
        let mut read = self.read.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(read) = read.as_ref().filter(|read| read.stamp == stamp) {
            return read.settings.clone();
        }
        let before = read.as_ref().map(|read| read.settings.clone());
        let settings = match (config::load_light(&self.path, true), before) {
            (Ok(mut new), before) => {
                if let Some(Ok(old)) = &before {
                    new.keep_loaded(old);
                }
                log_loaded(&new, before.is_some());
                Ok(Arc::new(new))
            }
            (Err(_), Some(Ok(old))) => {
                crate::diag::warn("settings_reload_failed");
                Ok(old)
            }
            (Err(error), _) => {
                crate::diag::error("settings_load_failed");
                Err(error)
            }
        };
        *read = Some(Read {
            stamp,
            settings: settings.clone(),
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
    let mut stamp: Stamp = Vec::new();
    let mut add = |path: PathBuf| {
        // through a link, as the settings are read
        if let Ok(meta) = fs::metadata(&path) {
            if meta.is_file() {
                stamp.push((path, meta.len(), meta.modified().ok()));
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
