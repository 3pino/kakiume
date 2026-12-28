//! The tables Kakiume ships, brought up to date in the user's settings folder. Up to 0.11.17 the symbols of
//! mathematics were a table of their own (`math`). They are part of `greek_math` now, and `math` is its old name unless
//! the user has a mode of that name. An unchanged `math.tsv` stays where it is: a version that was running during the
//! update, or one gone back to, still reads it.
use crate::config;
use crate::layout;
use crate::modes::{default_mode_tables, modes_config, parse_mode_table, ModesConfig, MODE_TABLE_DIR};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) const GREEK_MATH: &str = "greek_math";
pub(crate) const MATH: &str = "math";
// The tables as shipped up to 0.11.17, to tell a file the user has not changed from their own.
const OLD_GREEK_MATH: &str = include_str!("old_tables/greek_math.tsv");
const OLD_MATH: &str = include_str!("old_tables/math.tsv");
/// In `local/` once `greek_math` has had every row of the old `math` table.
const MERGED: &str = "math-in-greek_math";

fn table(folder: &Path, name: &str) -> PathBuf {
    layout::user_path(folder, format!("{MODE_TABLE_DIR}/{name}.tsv"))
}

fn merged(folder: &Path) -> bool {
    layout::places(folder, Path::new("local").join(MERGED))
        .iter()
        .any(|mark| mark.is_file())
}

// Line ends and a byte order mark aside: an editor changes them without the user meaning to.
fn unchanged(path: &Path, shipped: &str) -> bool {
    fn lines(text: &str) -> std::str::Lines<'_> {
        text.trim_start_matches('\u{feff}').trim_end().lines()
    }
    fs::read_to_string(path).is_ok_and(|text| lines(&text).eq(lines(shipped)))
}

/// Whether `math` is now a name of `greek_math`: the user has no mode of their own called `math`.
pub fn math_is_greek_math(folder: &Path, config: &ModesConfig) -> bool {
    if config.modes.get(MATH).is_some_and(|mode| mode.files.is_some()) {
        return false;
    }
    let math = table(folder, MATH);
    match fs::metadata(&math) {
        Ok(_) => merged(folder) && unchanged(&math, OLD_MATH),
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

// A new file takes the place of the old one, so that a reader sees one or the other.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&temporary, text)?;
    if let Ok(metadata) = fs::metadata(path) {
        fs::set_permissions(&temporary, metadata.permissions())?;
    }
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// Brings the shipped tables beside `settings_path` up to date, so that an update is all it takes. The tool calls it at
/// its start and after saving the modes. A table the user has changed, or has made a link, stays as it is.
pub fn update_bundled_tables(settings_path: &Path) -> io::Result<()> {
    let folder = settings_path.parent().unwrap_or(Path::new("."));
    // Once only: an old table the user puts back later stays.
    if merged(folder) {
        return Ok(());
    }
    let config = if settings_path.exists() {
        match config::settings_value(settings_path).and_then(|value| modes_config(&value)) {
            Ok(config) => config,
            // Which files `greek_math` uses is unknown.
            Err(_) => return Ok(()),
        }
    } else {
        ModesConfig::default()
    };
    let files = config.modes.get(GREEK_MATH).and_then(|mode| mode.files.as_ref());
    let own = table(folder, GREEK_MATH);
    let shipped = default_mode_tables()[0].1;
    match fs::symlink_metadata(&own) {
        Ok(metadata) if metadata.is_file() => {
            if unchanged(&own, OLD_GREEK_MATH) {
                replace(&own, shipped)?;
            }
        }
        // Only the old `math` table was added.
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && files.is_none()
                && unchanged(&table(folder, MATH), OLD_MATH) =>
        {
            replace(&own, shipped)?;
        }
        _ => {}
    }
    let files: Vec<PathBuf> = match files {
        Some(files) => files.iter().filter_map(|file| config::resolve(file, folder).ok()).collect(),
        None => vec![own],
    };
    let rows: HashSet<(String, String)> = files
        .iter()
        .filter_map(|file| fs::read_to_string(file).ok())
        .flat_map(|text| parse_mode_table(&text).0)
        .collect();
    if parse_mode_table(OLD_MATH).0.iter().all(|row| rows.contains(row)) {
        let local = layout::app_path(folder, "local");
        fs::create_dir_all(&local)?;
        fs::write(local.join(MERGED), "")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("kakiume-tables-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join(MODE_TABLE_DIR)).unwrap();
            Self(dir)
        }
        fn put(&self, name: &str, text: &str) {
            fs::write(table(&self.0, name), text).unwrap();
        }
        fn get(&self, name: &str) -> Option<String> {
            fs::read_to_string(table(&self.0, name)).ok()
        }
        fn settings(&self, text: &str) {
            fs::write(self.0.join("settings.jsonc"), text).unwrap();
        }
        fn update(&self) {
            update_bundled_tables(&self.0.join("settings.jsonc")).unwrap();
        }
        fn merged(&self) -> bool {
            let settings = self.0.join("settings.jsonc");
            let config = config::settings_value(&settings)
                .and_then(|value| modes_config(&value))
                .unwrap_or_default();
            math_is_greek_math(&self.0, &config)
        }
    }

    fn shipped() -> &'static str {
        default_mode_tables()[0].1
    }

    #[test]
    fn the_shipped_table_is_the_two_old_ones() {
        assert_eq!(default_mode_tables().len(), 1);
        let old = [OLD_GREEK_MATH, OLD_MATH].map(|text| parse_mode_table(text).0).concat();
        assert_eq!(parse_mode_table(shipped()).0, old);
    }

    #[test]
    fn unchanged_tables_are_brought_up_to_date() {
        // Only greek_math, with the line ends of Windows.
        let folder = Folder::new("greek");
        folder.put(GREEK_MATH, &OLD_GREEK_MATH.lines().collect::<Vec<_>>().join("\r\n"));
        folder.update();
        assert_eq!(folder.get(GREEK_MATH).as_deref(), Some(shipped()));
        assert_eq!(folder.get(MATH), None);
        assert!(folder.merged());
        // An old table put back afterwards stays.
        folder.put(GREEK_MATH, OLD_GREEK_MATH);
        folder.update();
        assert_eq!(folder.get(GREEK_MATH).as_deref(), Some(OLD_GREEK_MATH));

        // Both: math.tsv stays on disk, for a version still running.
        let folder = Folder::new("both");
        folder.put(GREEK_MATH, OLD_GREEK_MATH);
        folder.put(MATH, OLD_MATH);
        assert!(!folder.merged(), "before the update, math is its own table");
        folder.update();
        assert_eq!(folder.get(GREEK_MATH).as_deref(), Some(shipped()));
        assert_eq!(folder.get(MATH).as_deref(), Some(OLD_MATH));
        assert!(folder.merged());

        // Only math.
        let folder = Folder::new("math");
        folder.put(MATH, OLD_MATH);
        folder.update();
        assert_eq!(folder.get(GREEK_MATH).as_deref(), Some(shipped()));
        assert!(folder.merged());

        // A new install.
        let folder = Folder::new("new");
        folder.update();
        assert_eq!(folder.get(GREEK_MATH), None);
        assert!(folder.merged());
        assert!(!folder.0.join("local").join(MERGED).exists());
    }

    #[test]
    fn changed_tables_stay() {
        let folder = Folder::new("changed-greek");
        let own = format!("{OLD_GREEK_MATH}heart\t♥\n");
        folder.put(GREEK_MATH, &own);
        folder.put(MATH, OLD_MATH);
        folder.update();
        assert_eq!(folder.get(GREEK_MATH), Some(own.clone()));
        assert!(!folder.merged(), "greek_math does not have the symbols of math");
        // Once they are added (the tool's button), math is the old name.
        folder.put(GREEK_MATH, &format!("{own}{OLD_MATH}"));
        folder.update();
        assert!(folder.merged());

        let folder = Folder::new("changed-math");
        let own = format!("{OLD_MATH}heart\t♥\n");
        folder.put(GREEK_MATH, OLD_GREEK_MATH);
        folder.put(MATH, &own);
        folder.update();
        assert_eq!(folder.get(GREEK_MATH).as_deref(), Some(shipped()));
        assert_eq!(folder.get(MATH), Some(own));
        assert!(!folder.merged());

        // A math mode with files of its own, as in the documentation.
        let folder = Folder::new("own-files");
        folder.settings(r#"{"modes": {"math": {"files": ["special-characters/math.tsv"]}}}"#);
        folder.put(GREEK_MATH, OLD_GREEK_MATH);
        folder.put(MATH, OLD_MATH);
        folder.update();
        assert!(!folder.merged());

        // Settings that cannot be read.
        let folder = Folder::new("broken");
        folder.settings("{");
        folder.put(GREEK_MATH, OLD_GREEK_MATH);
        folder.update();
        assert_eq!(folder.get(GREEK_MATH).as_deref(), Some(OLD_GREEK_MATH));
    }

    #[cfg(unix)]
    #[test]
    fn a_table_that_is_a_link_stays() {
        let folder = Folder::new("link");
        let target = folder.0.join("mine.tsv");
        fs::write(&target, OLD_GREEK_MATH).unwrap();
        std::os::unix::fs::symlink(&target, table(&folder.0, GREEK_MATH)).unwrap();
        folder.update();
        assert!(table(&folder.0, GREEK_MATH).is_symlink());
        assert_eq!(fs::read_to_string(target).unwrap(), OLD_GREEK_MATH);
    }
}
