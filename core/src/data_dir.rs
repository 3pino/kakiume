//! The folder Kakiume keeps its files in, and the move from `~/.kakiume` to `~/.3pino-works/kakiume`.
//!
//! The IME runs inside every application on Windows and inside fcitx5 on Linux, so an old version goes on reading and
//! writing `~/.kakiume` after an update. The move therefore copies nothing: every file gets a second name in the new
//! folder (a hard link), and `~/.kakiume` then becomes a link to that folder, so both paths always name one file.
//!
//! The IME only asks which folder to use ([`data_dir`]); the tool moves ([`migrate`]). Whatever a move cannot do
//! safely, it leaves as it is, and the next start tries again.

use crate::config::{check_settings, home, parse_jsonc, resolve};
use crate::layout;
use crate::userdict;
use app_paths::{AppPaths, WorksHome};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const APP: &str = "kakiume";
const LEGACY: &str = ".kakiume";
/// The link that is about to take the place of `~/.kakiume` ...
const STAGED: &str = ".kakiume.link";
/// ... and the old folder after it has, until everything in it is in the new one.
const ASIDE: &str = ".kakiume.moving";
/// A folder that was found where the link belongs, while the link takes its place again.
const RELINK: &str = ".kakiume.relink";
const SETTINGS: &str = "settings.jsonc";
/// In `local/migration-state.json` once `~/.kakiume` has moved.
const ID: &str = "data";
/// There too once the IME takes what Pinohub Sync brings (`record_sync`).
const SYNC_ID: &str = "sync";
/// Files that only grow: two of them are merged line by line.
const LEARNING: &str = "learning.tsv";
pub(crate) const JOURNALS: [&str; 2] = [LEARNING, "mode_learning.tsv"];
pub(crate) const WORDS: &str = "user_dictionary.tsv";
/// What a move notes while it runs: the files (not the folders) it has put into the new folder, and whose files win.
const LIST: &str = "migration-mirror.json";
/// What the hard links did to the change time of `settings.jsonc` (see [`change_time`]).
#[cfg(unix)]
const STAMP: &str = "moved.json";

/// Which folder Kakiume uses, and where the old one is.
#[derive(Clone, Debug)]
pub struct Places {
    home: PathBuf,
    /// `~/.3pino-works/kakiume`; `None` when `THREEPINO_WORKS_HOME` is not an absolute path.
    app: Option<AppPaths>,
    overridden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// `~/.kakiume` is now a link to the new folder.
    Moved,
    /// Everything stays where it is, for this reason (for the diagnostic log: it names no paths).
    Kept(String),
}

/// How a move runs. A test stops it between two steps, as a crash would, and makes Linux replace `~/.kakiume` in
/// two steps, as Windows does.
struct Run<'a> {
    stop: &'a mut dyn FnMut(&str) -> bool,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    swap: bool,
}

enum Stop {
    Kept(String),
    Crashed,
}

impl Run<'_> {
    fn at(&mut self, step: &str) -> Result<(), Stop> {
        if (self.stop)(step) {
            return Err(Stop::Crashed);
        }
        Ok(())
    }
}

fn kept(why: &str) -> Stop {
    Stop::Kept(why.to_owned())
}

/// For `map_err`: what failed, and the kind of the error (no paths).
fn failed(what: &'static str) -> impl Fn(io::Error) -> Stop {
    move |error| Stop::Kept(format!("{what} ({:?})", error.kind()))
}

/// The folder Kakiume keeps its files in: `~/.3pino-works/kakiume`, or `~/.kakiume` until that has moved.
pub fn data_dir() -> Result<PathBuf, String> {
    Ok(Places::from_env()?.folder())
}

/// Records that the Kakiume which runs on this computer takes what Pinohub Sync brings (learning joined line by line,
/// settings read again): Pinohub synchronises Kakiume's files from then on. Only once they are where it looks for
/// them, in `user/` and `app/` (`layout_move`): else what is here would be neither sent nor read. The IME records it
/// when it starts, and the tool after it has moved the files.
pub fn record_sync() {
    if let Ok(places) = Places::from_env() {
        if let Some(app) = places.app.as_ref().filter(|_| !places.overridden) {
            let _ = record_sync_in(app);
        }
    }
}

fn record_sync_in(app: &AppPaths) -> io::Result<()> {
    let done = app_paths::migrate::active_side(app, SYNC_ID)? == app_paths::migrate::ActiveSide::New;
    if !done && recorded(app)? && crate::layout_move::finished(app.root()) {
        record(app, SYNC_ID)?;
    }
    Ok(())
}

/// Moves `~/.kakiume` to the new folder if that is safe now.
pub fn migrate() -> Outcome {
    match Places::from_env() {
        Ok(places) => places.migrate(),
        Err(_) => Outcome::Kept("there is no home folder".into()),
    }
}

/// When the file was last written or put in place, not counting what a move did to it. A running fcitx5 that started
/// before this has old settings.
#[cfg(unix)]
pub fn change_time(path: &Path) -> Option<SystemTime> {
    let (mtime, ctime) = times(path)?;
    let ctime = Places::from_env()
        .ok()
        .and_then(|places| places.app)
        .and_then(|app| read_stamp(&app))
        .filter(|stamp| stamp.mtime == mtime && stamp.after == ctime)
        .map_or(ctime, |stamp| stamp.before);
    UNIX_EPOCH.checked_add(std::time::Duration::new(
        ctime.0.try_into().ok()?,
        ctime.1.try_into().ok()?,
    ))
}

impl Places {
    pub fn from_env() -> Result<Self, String> {
        let home = home()?;
        let other = std::env::var_os(app_paths::HOME_ENV);
        let overridden = other.is_some();
        let root = other.map_or_else(|| home.join(app_paths::ROOT_DIR_NAME), PathBuf::from);
        let app = WorksHome::from_root(root).ok().and_then(|works| works.app(APP).ok());
        Ok(Self { home, app, overridden })
    }

    fn legacy(&self) -> PathBuf {
        self.home.join(LEGACY)
    }

    /// The new folder, when it is the one in use.
    pub(crate) fn app_folder(&self) -> Option<PathBuf> {
        let root = self.app.as_ref()?.root();
        (self.folder() == root).then(|| root.to_owned())
    }

    /// The folder in use. It is the new one once `~/.kakiume` has moved, and for a new install.
    pub fn folder(&self) -> PathBuf {
        let legacy = self.legacy();
        let Some(app) = &self.app else {
            return legacy;
        };
        // A record that cannot be read counts as none: input must not stop.
        if matches!(recorded(app), Ok(true)) || links_to(&legacy, app.root()) {
            return app.root().to_owned();
        }
        if legacy.join(SETTINGS).try_exists().unwrap_or(true) {
            return legacy;
        }
        app.root().to_owned()
    }

    pub fn migrate(&self) -> Outcome {
        self.migrate_with(&mut Run {
            stop: &mut |_| false,
            swap: true,
        })
    }

    fn migrate_with(&self, run: &mut Run<'_>) -> Outcome {
        match self.try_migrate(run) {
            Ok(outcome) => outcome,
            Err(Stop::Kept(why)) => Outcome::Kept(why),
            Err(Stop::Crashed) => Outcome::Kept("interrupted".into()),
        }
    }

    fn try_migrate(&self, run: &mut Run<'_>) -> Result<Outcome, Stop> {
        let legacy = self.legacy();
        let staged = self.home.join(STAGED);
        let aside = self.home.join(ASIDE);
        let relink = self.home.join(RELINK);
        if [&legacy, &staged, &aside, &relink].into_iter().all(|path| !present(path)) {
            self.start_new();
            return Ok(Outcome::Nothing);
        }
        if self.overridden {
            return Err(kept("THREEPINO_WORKS_HOME is set"));
        }
        let app = self.app.as_ref().ok_or_else(|| kept("there is no new folder"))?;
        if is_folder(&legacy) && (overlaps(&legacy, app.root()) || same(&legacy, app.root())) {
            return Err(kept("the old and the new folder are inside one another"));
        }
        app_paths::fs::ensure_dir(&local_dir(app)).map_err(failed("cannot make the new folder"))?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(local_dir(app).join("migration.lock"))
            .map_err(failed("cannot make the lock"))?;
        // Freed when the file closes, also when the process dies
        lock.try_lock().map_err(|_| kept("another move is running"))?;
        let moved = recorded(app).map_err(|_| kept("the record of the move cannot be read"))?;

        // What an interrupted run left
        if is_folder(&staged) && !present(&aside) && links_to(&legacy, app.root()) {
            // Stopped right after the swap: it is the old folder.
            fs::rename(&staged, &aside).map_err(failed("cannot rename the old folder"))?;
        } else if is_link(&staged) {
            remove_link(&staged).map_err(failed("cannot remove the unused link"))?;
        } else if is_folder(&staged) {
            // A junction that was not finished is an empty folder.
            let _ = fs::remove_dir(&staged);
        }
        // `~/.kakiume` itself under another name: it gets there once everything is in the new folder. The list (or
        // the link) shows that a move made it.
        if is_folder(&aside) && (local_file(app, LIST).exists() || links_to(&legacy, app.root())) {
            return self.resume(app, run);
        }
        if is_link(&relink) {
            remove_link(&relink).map_err(failed("cannot remove the unused link"))?;
        } else if is_folder(&relink) {
            // Stopped while the link was taking the place of a folder
            self.put_away(app, run)?;
        }

        if !present(&legacy) {
            return Ok(Outcome::Nothing);
        }
        if is_link(&legacy) {
            if links_to(&legacy, app.root()) {
                if moved {
                    return Ok(Outcome::Nothing);
                }
                // Stopped before the record was written
                write_record(app).map_err(failed("cannot record the move"))?;
                return Ok(Outcome::Moved);
            }
            return if moved {
                Ok(Outcome::Nothing)
            } else {
                Err(kept("~/.kakiume is a link of its own"))
            };
        }
        if !is_folder(&legacy) {
            return Err(kept("~/.kakiume is not a folder"));
        }
        if moved {
            return self.replaced(app, run);
        }
        self.move_folder(app, run)
    }

    /// With nothing to move, the new folder is the one in use from now on: settings put into `~/.kakiume` later do
    /// not take its place.
    fn start_new(&self) {
        let Some(app) = self.app.as_ref().filter(|_| !self.overridden) else {
            return;
        };
        if matches!(recorded(app), Ok(false)) && app_paths::fs::ensure_dir(&local_dir(app)).is_ok() {
            // If it cannot be written, the next start tries again.
            let _ = write_record(app);
        }
    }

    /// Something (dotfiles, say) has put a folder where the link was. The new folder stays in use, and what was
    /// learned in this one joins it. A folder without settings has nothing an earlier version could start from: it
    /// goes into `local/` and the link comes back.
    fn replaced(&self, app: &AppPaths, run: &mut Run<'_>) -> Result<Outcome, Stop> {
        let legacy = self.legacy();
        if legacy.join(SETTINGS).try_exists().unwrap_or(true) {
            merge_journals(&legacy, app.root()).map_err(failed("cannot merge the history"))?;
            return Ok(Outcome::Nothing);
        }
        let relink = self.home.join(RELINK);
        let mut swapped = false;
        #[cfg(target_os = "linux")]
        if run.swap {
            link_folder(app.root(), &relink).map_err(failed("cannot make the link"))?;
            match exchange(&relink, &legacy) {
                Ok(()) => swapped = true,
                Err(error) => {
                    let _ = remove_link(&relink);
                    if !cannot_exchange(&error) {
                        return Err(failed("cannot replace ~/.kakiume")(error));
                    }
                }
            }
        }
        if !swapped {
            // Windows: it fails while a program has a file of the folder open.
            fs::rename(&legacy, &relink).map_err(failed("~/.kakiume is in use"))?;
            run.at("replaced folder moved")?;
            if let Err(error) = link_folder(app.root(), &legacy) {
                let _ = fs::rename(&relink, &legacy);
                return Err(failed("cannot make the link")(error));
            }
        }
        run.at("relinked")?;
        self.put_away(app, run)?;
        Ok(Outcome::Moved)
    }

    /// Merges the folder that was in the way of the link into the new one, and keeps it in `local/`.
    fn put_away(&self, app: &AppPaths, run: &mut Run<'_>) -> Result<(), Stop> {
        let legacy = self.legacy();
        let relink = self.home.join(RELINK);
        if !present(&legacy) {
            // Stopped between the rename and the link
            link_folder(app.root(), &legacy).map_err(failed("cannot make the link"))?;
        }
        merge_journals(&relink, app.root()).map_err(failed("cannot merge the history"))?;
        merge_words(&relink, app.root()).map_err(|_| kept("cannot merge the words"))?;
        run.at("replaced folder merged")?;
        let mut kept_at = local_dir(app).join(format!("replaced-{}", seconds()));
        if present(&kept_at) {
            kept_at = aside_name(&kept_at);
        }
        // On another file system it stays beside the link.
        fs::rename(&relink, &kept_at)
            .or_else(|_| fs::rename(&relink, aside_name(&legacy)))
            .map_err(failed("cannot set the folder aside"))
    }

    /// Finishes a move that stopped after the old folder was set aside.
    fn resume(&self, app: &AppPaths, run: &mut Run<'_>) -> Result<Outcome, Stop> {
        let legacy = self.legacy();
        if !present(&legacy) {
            // Stopped between the two renames
            link_folder(app.root(), &legacy).map_err(failed("cannot make the link"))?;
        }
        write_record(app).map_err(failed("cannot record the move"))?;
        let aside = self.home.join(ASIDE);
        // As the run that switched decided: the old folder may have lost its settings to the new one since.
        let wins = read_list(app).map_or_else(|| new_wins(&aside, app.root()), |note| note.new_wins);
        finish(app, &aside, wins, run)?;
        if is_folder(&legacy) {
            merge_journals(&legacy, app.root()).map_err(failed("cannot merge the history"))?;
        }
        Ok(Outcome::Moved)
    }

    fn move_folder(&self, app: &AppPaths, run: &mut Run<'_>) -> Result<Outcome, Stop> {
        let legacy = self.legacy();
        let new = app.root();
        let settings = legacy.join(SETTINGS);
        let has_settings = settings.try_exists().map_err(failed("cannot read the settings"))?;
        // Not while they are broken: the check below could not tell what they name.
        if has_settings && check_settings(&settings).is_err() {
            return Err(kept("the settings cannot be loaded"));
        }
        let new_wins = new_wins(&legacy, new);
        #[cfg(unix)]
        let before = stamp_times(app, &settings);

        let tree = scan(&legacy).map_err(failed("cannot read the old folder"))?;
        tidy_leftovers(app, &tree);
        write_list(app, &tree, new_wins).map_err(failed("cannot write the list of files"))?;
        run.at("listed")?;

        let mut made = Made::default();
        let switched = mirror(&legacy, new, &tree, new_wins, &mut made, run).and_then(|()| {
            run.at("mirrored")?;
            if !new_wins {
                verify_files(&legacy, new, &tree)?;
            }
            if has_settings {
                verify_settings(&legacy, new)?;
            }
            run.at("verified")?;
            let backup = back_up(&legacy, app, &tree)?;
            run.at("backed up")?;
            self.switch(new, run).inspect_err(|why| {
                if matches!(why, Stop::Kept(_)) {
                    // Our own copies; the next try makes new ones.
                    let _ = fs::remove_dir_all(&backup);
                }
            })
        });
        match switched {
            Ok(()) => {}
            Err(Stop::Crashed) => return Err(Stop::Crashed),
            Err(why) => {
                made.undo();
                let _ = fs::remove_file(local_file(app, LIST));
                #[cfg(unix)]
                keep_stamp(app, before, &settings);
                return Err(why);
            }
        }
        // Without it the link still says that the folder has moved; the next run writes it.
        write_record(app).map_err(failed("cannot record the move"))?;
        run.at("recorded")?;
        finish(app, &self.home.join(ASIDE), new_wins, run)?;
        #[cfg(unix)]
        keep_stamp(app, before, &new.join(SETTINGS));
        Ok(Outcome::Moved)
    }

    /// Puts a link to the new folder where `~/.kakiume` is, and the old folder aside.
    fn switch(&self, new: &Path, run: &mut Run<'_>) -> Result<(), Stop> {
        let legacy = self.legacy();
        let staged = self.home.join(STAGED);
        let aside = self.home.join(ASIDE);
        if present(&staged) || present(&aside) {
            return Err(kept("something of an earlier move is in the way"));
        }
        link_folder(new, &staged).map_err(failed("cannot make the link"))?;
        run.at("link made")?;
        #[cfg(target_os = "linux")]
        {
            if run.swap {
                match exchange(&staged, &legacy) {
                    Ok(()) => {
                        run.at("swapped")?;
                        // If this fails, the next run finds the old folder under this name.
                        let _ = fs::rename(&staged, &aside);
                        return Ok(());
                    }
                    // Not every file system can; rename twice instead.
                    Err(error) if cannot_exchange(&error) => {}
                    Err(error) => {
                        let _ = remove_link(&staged);
                        return Err(failed("cannot replace ~/.kakiume")(error));
                    }
                }
            }
        }
        // Windows: it fails while a program has a file of the folder open.
        if let Err(error) = fs::rename(&legacy, &aside) {
            let _ = remove_link(&staged);
            return Err(failed("~/.kakiume is in use")(error));
        }
        run.at("old folder set aside")?;
        if let Err(error) = fs::rename(&staged, &legacy) {
            if fs::rename(&aside, &legacy).is_err() {
                // As after a crash here: the new folder has every file, and the next run finishes. Taking the
                // new names back would leave the folder in use empty.
                return Err(Stop::Crashed);
            }
            let _ = remove_link(&staged);
            return Err(failed("cannot put the link in place")(error));
        }
        Ok(())
    }
}

/// A new install, then files put into `~/.kakiume`: the new folder is the one in use, so its files stay.
fn new_wins(old: &Path, new: &Path) -> bool {
    !old.join(SETTINGS).exists() && new.join(SETTINGS).exists()
}

pub(crate) fn present(path: &Path) -> bool {
    !matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// A folder itself, not a link to one.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// A symbolic link or, on Windows, also a junction.
pub(crate) fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Both paths lead to one file or folder.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    same_file::is_same_file(a, b).unwrap_or(false)
}

/// Removes the link, not what it leads to.
fn remove_link(path: &Path) -> io::Result<()> {
    // Windows removes a link to a folder as a folder.
    #[cfg(windows)]
    if fs::remove_dir(path).is_ok() {
        return Ok(());
    }
    fs::remove_file(path)
}

/// `path` with every link and `..` resolved as far as it exists.
pub(crate) fn physical(path: &Path) -> PathBuf {
    let parts: Vec<Component<'_>> = path.components().collect();
    for keep in (1..=parts.len()).rev() {
        let prefix: PathBuf = parts[..keep].iter().collect();
        if let Ok(real) = fs::canonicalize(prefix) {
            return parts[keep..].iter().fold(real, |path, part| path.join(part));
        }
    }
    path.to_owned()
}

/// Where a physical path of the old folder is in the new one.
fn after_move(path: &Path, legacy: &Path, new: &Path) -> PathBuf {
    match path.strip_prefix(physical(legacy)) {
        Ok(rest) => physical(new).join(rest),
        Err(_) => path.to_owned(),
    }
}

fn links_to(link: &Path, folder: &Path) -> bool {
    is_link(link)
        && match (fs::canonicalize(link), fs::canonicalize(folder)) {
            (Ok(a), Ok(b)) => a == b,
            // A program that may not follow the link still reads where it leads.
            _ => fs::read_link(link).is_ok_and(|target| {
                link.parent().is_some_and(|parent| parent.join(target) == folder)
            }),
        }
}

fn overlaps(a: &Path, b: &Path) -> bool {
    let (a, b) = (physical(a), physical(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// `local/` in the layout the folder has now (`layout`).
fn local_dir(app: &AppPaths) -> PathBuf {
    layout::app_path(app.root(), "local")
}

/// A file of `local/`: the one either layout has, or where a new one goes.
fn local_file(app: &AppPaths, name: &str) -> PathBuf {
    layout::places(app.root(), Path::new("local").join(name))
        .into_iter()
        .find(|path| present(path))
        .unwrap_or_else(|| local_dir(app).join(name))
}

pub(crate) fn recorded(app: &AppPaths) -> io::Result<bool> {
    let moved = |app: &AppPaths| -> io::Result<bool> {
        Ok(app_paths::migrate::active_side(app, ID)? == app_paths::migrate::ActiveSide::New)
    };
    // The `local/` of either layout may hold the record.
    Ok(moved(app)? || AppPaths::from_root(app.root().join("app")).map_or(Ok(false), |app| moved(&app))?)
}

pub(crate) fn write_record(app: &AppPaths) -> io::Result<()> {
    record(app, ID)
}

fn record(app: &AppPaths, id: &str) -> io::Result<()> {
    let path = local_file(app, "migration-state.json");
    let mut state = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(|state| state["migratedIds"].is_array())
        .unwrap_or_else(|| serde_json::json!({ "schemaVersion": 1, "migratedIds": [] }));
    if let Some(ids) = state["migratedIds"].as_array_mut() {
        if !ids.iter().any(|had| had == id) {
            ids.push(id.into());
        }
    }
    app_paths::fs::atomic_write(&path, state.to_string().as_bytes())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    File,
    Link,
}

/// Everything in `root` (links not followed), each folder before what is in it.
fn scan(root: &Path) -> io::Result<Vec<(PathBuf, Kind)>> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder))? {
            let entry = entry?;
            let relative = folder.join(entry.file_name());
            // The records of a move belong to the folder they are about.
            if (folder == Path::new("local") || folder == Path::new("app/local")) && is_record(&entry.file_name()) {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                found.push((relative, Kind::Link));
            } else if kind.is_dir() {
                found.push((relative.clone(), Kind::Folder));
                folders.push(relative);
            } else if kind.is_file() {
                found.push((relative, Kind::File));
            } else {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "not a file, folder or link"));
            }
        }
    }
    Ok(found)
}

fn is_record(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| name.starts_with("migration"))
}

fn of_kind(tree: &[(PathBuf, Kind)], kind: Kind) -> impl Iterator<Item = &PathBuf> {
    tree.iter().filter(move |entry| entry.1 == kind).map(|entry| &entry.0)
}

fn list_name(relative: &Path) -> String {
    relative.to_string_lossy().replace('\\', "/")
}

struct Note {
    new_wins: bool,
    files: Vec<String>,
}

fn write_list(app: &AppPaths, tree: &[(PathBuf, Kind)], new_wins: bool) -> io::Result<()> {
    let files: Vec<String> = tree
        .iter()
        .filter(|entry| entry.1 != Kind::Folder)
        .map(|entry| list_name(&entry.0))
        .collect();
    let note = serde_json::json!({ "newWins": new_wins, "files": files });
    app_paths::fs::atomic_write(&local_file(app, LIST), note.to_string().as_bytes())
}

fn read_list(app: &AppPaths) -> Option<Note> {
    let json: serde_json::Value = serde_json::from_slice(&fs::read(local_file(app, LIST)).ok()?).ok()?;
    let files = json["files"].as_array()?;
    Some(Note {
        new_wins: json["newWins"].as_bool()?,
        files: files.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect(),
    })
}

/// A run that stopped before it replaced `~/.kakiume` may have left files in the new folder that have since been
/// deleted or renamed in the old one. They are set aside, or they would come back.
fn tidy_leftovers(app: &AppPaths, tree: &[(PathBuf, Kind)]) {
    let Some(note) = read_list(app) else {
        return;
    };
    let now: HashSet<String> = tree.iter().map(|entry| list_name(&entry.0)).collect();
    for name in note.files.iter().filter(|name| !now.contains(*name)) {
        let path = app.root().join(name);
        if is_link(&path) {
            let _ = remove_link(&path);
        } else if path.is_file() {
            let _ = rename_aside(&path);
        }
    }
}

/// A free name next to `path` for a file that another one replaces.
pub(crate) fn aside_name(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(format!(".before-migration-{}", seconds()));
    let mut free = path.with_file_name(&name);
    for count in 2.. {
        if !present(&free) {
            break;
        }
        let mut next = name.clone();
        next.push(format!("-{count}"));
        free = path.with_file_name(next);
    }
    free
}

fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn rename_aside(path: &Path) -> io::Result<()> {
    fs::rename(path, aside_name(path))
}

/// Keeps `file` under a second name next to `path`.
fn keep_copy(file: &Path, path: &Path) -> io::Result<()> {
    fs::hard_link(file, aside_name(path))
}

pub(crate) fn same_content(a: &Path, b: &Path) -> bool {
    fn equal(a: &Path, b: &Path) -> io::Result<bool> {
        let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
        if a.metadata()?.len() != b.metadata()?.len() {
            return Ok(false);
        }
        let (mut left, mut right) = (vec![0; 1 << 16], vec![0; 1 << 16]);
        loop {
            let count = a.read(&mut left)?;
            if count == 0 {
                return Ok(true);
            }
            b.read_exact(&mut right[..count])?;
            if left[..count] != right[..count] {
                return Ok(false);
            }
        }
    }
    equal(a, b).unwrap_or(false)
}

fn is_journal(relative: &Path) -> bool {
    JOURNALS.iter().any(|name| relative == Path::new(name))
}

fn read_or_empty(path: &Path) -> io::Result<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Appends to `into` the lines of `from` that it does not have, in one write: processes that append to it at the
/// same time are not interleaved. In `learning.tsv`, a clear or a pause of the other file is left out: it would wipe
/// or stop what this one has.
pub(crate) fn merge_journal(into: &Path, from: &Path) -> io::Result<()> {
    let learning = into.file_name().is_some_and(|name| name == LEARNING);
    let source = read_or_empty(from)?;
    let have = read_or_empty(into)?;
    let mut known: HashSet<&[u8]> = have.split(|byte| *byte == b'\n').map(trim_return).collect();
    // A last line without its newline is still being written.
    let Some(end) = source.iter().rposition(|byte| *byte == b'\n') else {
        return Ok(());
    };
    let lines = || source[..end].split(|byte| *byte == b'\n').map(trim_return);
    let mut added = Vec::new();
    for line in lines() {
        let skipped = line.is_empty()
            || line.starts_with(b"#")
            || (learning && (line.starts_with(b"C\t") || line.starts_with(b"P\t")));
        if !skipped && known.insert(line) {
            added.extend_from_slice(line);
            added.push(b'\n');
        }
    }
    if added.is_empty() {
        return Ok(());
    }
    let mut data = Vec::new();
    if have.is_empty() {
        for line in lines().filter(|line| line.starts_with(b"#")) {
            data.extend_from_slice(line);
            data.push(b'\n');
        }
    } else if have.last() != Some(&b'\n') {
        data.push(b'\n');
    }
    data.extend(added);
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(into)?.write_all(&data)
}

fn trim_return(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Merges the histories of a folder that is not in use into the one that is.
fn merge_journals(from: &Path, into: &Path) -> io::Result<()> {
    for name in JOURNALS {
        let (from, into) = (layout::app_path(from, name), layout::app_path(into, name));
        if from.is_file() && !same(&from, &into) {
            merge_journal(&into, &from)?;
        }
    }
    Ok(())
}

/// Adds to the user dictionary of `into` the words that only the one of `from` has.
fn merge_words(from: &Path, into: &Path) -> Result<(), String> {
    merge_word_lists(&layout::user_path(into, WORDS), &layout::user_path(from, WORDS)).map(drop)
}

/// Adds to the word list `into` the words that only `from` has. `false`: nothing was added, as `into` cannot be
/// written again.
pub(crate) fn merge_word_lists(into: &Path, from: &Path) -> Result<bool, String> {
    if !from.is_file() || same(from, into) {
        return Ok(true);
    }
    let (mut words, damaged) = userdict::read(into)?;
    // Writing the list again would drop the lines it cannot read.
    if damaged > 0 {
        return Ok(false);
    }
    let known: HashSet<(String, String)> =
        words.iter().map(|word| (word.reading.clone(), word.surface.clone())).collect();
    let count = words.len();
    let (theirs, _) = userdict::read(from)?;
    words.extend(theirs.into_iter().filter(|word| !known.contains(&(word.reading.clone(), word.surface.clone()))));
    if words.len() != count {
        userdict::write(into, &words)?;
    }
    Ok(true)
}

/// What a run has added to the new folder, so that it can take it back.
#[derive(Default)]
struct Made {
    /// The old file and its new name.
    files: Vec<(PathBuf, PathBuf)>,
    links: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl Made {
    fn undo(&self) {
        for (old, new) in &self.files {
            // Only while it is a second name: never the last one of a file.
            if same(old, new) {
                let _ = fs::remove_file(new);
            }
        }
        for link in &self.links {
            if is_link(link) {
                let _ = remove_link(link);
            }
        }
        for folder in self.folders.iter().rev() {
            // Fails on a folder that is not empty
            let _ = fs::remove_dir(folder);
        }
    }
}

/// Makes the folder, or sets aside what is in its place. `true`: made now.
fn ensure_folder(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => return Ok(false),
        Ok(_) => rename_aside(path)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::create_dir(path)?;
    Ok(true)
}

fn keep_mode(from: &Path, to: &Path) {
    #[cfg(unix)]
    if let Ok(meta) = fs::metadata(from) {
        let _ = fs::set_permissions(to, meta.permissions());
    }
    #[cfg(not(unix))]
    let _ = (from, to);
}

/// Gives everything in the old folder a second name in the new one. The old folder stays as it is (but for the
/// lines a history of the new folder adds to its own).
fn mirror(
    legacy: &Path,
    new: &Path,
    tree: &[(PathBuf, Kind)],
    new_wins: bool,
    made: &mut Made,
    run: &mut Run<'_>,
) -> Result<(), Stop> {
    for relative in of_kind(tree, Kind::Folder) {
        let (old, to) = (legacy.join(relative), new.join(relative));
        if ensure_folder(&to).map_err(failed("cannot make a folder"))? {
            keep_mode(&old, &to);
            made.folders.push(to);
        }
    }
    for relative in of_kind(tree, Kind::File) {
        let (old, to) = (legacy.join(relative), new.join(relative));
        if second_name(&old, &to, is_journal(relative), new_wins).map_err(failed("cannot link the files"))? {
            made.files.push((old, to));
        }
        run.at("linked")?;
    }
    // After the files, so that a link into the folder finds its file.
    for relative in of_kind(tree, Kind::Link) {
        let (old, to) = (legacy.join(relative), new.join(relative));
        if new_wins && present(&to) {
            continue;
        }
        if copy_link(&old, &to, legacy, new).map_err(failed("cannot make a link of the folder again"))? {
            made.links.push(to);
        }
    }
    Ok(())
}

/// Makes `to` another name of `old`. What `to` was stays under another name. `true`: made now.
fn second_name(old: &Path, to: &Path, journal: bool, new_wins: bool) -> io::Result<bool> {
    match fs::symlink_metadata(to) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
        Ok(meta) => {
            // The new folder is the one in use: its files stay, and the old ones join them once the folder has moved
            // ([`finish`]).
            if new_wins || (meta.is_file() && same(old, to)) {
                return Ok(false);
            }
            if journal && meta.is_file() {
                merge_journal(old, to)?;
            }
            if meta.is_file() && same_content(old, to) {
                fs::remove_file(to)?;
            } else {
                rename_aside(to)?;
            }
        }
    }
    match fs::hard_link(old, to) {
        Ok(()) => Ok(true),
        // A temporary file of a save that has just finished
        Err(error) if error.kind() == io::ErrorKind::NotFound && !present(old) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Where a link leads, also when nothing is there.
fn destination(link: &Path) -> io::Result<PathBuf> {
    if let Ok(real) = fs::canonicalize(link) {
        return Ok(real);
    }
    let target = fs::read_link(link)?;
    let parent = link.parent().unwrap_or_else(|| Path::new("."));
    Ok(physical(&parent.join(target)))
}

/// Makes at `to` a link that leads where the link `old` of the old folder does, once the folder has moved.
/// `true`: made now.
fn copy_link(old: &Path, to: &Path, legacy: &Path, new: &Path) -> io::Result<bool> {
    // What it leads into in the old folder, it leads into in the new one
    let wanted = after_move(&destination(old)?, legacy, new);
    let leads_there = |to: &Path| destination(to).is_ok_and(|real| real == wanted);
    if present(to) {
        if is_link(to) && leads_there(to) {
            return Ok(false);
        }
        rename_aside(to)?;
    }
    make_link(old, &fs::read_link(old)?, to)?;
    if !leads_there(to) {
        // A relative link out of the folder, or a full path into it: the same target, written in full
        remove_link(to)?;
        make_link(old, &wanted, to)?;
    }
    Ok(true)
}

/// A link of the same kind as `old`, to `target`.
#[cfg(unix)]
fn make_link(_old: &Path, target: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, to)
}

#[cfg(windows)]
fn make_link(old: &Path, target: &Path, to: &Path) -> io::Result<()> {
    if junction::exists(old).unwrap_or(false) {
        return junction::create(target, to);
    }
    // Needs developer mode or administrator rights; without them the folder stays where it is.
    if fs::metadata(old).is_ok_and(|meta| meta.is_dir()) {
        std::os::windows::fs::symlink_dir(target, to)
    } else {
        std::os::windows::fs::symlink_file(target, to)
    }
}

/// The link that takes the place of `~/.kakiume`.
#[cfg(unix)]
fn link_folder(folder: &Path, link: &Path) -> io::Result<()> {
    // Relative, so that it still holds when the home folder is renamed
    let target = link
        .parent()
        .and_then(|home| folder.strip_prefix(home).ok())
        .unwrap_or(folder);
    std::os::unix::fs::symlink(target, link)
}

/// A junction: unlike a symbolic link, it needs no rights.
#[cfg(windows)]
fn link_folder(folder: &Path, link: &Path) -> io::Result<()> {
    junction::create(folder, link).inspect_err(|_| {
        // It makes the folder first.
        let _ = fs::remove_dir(link);
    })
}

/// Not every file system can swap two names.
#[cfg(target_os = "linux")]
fn cannot_exchange(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP))
}

/// Swaps two names in one step, so that `~/.kakiume` is never missing.
#[cfg(target_os = "linux")]
fn exchange(a: &Path, b: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let name = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other);
    let (a, b) = (name(a)?, name(b)?);
    // SAFETY: both are NUL-terminated strings that live through the call.
    let result = unsafe {
        libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_EXCHANGE)
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Every file and link of the old folder is there in the new one.
fn verify_files(legacy: &Path, new: &Path, tree: &[(PathBuf, Kind)]) -> Result<(), Stop> {
    for (relative, kind) in tree {
        let (old, to) = (legacy.join(relative), new.join(relative));
        let there = match kind {
            Kind::Folder => true,
            Kind::File => !present(&old) || same(&old, &to),
            Kind::Link => is_link(&to),
        };
        if !there {
            return Err(kept("a file changed while it was moving"));
        }
    }
    Ok(())
}

/// The new folder's settings name the same files the old ones do: an old process, which goes on with the old paths
/// through the link, and a new one must meet in one file.
fn verify_settings(legacy: &Path, new: &Path) -> Result<(), Stop> {
    let settings = new.join(SETTINGS);
    check_settings(&settings).map_err(|_| kept("the settings cannot be loaded from the new folder"))?;
    let source = fs::read(&settings).map_err(failed("cannot read the settings"))?;
    let json = parse_jsonc(&source, SETTINGS).map_err(|_| kept("the settings cannot be read"))?;
    let mut paths = Vec::new();
    collect_paths("", &json, legacy, &mut paths);
    for text in paths {
        let resolved = |base: &Path| resolve(&text, base).map_err(|_| kept("the settings name a bad path"));
        let now = resolved(legacy)?;
        // A path in full that leads into the old folder follows the link afterwards.
        let later = match now.strip_prefix(legacy) {
            Ok(rest) => new.join(rest),
            Err(_) => resolved(new)?,
        };
        if !same_place(&now, &later, legacy, new) {
            return Err(kept("the settings name a file that the move would change"));
        }
    }
    Ok(())
}

/// The strings of the settings that can name a file.
pub(crate) fn collect_paths(key: &str, value: &serde_json::Value, legacy: &Path, paths: &mut Vec<String>) {
    use serde_json::Value;
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                collect_paths(key, value, legacy, paths);
            }
        }
        Value::Array(items) => {
            for value in items {
                collect_paths(key, value, legacy, paths);
            }
        }
        Value::String(text) => {
            let names_a_path = matches!(key, "romaji" | "final" | "symbols" | "bindings" | "keyevent" | "model" | "path")
                || text.contains(['/', '\\'])
                || text.starts_with('~')
                || (!matches!(text.as_str(), "" | "." | "..") && legacy.join(text).exists());
            if names_a_path && !text.is_empty() {
                paths.push(text.clone());
            }
        }
        _ => {}
    }
}

/// `now` in the old folder and `later` from the new one are one file, or, when there is none yet, will be.
fn same_place(now: &Path, later: &Path, legacy: &Path, new: &Path) -> bool {
    if same(now, later) {
        return true;
    }
    if (now.exists() || later.exists()) && !(now.is_dir() && later.is_dir()) {
        return false;
    }
    let (now, later) = (physical(now), physical(later));
    now == later || after_move(&now, legacy, new) == later
}

/// A copy of everything but the dictionaries and models, which are large and can be made again.
fn back_up(legacy: &Path, app: &AppPaths, tree: &[(PathBuf, Kind)]) -> Result<PathBuf, Stop> {
    let mut folder = local_dir(app).join(format!("before-move-{}", seconds()));
    if present(&folder) {
        folder = aside_name(&folder);
    }
    let copy = || -> io::Result<()> {
        app_paths::fs::ensure_dir(&folder)?;
        for relative in of_kind(tree, Kind::File) {
            if !is_backed_up(relative) {
                continue;
            }
            let to = folder.join(relative);
            if let Some(parent) = to.parent() {
                app_paths::fs::ensure_dir(parent)?;
            }
            match fs::copy(legacy.join(relative), &to) {
                Ok(_) => {
                    #[cfg(unix)]
                    fs::set_permissions(&to, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    };
    if let Err(error) = copy() {
        // Holds only copies
        let _ = fs::remove_dir_all(&folder);
        return Err(failed("cannot copy the files before the move")(error));
    }
    Ok(folder)
}

fn is_backed_up(relative: &Path) -> bool {
    let first = relative.components().next().map(|part| part.as_os_str().to_owned());
    let large_folder = first.is_some_and(|name| {
        ["dictionaries", "models", "logs", "diag", "local", ".git"]
            .iter()
            .any(|folder| name.to_str() == Some(folder))
    });
    let large_file = relative
        .extension()
        .is_some_and(|extension| extension == "kdict" || extension == "gguf");
    !large_folder && !large_file
}

/// Takes into the new folder what the old one, now set aside, still has of its own (saved or added while the move
/// ran), and removes the old folder. Every file keeps a name in the new folder before its old one goes. What cannot
/// be done now stays for the next run.
fn finish(app: &AppPaths, aside: &Path, new_wins: bool, run: &mut Run<'_>) -> Result<(), Stop> {
    if !is_folder(aside) {
        return Ok(());
    }
    let new = app.root();
    let tree = scan(aside).map_err(failed("cannot read the old folder"))?;
    for relative in of_kind(&tree, Kind::Folder) {
        let _ = ensure_folder(&new.join(relative));
    }
    for relative in of_kind(&tree, Kind::File) {
        let _ = absorb(&aside.join(relative), &new.join(relative), is_journal(relative), new_wins);
        run.at("absorbed")?;
    }
    for relative in of_kind(&tree, Kind::Link) {
        let (old, to) = (aside.join(relative), new.join(relative));
        if present(&to) || copy_link(&old, &to, aside, new).is_ok() {
            let _ = remove_link(&old);
        }
    }
    for relative in of_kind(&tree, Kind::Folder).collect::<Vec<_>>().into_iter().rev() {
        let _ = fs::remove_dir(aside.join(relative));
    }
    // The records of an earlier move are not taken over.
    for entry in fs::read_dir(aside.join("local")).into_iter().flatten().flatten() {
        if is_record(&entry.file_name()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(aside.join("local"));
    let _ = fs::remove_dir(aside);
    if !present(aside) {
        let _ = fs::remove_file(local_file(app, LIST));
    }
    Ok(())
}

fn absorb(old: &Path, to: &Path, journal: bool, new_wins: bool) -> io::Result<()> {
    match fs::symlink_metadata(to) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::hard_link(old, to)?,
        Err(error) => return Err(error),
        // Already one file, as nearly all are
        Ok(meta) if meta.is_file() && same(old, to) => {}
        Ok(meta) if journal && meta.is_file() => {
            merge_journal(to, old)?;
            keep_copy(old, to)?;
        }
        Ok(meta) if meta.is_file() && same_content(old, to) => {}
        // Saved in the old folder while it was moving
        Ok(meta) if !new_wins && meta.is_file() && newer(old, &meta) => {
            rename_aside(to)?;
            fs::hard_link(old, to)?;
        }
        Ok(_) => keep_copy(old, to)?,
    }
    fs::remove_file(old)
}

/// `file` was written after the file `than` describes.
fn newer(file: &Path, than: &fs::Metadata) -> bool {
    let written = fs::metadata(file).and_then(|meta| meta.modified());
    matches!((written, than.modified()), (Ok(file), Ok(than)) if file > than)
}

#[cfg(unix)]
type Time = (i64, i64);

/// The modification and change times.
#[cfg(unix)]
fn times(path: &Path) -> Option<(Time, Time)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(path).ok()?;
    Some(((meta.mtime(), meta.mtime_nsec()), (meta.ctime(), meta.ctime_nsec())))
}

#[cfg(unix)]
struct ChangeStamp {
    mtime: Time,
    before: Time,
    after: Time,
}

#[cfg(unix)]
fn read_stamp(app: &AppPaths) -> Option<ChangeStamp> {
    let json: serde_json::Value = serde_json::from_slice(&fs::read(local_file(app, STAMP)).ok()?).ok()?;
    let time = |name: &str| Some((json[name][0].as_i64()?, json[name][1].as_i64()?));
    Some(ChangeStamp {
        mtime: time("mtime")?,
        before: time("before")?,
        after: time("after")?,
    })
}

/// The times of the settings before a move, as [`change_time`] counts them.
#[cfg(unix)]
fn stamp_times(app: &AppPaths, settings: &Path) -> Option<(Time, Time)> {
    let (mtime, ctime) = times(settings)?;
    let ctime = read_stamp(app)
        .filter(|stamp| stamp.mtime == mtime && stamp.after == ctime)
        .map_or(ctime, |stamp| stamp.before);
    Some((mtime, ctime))
}

/// Hard links and their removal change the change time of a file: notes that this was no change of the settings.
#[cfg(unix)]
fn keep_stamp(app: &AppPaths, before: Option<(Time, Time)>, settings: &Path) {
    if let (Some((mtime, before)), Some((now, after))) = (before, times(settings)) {
        if mtime == now && before != after {
            let pair = |time: Time| serde_json::json!([time.0, time.1]);
            let stamp = serde_json::json!({ "mtime": pair(mtime), "before": pair(before), "after": pair(after) });
            let _ = app_paths::fs::atomic_write(&local_file(app, STAMP), stamp.to_string().as_bytes());
        }
    }
}

mod cleanup;
pub use cleanup::{earlier_move, remove_copies};

#[cfg(test)]
#[path = "data_dir_tests.rs"]
mod tests;
