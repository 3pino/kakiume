//! Where the files of the settings folder are. Up to 0.11 they are all at its top. The layout that follows keeps the
//! user's in `user/` and Kakiume's own in `app/`. Both are read and written: a file is looked for in both places,
//! again at each use where a process goes on running, so that it can be moved at any time.

use crate::data_dir::physical;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

const USER: &str = "user";
const APP: &str = "app";
/// What Kakiume keeps for itself, by its name at the top of the folder.
const OWN: [&str; 6] = ["dictionaries", "models", "learning.tsv", "mode_learning.tsv", "local", "logs"];
/// What is the user's under a name Kakiume gives it.
const NAMED: [&str; 3] = ["user_dictionary.tsv", "special-characters", "custom-dictionaries"];
/// The base dictionary, which earlier versions put at the top of the folder.
const MOZC: &str = "mozc.kdict";

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn top(name: &Path) -> &str {
    name.components()
        .next()
        .and_then(|part| part.as_os_str().to_str())
        .unwrap_or_default()
}

fn sub_of(name: &Path) -> &'static str {
    if OWN.contains(&top(name)) {
        APP
    } else {
        USER
    }
}

fn place(folder: &Path, sub: &str, name: &Path) -> PathBuf {
    let new = folder.join(sub).join(name);
    let old = folder.join(name);
    if exists(&new) {
        return new;
    }
    if exists(&old) {
        return old;
    }
    // Not there yet: it goes where its folder is.
    if let Some(parent) = name.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        if folder.join(sub).join(parent).is_dir() {
            return new;
        }
        if folder.join(parent).is_dir() {
            return old;
        }
    }
    if folder.join(sub).is_dir() {
        new
    } else {
        old
    }
}

/// Where Kakiume's own `name` is (`learning.tsv`, `models`, `local/…`).
pub fn app_path(folder: &Path, name: impl AsRef<Path>) -> PathBuf {
    place(folder, APP, name.as_ref())
}

/// Where the user's `name` is (`symbols.tsv`, `special-characters/…`).
pub fn user_path(folder: &Path, name: impl AsRef<Path>) -> PathBuf {
    place(folder, USER, name.as_ref())
}

/// Both places of `name`, the one of the new layout first: for listing a folder, or for a marker that either may have.
pub fn places(folder: &Path, name: impl AsRef<Path>) -> [PathBuf; 2] {
    let name = name.as_ref();
    [folder.join(sub_of(name)).join(name), folder.join(name)]
}

/// How `settings.jsonc` names the file at `path`: from the folder, with `/`.
pub fn setting_name(path: &Path, folder: &Path) -> String {
    match path.strip_prefix(folder) {
        Ok(name) => name
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => path.display().to_string(),
    }
}

/// What the new layout calls the file that is `name` at the top of the folder.
fn new_name(name: &Path) -> PathBuf {
    if name == Path::new(MOZC) {
        return Path::new(APP).join("dictionaries").join(MOZC);
    }
    let dictionary = name.parent() == Some(Path::new("")) && name.extension() == Some(OsStr::new("kdict"));
    if dictionary {
        return Path::new(USER).join("custom-dictionaries").join(name);
    }
    Path::new(sub_of(name)).join(name)
}

/// What the earlier layout calls `name`, which starts with `user` or `app`.
fn old_names(name: &Path) -> Vec<PathBuf> {
    let rest: PathBuf = name.components().skip(1).collect();
    let mut names = vec![rest.clone()];
    if name == new_name(Path::new(MOZC)) {
        names.push(MOZC.into());
    } else if rest.parent() == Some(Path::new("custom-dictionaries")) && rest.extension() == Some(OsStr::new("kdict")) {
        names.extend(rest.file_name().map(PathBuf::from));
    }
    names
}

/// `path` from the top of `folder`, however it gets there (`~/.kakiume` is a link to the folder).
fn inside(path: &Path, folder: &Path) -> Option<PathBuf> {
    let name = match path.strip_prefix(folder) {
        Ok(name) => name.to_owned(),
        Err(_) => physical(path).strip_prefix(physical(folder)).ok()?.to_owned(),
    };
    let plain = name.components().all(|part| matches!(part, Component::Normal(_)));
    (plain && !name.as_os_str().is_empty()).then_some(name)
}

/// Where the file at `path` is now: `path` itself, or where it is in `folder` in the other layout.
pub fn current(path: &Path, folder: &Path) -> PathBuf {
    let Some(name) = inside(path, folder) else {
        return path.to_owned();
    };
    let found = match top(&name) {
        APP | USER => (!exists(path))
            .then(|| old_names(&name).into_iter().map(|old| folder.join(old)).find(|old| exists(old)))
            .flatten(),
        // What Kakiume names is taken from the new place first ...
        first if OWN.contains(&first) || NAMED.contains(&first) => {
            Some(place(folder, sub_of(&name), &name)).filter(|found| *found != folder.join(&name))
        }
        // ... and what only the settings name, where they name it.
        _ => (!exists(path))
            .then(|| folder.join(new_name(&name)))
            .filter(|new| exists(new)),
    };
    found.unwrap_or_else(|| path.to_owned())
}

/// Where the model at `path` is now. A process loads it long after the settings were read, and it is the one of a
/// `models` folder or left alone.
pub(crate) fn current_model(path: &Path) -> PathBuf {
    match path.parent().filter(|parent| parent.ends_with("models")).and_then(Path::parent) {
        Some(folder) => current(path, folder),
        None => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl Folder {
        fn new(name: &str, files: &[&str]) -> Self {
            let folder = std::env::temp_dir().join(format!("kakiume-layout-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            let folder = Self(folder);
            for file in files {
                folder.write(file);
            }
            folder
        }

        fn write(&self, name: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }

        // What the settings naming `name` get.
        fn named(&self, name: &str) -> String {
            setting_name(&current(&self.0.join(name), &self.0), &self.0)
        }
    }

    #[test]
    fn a_name_of_the_old_layout_finds_the_file_that_has_moved() {
        let folder = Folder::new(
            "moved",
            &[
                "user/romaji.tsv",
                "user/lists/mine.tsv",
                "app/dictionaries/mozc.kdict",
                "app/dictionaries/ut.kdict",
                "app/models/z.gguf",
                "user/custom-dictionaries/own.kdict",
            ],
        );
        for (written, found) in [
            ("romaji.tsv", "user/romaji.tsv"),
            ("./romaji.tsv", "user/romaji.tsv"),
            ("lists/mine.tsv", "user/lists/mine.tsv"),
            ("mozc.kdict", "app/dictionaries/mozc.kdict"),
            ("dictionaries/mozc.kdict", "app/dictionaries/mozc.kdict"),
            ("dictionaries/ut.kdict", "app/dictionaries/ut.kdict"),
            ("models/z.gguf", "app/models/z.gguf"),
            ("own.kdict", "user/custom-dictionaries/own.kdict"),
            ("learning.tsv", "app/learning.tsv"),
            ("user_dictionary.tsv", "user/user_dictionary.tsv"),
        ] {
            assert_eq!(folder.named(written), found, "{written}");
        }
        // A file that is nowhere and that only the settings name stays as written.
        assert_eq!(folder.named("none.tsv"), "none.tsv");
        assert_eq!(current_model(&folder.0.join("models/z.gguf")), folder.0.join("app/models/z.gguf"));
    }

    #[test]
    fn a_name_of_the_new_layout_finds_the_file_that_has_not_moved() {
        let folder = Folder::new("unmoved", &["romaji.tsv", "mozc.kdict", "own.kdict", "dictionaries/ut.kdict"]);
        for (written, found) in [
            ("user/romaji.tsv", "romaji.tsv"),
            ("app/dictionaries/mozc.kdict", "mozc.kdict"),
            ("user/custom-dictionaries/own.kdict", "own.kdict"),
            ("app/dictionaries/ut.kdict", "dictionaries/ut.kdict"),
            ("romaji.tsv", "romaji.tsv"),
            ("mozc.kdict", "mozc.kdict"),
            ("learning.tsv", "learning.tsv"),
        ] {
            assert_eq!(folder.named(written), found, "{written}");
        }
    }

    #[test]
    fn with_a_file_in_both_places_kakiume_takes_the_new_one_and_the_settings_what_they_name() {
        let folder = Folder::new(
            "both",
            &["romaji.tsv", "user/romaji.tsv", "learning.tsv", "app/learning.tsv"],
        );
        assert_eq!(folder.named("romaji.tsv"), "romaji.tsv");
        assert_eq!(folder.named("learning.tsv"), "app/learning.tsv");
    }

    #[test]
    fn a_new_file_goes_where_its_folder_is() {
        let folder = Folder::new("old", &["romaji.tsv", "special-characters/a.tsv"]);
        let name = |path: PathBuf| setting_name(&path, &folder.0);
        assert_eq!(name(app_path(&folder.0, "learning.tsv")), "learning.tsv");
        assert_eq!(name(user_path(&folder.0, "symbols.tsv")), "symbols.tsv");
        fs::create_dir_all(folder.0.join("user")).unwrap();
        fs::create_dir_all(folder.0.join("app")).unwrap();
        assert_eq!(name(app_path(&folder.0, "learning.tsv")), "app/learning.tsv");
        assert_eq!(name(app_path(&folder.0, "local/x")), "app/local/x");
        assert_eq!(name(user_path(&folder.0, "symbols.tsv")), "user/symbols.tsv");
        // A folder that has not moved yet keeps getting its files.
        assert_eq!(name(user_path(&folder.0, "special-characters/b.tsv")), "special-characters/b.tsv");
    }

    #[test]
    fn what_is_outside_the_folder_stays() {
        let folder = Folder::new("outside", &["user/x.tsv"]);
        for path in [folder.0.join("../x.tsv"), std::env::temp_dir().join("kakiume-none/x.tsv")] {
            assert_eq!(current(&path, &folder.0), path);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_path_through_a_link_to_the_folder_is_followed() {
        let folder = Folder::new("linked", &["user/romaji.tsv"]);
        let link = folder.0.with_extension("link");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&folder.0, &link).unwrap();
        let found = current(&link.join("romaji.tsv"), &folder.0);
        fs::remove_file(&link).unwrap();
        assert_eq!(found, folder.0.join("user/romaji.tsv"));
    }
}
