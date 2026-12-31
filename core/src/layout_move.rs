//! Moves the files of the data folder into `user/` and `app/` (`layout`). A file only gets another name within the
//! folder: nothing is copied, overwritten or removed, so a move that stops anywhere leaves every file readable. What
//! cannot move now (in use, a link needs it, another file has its name) stays, is still read there, and the next
//! start tries again. The caller says whether a version that does not look in the new places is still running.

use crate::config::{parse_jsonc, resolve};
use crate::data_dir::{self, aside_name, is_link, present, same_content, JOURNALS, WORDS};
use app_paths::AppPaths;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

const SETTINGS: &str = "settings.jsonc";
const USER: &str = "user";
const APP: &str = "app";
/// Where files that Kakiume no longer reads go.
const OLD: &str = "app/old";
/// The model Kakiume used to download.
const OLD_MODEL: &str = "models/zenz-v3-small-Q5_K_M.gguf";

/// What a move did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub moved: usize,
    /// Kept where it is although it has a place in the new layout.
    pub left: usize,
}

/// Moves the data folder into the new layout. `busy` is asked only when there is something to move: whether a Kakiume
/// runs that would not find it afterwards. `Err`: nothing was moved, for this reason (it names no paths).
pub fn move_into_layout(busy: impl Fn() -> bool) -> Result<Moved, String> {
    let Some(root) = data_dir::Places::from_env()?.app_folder() else {
        return Err("the data folder has not moved yet".into());
    };
    move_folder(&root, &busy)
}

/// Whether the files that Pinohub Sync takes are all read in `user/` and `app/`. A file which only the top has would
/// give way to what Pinohub brings to its new place, and would not be sent. One whose new place is taken is not read
/// any more, and does not count.
pub(crate) fn finished(root: &Path) -> bool {
    let app = root.join(APP);
    // Pinohub looks for the records of this computer in `app/local/` alone.
    if !(root.join(USER).is_dir() && app.is_dir()) || present(&root.join("local")) && !present(&app.join("local")) {
        return false;
    }
    let mut synced = vec![root.join(USER), app.join("dictionaries")];
    synced.extend(JOURNALS.iter().map(|name| app.join(name)));
    let (Ok(settings), Ok(entries)) = (Settings::read(root), fs::read_dir(root)) else {
        return false;
    };
    entries.into_iter().all(|entry| {
        let Ok(entry) = entry else {
            return false;
        };
        let (name, path) = (entry.file_name(), entry.path());
        let Some(text) = name.to_str().filter(|text| ![SETTINGS, USER, APP].contains(text)) else {
            return true;
        };
        match destination(text, path.is_dir(), settings.lists(&path), settings.names(&path)) {
            Some(to) if synced.iter().any(|place| root.join(&to).starts_with(place)) => shadowed(&path, &root.join(to)),
            _ => true,
        }
    })
}

/// Whether what is at `from` is read no more: the new place has a file of its name, or one of each of its files.
fn shadowed(from: &Path, to: &Path) -> bool {
    if !present(to) {
        return false;
    }
    if !from.is_dir() {
        return true;
    }
    fs::read_dir(from).is_ok_and(|entries| {
        entries
            .into_iter()
            .all(|entry| entry.is_ok_and(|entry| shadowed(&entry.path(), &to.join(entry.file_name()))))
    })
}

fn failed(what: &'static str) -> impl Fn(io::Error) -> String {
    move |error| format!("{what} ({:?})", error.kind())
}

fn move_folder(root: &Path, busy: &dyn Fn() -> bool) -> Result<Moved, String> {
    if !root.is_dir() {
        return Ok(Moved::default());
    }
    let settings = Settings::read(root)?;
    let plan = plan(root, &settings).map_err(failed("cannot list the folder"))?;
    let complete = [USER, APP].iter().all(|name| root.join(name).is_dir());
    if plan.is_empty() && complete && !has_old_model(root, &settings) {
        return Ok(Moved::default());
    }
    if busy() {
        return Err("an old version is still running".into());
    }
    for name in [APP, USER] {
        match fs::create_dir(root.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                return Err(failed("cannot make a folder")(error))
            }
            _ if !root.join(name).is_dir() => return Err("a file has the name of a folder".into()),
            _ => {}
        }
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(APP).join("move.lock"))
        .map_err(failed("cannot make the lock"))?;
    // Freed when the file closes, also when the process dies
    lock.try_lock().map_err(|_| "another move is running".to_owned())?;
    let held = hold_local_locks(root)?;
    // Windows does not rename a folder in which a file is open.
    #[cfg(windows)]
    drop(held);

    let pinned = pinned(root, &settings).map_err(failed("cannot follow the links"))?;
    // That `~/.kakiume` has moved may be noted only in the `local/` that goes now.
    let app = AppPaths::from_root(root).ok();
    let recorded = app.as_ref().is_some_and(|app| matches!(data_dir::recorded(app), Ok(true)));
    let mut mover = Mover { root, result: Moved::default() };
    for (name, to) in plan {
        if pinned.contains(&name) {
            mover.result.left += 1;
        } else {
            mover.relocate(&root.join(&name), &to);
        }
    }
    if has_old_model(root, &settings) && !pinned.contains(OsStr::new(APP)) {
        let relative = Path::new(OLD_MODEL);
        mover.set_aside(&root.join(APP).join(relative), relative);
    }
    if let Some(app) = app.filter(|app| recorded && matches!(data_dir::recorded(app), Ok(false))) {
        data_dir::write_record(&app).map_err(failed("cannot write the record"))?;
    }
    #[cfg(not(windows))]
    drop(held);
    Ok(mover.result)
}

/// Takes every lock in `local/` of either layout: another Kakiume holds one while it restarts the input method or
/// moves `~/.kakiume`.
fn hold_local_locks(root: &Path) -> Result<Vec<File>, String> {
    let mut held = Vec::new();
    for folder in [root.join("local"), root.join(APP).join("local")] {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension() != Some(OsStr::new("lock")) || !path.is_file() {
                continue;
            }
            let file = OpenOptions::new().read(true).write(true).open(path).map_err(failed("cannot open a lock"))?;
            file.try_lock().map_err(|_| "another Kakiume is at work".to_owned())?;
            held.push(file);
        }
    }
    Ok(held)
}

fn has_old_model(root: &Path, settings: &Settings) -> bool {
    let model = root.join(APP).join(OLD_MODEL);
    model.is_file() && !settings.names(&model) && !settings.names(&root.join(OLD_MODEL))
}

/// What the settings say of the files.
#[derive(Default)]
struct Settings {
    /// The dictionaries that are converted with.
    listed: HashSet<PathBuf>,
    /// Every other file they name, but for the dictionaries they switch off.
    named: HashSet<PathBuf>,
    /// The same, as the paths are written.
    paths: Vec<PathBuf>,
}

impl Settings {
    fn read(root: &Path) -> Result<Self, String> {
        let source = match fs::read(root.join(SETTINGS)) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(failed("cannot read the settings")(error)),
        };
        // Without knowing what they name, nothing can be told apart from a file that is not in use.
        let mut json = parse_jsonc(&source, SETTINGS).map_err(|_| "the settings cannot be read".to_owned())?;
        if let Some(fields) = json.as_object_mut() {
            fields.remove("disabled_dictionaries");
        }
        let mut settings = Self::default();
        let listed = json.get("dictionaries").and_then(serde_json::Value::as_array);
        for path in listed.into_iter().flatten().filter_map(|item| item.get("path")?.as_str()) {
            if let Ok(path) = resolve(path, root) {
                settings.listed.insert(data_dir::physical(&path));
                settings.paths.push(path);
            }
        }
        if let Some(fields) = json.as_object_mut() {
            fields.remove("dictionaries");
        }
        let mut texts = Vec::new();
        data_dir::collect_paths("", &json, root, &mut texts);
        for text in texts {
            if let Ok(path) = resolve(&text, root) {
                settings.named.insert(data_dir::physical(&path));
                settings.paths.push(path);
            }
        }
        Ok(settings)
    }

    fn lists(&self, path: &Path) -> bool {
        self.listed.contains(&data_dir::physical(path))
    }

    fn names(&self, path: &Path) -> bool {
        self.named.contains(&data_dir::physical(path))
    }
}

/// Where the file or folder `name` at the top of the data folder goes; `None`: it stays.
fn destination(name: &str, is_dir: bool, listed: bool, named: bool) -> Option<PathBuf> {
    let to = |folder: &str, name: &str| Some(Path::new(folder).join(name));
    if is_dir {
        return match name {
            "dictionaries" | "models" | "local" | "logs" | "secrets" | "cache" | "tools" => to(APP, name),
            "special-characters" | "custom-dictionaries" => to(USER, name),
            "diag" => to(OLD, name),
            _ => None,
        };
    }
    if JOURNALS.contains(&name) {
        return to(APP, name);
    }
    if name == WORDS {
        return to(USER, name);
    }
    // A copy that an earlier move set aside
    if name.contains(".before-migration-") {
        return to(OLD, name);
    }
    let used = listed || named;
    let extension = Path::new(name).extension().and_then(OsStr::to_str).unwrap_or_default();
    if name == "mozc.kdict" || extension == "kdict" {
        return match (listed, named) {
            (true, _) if name == "mozc.kdict" => to("app/dictionaries", name),
            (true, _) => to("user/custom-dictionaries", name),
            (false, false) if name == "mozc.kdict" => to(OLD, name),
            // Only a mode uses it, or nothing does: in a folder of dictionaries it would convert everywhere, and
            // anywhere else the settings would not find it when they list it again.
            _ => None,
        };
    }
    // Left by the settings of earlier versions
    if !used && (name == "settings.json" || name == "romaji.lua" || name.starts_with("settings.lua")) {
        return to(OLD, name);
    }
    if used || matches!(extension, "tsv" | "lua") {
        return to(USER, name);
    }
    None
}

/// What is at the top of the folder and has a place elsewhere.
fn plan(root: &Path, settings: &Settings) -> io::Result<Vec<(OsString, PathBuf)>> {
    let mut plan = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        // A link is the user's own, and it may name its target from where it is.
        if kind.is_symlink() {
            continue;
        }
        let Some(text) = name.to_str().filter(|text| ![SETTINGS, USER, APP].contains(text)) else {
            continue;
        };
        let path = entry.path();
        if let Some(to) = destination(text, kind.is_dir(), settings.lists(&path), settings.names(&path)) {
            plan.push((name, root.join(to)));
        }
    }
    plan.sort();
    Ok(plan)
}

/// The first name of `path` below `root`.
fn top_in(path: &Path, root: &Path) -> Option<OsString> {
    let rest = path.strip_prefix(data_dir::physical(root)).ok()?;
    rest.components().next().map(|part| part.as_os_str().to_owned())
}

/// Whether the relative `target` of the link at `relative` leads out of the folder at the top that holds the link.
fn leaves(relative: &Path, target: &Path) -> bool {
    // How many folders the link is below the one at the top
    let mut depth = relative.components().count().saturating_sub(2);
    for part in target.components() {
        match part {
            Component::ParentDir if depth == 0 => return true,
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

/// The names at the top of the folder that a link needs where they are.
fn pinned(root: &Path, settings: &Settings) -> io::Result<HashSet<OsString>> {
    let mut pinned = HashSet::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let path = entry.path();
            if !is_link(&path) {
                if entry.file_type()?.is_dir() {
                    folders.push(path);
                }
                continue;
            }
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let target = fs::read_link(&path)?;
            let inside = relative.components().count() > 1;
            if inside && target.is_relative() && !leaves(relative, &target) {
                continue;
            }
            pinned.extend(top_in(&data_dir::physical(&path), root));
            if inside && target.is_relative() {
                pinned.extend(relative.components().next().map(|part| part.as_os_str().to_owned()));
            }
        }
    }
    // A link outside the folder that the settings name
    for path in settings.paths.iter().filter(|path| is_link(path) && !path.starts_with(root)) {
        pinned.extend(top_in(&data_dir::physical(path), root));
    }
    Ok(pinned)
}

/// Gives the file or folder another name, never one that is taken: in one step, also against another process that
/// takes the name or replaces the file at the same time.
#[cfg(target_os = "linux")]
fn rename_to_free(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let text = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from_name, to_name) = (text(from)?, text(to)?);
    // SAFETY: two strings that end in 0 and outlive the call
    let done = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from_name.as_ptr(),
            libc::AT_FDCWD,
            to_name.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        // A file system without this
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP) => rename_if_free(from, to),
        _ => Err(error),
    }
}

#[cfg(windows)]
fn rename_to_free(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    // Without flags it fails on a taken name, where `fs::rename` would take the place of the other file.
    // SAFETY: two strings that end in 0 and outlive the call
    match unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 0) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
fn rename_if_free(from: &Path, to: &Path) -> io::Result<()> {
    if present(to) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn rename_to_free(from: &Path, to: &Path) -> io::Result<()> {
    rename_if_free(from, to)
}

struct Mover<'a> {
    root: &'a Path,
    result: Moved,
}

impl Mover<'_> {
    fn rename(&mut self, from: &Path, to: &Path) {
        let done = to
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| rename_to_free(from, to));
        match done {
            Ok(()) => self.result.moved += 1,
            Err(_) => self.result.left += 1,
        }
    }

    /// Into `app/old/`, under `relative`.
    fn set_aside(&mut self, from: &Path, relative: &Path) {
        let mut to = self.root.join(OLD).join(relative);
        if present(&to) {
            to = aside_name(&to);
        }
        self.rename(from, &to);
    }

    fn relocate(&mut self, from: &Path, to: &Path) {
        if !present(to) {
            self.rename(from, to);
        } else if is_link(from) || is_link(to) {
            self.result.left += 1;
        } else if from.is_dir() && to.is_dir() {
            let Ok(entries) = fs::read_dir(from) else {
                self.result.left += 1;
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                // A link in a folder that moves in parts keeps its place: it may name its target from there.
                if is_link(&path) {
                    self.result.left += 1;
                } else {
                    self.relocate(&path, &to.join(entry.file_name()));
                }
            }
            // Stays while something is left in it
            let _ = fs::remove_dir(from);
        } else if from.is_file() && to.is_file() {
            self.join(from, to);
        } else {
            self.result.left += 1;
        }
    }

    /// Two files of one name: what grows is merged, and what Kakiume keeps for itself or is the same twice is set
    /// aside. Anything else of the user's stays.
    fn join(&mut self, from: &Path, to: &Path) {
        let Ok(relative) = from.strip_prefix(self.root) else {
            self.result.left += 1;
            return;
        };
        let top = relative.components().next().map(|part| part.as_os_str());
        let set_aside = if JOURNALS.iter().any(|name| relative == Path::new(name)) {
            data_dir::merge_journal(to, from).is_ok()
        } else if relative == Path::new(WORDS) {
            data_dir::merge_word_lists(to, from).unwrap_or(false)
        } else {
            top == Some(OsStr::new("local")) || top == Some(OsStr::new("logs")) || same_content(from, to)
        };
        if set_aside {
            self.set_aside(from, relative);
        } else {
            self.result.left += 1;
        }
    }
}

/// Whether an application still has a Kakiume loaded that is not the one installed with this program. Windows keeps
/// the library of each install in a folder of its own, and an application goes on using the one it loaded.
#[cfg(windows)]
pub fn old_version_loaded() -> bool {
    let exe = std::env::current_exe().ok();
    let Some(beside) = exe.as_deref().and_then(Path::parent) else {
        return true;
    };
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return true;
    };
    loaded_beside(beside, &local)
}

/// `register.ps1` puts this file beside the DLLs of an older version which an application has loaded, with the new
/// version's editor, which those DLLs start.
#[cfg(windows)]
const SUPERSEDED: &str = "superseded";

/// [`old_version_loaded`] for the program in the folder `beside`.
#[cfg(windows)]
fn loaded_beside(beside: &Path, local: &Path) -> bool {
    // The library beside such an editor is the old one, not the installed one.
    if beside.join(SUPERSEDED).is_file() {
        return true;
    }
    let installed = |arch: &str| -> Option<PathBuf> {
        let mut places = vec![beside.join(arch), beside.join("..").join(arch)];
        if arch == "x64" {
            places.push(beside.to_owned());
        }
        places.into_iter().map(|folder| folder.join(LIBRARY)).find(|library| library.is_file())
    };
    let installs = local.join("kakiume");
    other_loaded(&installs, installed("x64").as_deref()) || other_loaded(&installs.join("x86"), installed("x86").as_deref())
}

#[cfg(windows)]
const LIBRARY: &str = "kakiume_core.dll";

/// Whether a file of an install under `installs`, other than the one with the library `current`, is in use.
#[cfg(windows)]
fn other_loaded(installs: &Path, current: Option<&Path>) -> bool {
    // A loaded library or a running program cannot be opened for writing. Opening changes nothing.
    let in_use = |path: PathBuf| match OpenOptions::new().write(true).open(path) {
        Ok(_) => false,
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    };
    let releases = fs::read_dir(installs.join("releases")).into_iter().flatten().flatten();
    // The oldest installs had the files in the folder itself.
    let folders: Vec<PathBuf> =
        std::iter::once(installs.to_owned()).chain(releases.map(|entry| entry.path())).collect();
    let is_current = |folder: &PathBuf| current.is_some_and(|current| same_content(current, &folder.join(LIBRARY)));
    // None of the copies is this version: it is not registered, and what starts now loads an older one.
    let installed = folders.iter().any(|folder| folder.join(LIBRARY).is_file());
    if current.is_some() && installed && !folders.iter().any(is_current) {
        return true;
    }
    folders.iter().any(|folder| {
        !is_current(folder)
            && [LIBRARY, "kakiume_tsf.dll", "kakiume-tool.exe"].iter().any(|name| in_use(folder.join(name)))
    })
}

#[cfg(test)]
#[path = "layout_move_tests.rs"]
mod tests;
