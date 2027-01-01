//! The move of `~/.kakiume`, in a home folder of each test's own.
use super::*;
use crate::config::TEST_HOME;
use crate::learning::{Clause, Store};
use crate::userdict::{self, Entry, Pos};
use std::collections::BTreeSet;

struct Home {
    root: PathBuf,
}

impl Home {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("kakiume-move-{}-{name}", std::process::id()));
        let _ = remove_all(&root);
        fs::create_dir_all(&root).unwrap();
        TEST_HOME.set(Some(root.clone()));
        Self { root }
    }
    fn old(&self) -> PathBuf {
        self.root.join(LEGACY)
    }
    fn new_folder(&self) -> PathBuf {
        self.root.join(".3pino-works").join("kakiume")
    }
    fn places(&self) -> Places {
        Places::from_env().unwrap()
    }

    /// A folder as a version before the move leaves it.
    fn install(&self) {
        let old = self.old();
        for folder in ["dictionaries", "custom-dictionaries", "special-characters", "models"] {
            fs::create_dir_all(old.join(folder)).unwrap();
        }
        for (name, text) in [
            ("romaji.tsv", include_str!("../../examples/romaji.tsv")),
            ("final.tsv", "N\tん\n"),
            ("symbols.tsv", include_str!("../../examples/symbols.tsv")),
            ("bindings.tsv", include_str!("../../examples/bindings.tsv")),
            ("keyevent.lua", include_str!("../../examples/keyevent.lua")),
            ("settings.lua.bak", "-- an earlier version\n"),
            ("mozc.kdict", "dictionary"),
            ("dictionaries/extra.kdict", "dictionary"),
            ("models/model.gguf", "model"),
            ("custom-dictionaries/mine.tsv", "じしょ\t辞書\n"),
            ("special-characters/greek.tsv", "alpha\tα\n"),
            ("mode_learning.tsv", "# kakiume-mode-learning 1\nM\tone\tgreek\tα\n"),
        ] {
            fs::write(old.join(name), text).unwrap();
        }
        self.settings("");
        words(&old, "とうろく");
        learn(&old, "はじめ");
    }

    fn settings(&self, extra: &str) {
        fs::write(
            self.old().join(SETTINGS),
            format!(
                "// comment\n{{\"romaji\": \"romaji.tsv\", \"final\": \"final.tsv\", \"symbols\": \"symbols.tsv\", \
                 \"bindings\": \"bindings.tsv\", \"keyevent\": \"keyevent.lua\", \
                 \"dictionaries\": [{{\"format\": \"kakiume-binary\", \"path\": \"mozc.kdict\"}}]{extra}}}\n"
            ),
        )
        .unwrap();
    }

    fn run(&self, swap: bool, stop: &mut dyn FnMut(&str) -> bool) -> Outcome {
        self.places().migrate_with(&mut Run { stop, swap })
    }

    /// `~/.kakiume` is a link to the new folder, and nothing of the move is left beside it.
    fn assert_moved(&self) {
        assert!(links_to(&self.old(), &self.new_folder()), "not a link to the new folder");
        for name in [STAGED, ASIDE, RELINK] {
            assert!(!present(&self.root.join(name)), "{name} is left");
        }
        let app = self.places().app.unwrap();
        assert!(recorded(&app).unwrap(), "not recorded");
        assert!(!app.local_dir().join(LIST).exists(), "the list is left");
        assert_eq!(self.places().folder(), self.new_folder());
    }

    fn assert_stays(&self, why: &str) {
        match self.places().migrate() {
            Outcome::Kept(reason) => assert!(reason.contains(why), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(is_folder(&self.old()), "the old folder is gone");
        assert!(!present(&self.root.join(STAGED)) && !present(&self.root.join(ASIDE)));
        assert!(!recorded(&self.places().app.unwrap()).unwrap());
        assert_eq!(self.places().folder(), self.old());
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        TEST_HOME.set(None);
        let _ = remove_all(&self.root);
    }
}

/// Removes a test's folder, never following a link.
fn remove_all(path: &Path) -> io::Result<()> {
    if is_link(path) {
        return remove_link(path);
    }
    if is_folder(path) {
        for entry in fs::read_dir(path)? {
            remove_all(&entry?.path())?;
        }
        return fs::remove_dir(path);
    }
    fs::remove_file(path)
}

fn learn(folder: &Path, surface: &str) {
    learn_in(&folder.join(LEARNING), surface);
}

fn learn_in(file: &Path, surface: &str) {
    let clause = Clause {
        reading: "よみ".into(),
        surface: surface.into(),
        manual: true,
        joined: false,
        learn: true,
    };
    Store::open_lazy(file.to_owned(), 0.0).learn(None, &[clause]).unwrap();
}

fn learned(folder: &Path) -> BTreeSet<String> {
    let store = Store::open(folder.join(LEARNING), 0.0).unwrap();
    store.items().unwrap().into_iter().map(|item| item.surface).collect()
}

fn words(folder: &Path, surface: &str) {
    let entry = Entry {
        reading: "よみ".into(),
        surface: surface.into(),
        pos: Pos::from_label("名詞").unwrap(),
        comment: String::new(),
    };
    userdict::write(&folder.join("user_dictionary.tsv"), &[entry]).unwrap();
}

fn word(folder: &Path) -> String {
    let (entries, _) = userdict::read(&folder.join("user_dictionary.tsv")).unwrap();
    entries.into_iter().map(|entry| entry.surface).collect()
}

/// Every file of the folder (not the histories and the user dictionary, which change) with its content.
fn contents(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = scan(folder)
        .unwrap()
        .into_iter()
        .filter(|(relative, kind)| {
            *kind == Kind::File && !is_journal(relative) && relative != Path::new("user_dictionary.tsv")
        })
        .map(|(relative, _)| {
            let content = fs::read(folder.join(&relative)).unwrap();
            (relative, content)
        })
        .collect();
    files.sort();
    files
}

fn set_aside(folder: &Path, name: &str) -> Vec<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|file| file.starts_with(&format!("{name}.before-migration-")))
        .collect()
}

/// Writes a file the way the tool and dotfiles-sync do: a new file renamed over the old one.
fn replace(path: &Path, content: &[u8]) {
    std::thread::sleep(std::time::Duration::from_millis(50));
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, content).unwrap();
    fs::rename(&temporary, path).unwrap();
}

/// Moves a copy of a real data folder, and loads its settings with the dictionaries before and after.
/// `KAKIUME_MOVE_HOME` names a folder that holds the copy as `.kakiume`.
#[test]
#[ignore = "needs a copy of a data folder"]
fn moves_a_copy() {
    let home = PathBuf::from(std::env::var_os("KAKIUME_MOVE_HOME").expect("KAKIUME_MOVE_HOME"));
    let own = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    assert!(own.is_some_and(|own| !same(&home, Path::new(&own))), "only a copy, never the home folder");
    TEST_HOME.set(Some(home.clone()));
    let places = Places::from_env().unwrap();
    let load = || crate::config::load(&places.folder().join(SETTINGS), false).map(|_| ());
    assert_eq!(places.folder(), home.join(LEGACY));
    load().unwrap();
    let before = contents(&places.folder());
    let started = std::time::Instant::now();
    assert_eq!(places.migrate(), Outcome::Moved);
    println!("moved in {:?}", started.elapsed());
    assert!(links_to(&home.join(LEGACY), &places.folder()));
    load().unwrap();
    for (relative, content) in &before {
        assert!(fs::read(places.folder().join(relative)).unwrap() == *content, "{relative:?}");
    }
    println!("{} files read the same", before.len());
}

#[test]
fn a_new_install_uses_the_new_folder() {
    let home = Home::new("fresh");
    assert_eq!(home.places().folder(), home.new_folder());
    assert_eq!(crate::default_path().unwrap(), home.new_folder().join(SETTINGS));
    let mut elsewhere = home.places();
    elsewhere.overridden = true;
    assert_eq!(elsewhere.migrate(), Outcome::Nothing);
    assert!(!present(&home.new_folder()));
    assert_eq!(home.places().migrate(), Outcome::Nothing);
    assert!(!present(&home.old()));
    assert!(recorded(&home.places().app.unwrap()).unwrap(), "the new folder is not recorded as in use");
    // Settings put into ~/.kakiume later do not take its place.
    home.install();
    assert_eq!(home.places().folder(), home.new_folder());
    assert_eq!(home.places().migrate(), Outcome::Nothing);
    assert!(is_folder(&home.old()));
}

/// Pinohub Sync looks in `user/` and `app/` alone: started while files are still at the top of the folder, it would
/// bring another device's there, which would be read instead, and send none of this one's.
#[test]
fn the_sync_is_recorded_once_the_files_are_in_user_and_app() {
    let home = Home::new("sync");
    let folder = home.new_folder();
    // where Pinohub reads it
    let recorded_sync = || {
        let app = AppPaths::from_root(folder.join("app")).unwrap();
        app_paths::migrate::active_side(&app, SYNC_ID).unwrap() == app_paths::migrate::ActiveSide::New
    };
    home.install();
    record_sync();
    assert!(!present(&folder));
    assert_eq!(home.places().migrate(), Outcome::Moved);
    record_sync();
    let app = home.places().app.unwrap();
    assert_eq!(app_paths::migrate::active_side(&app, SYNC_ID).unwrap(), app_paths::migrate::ActiveSide::Legacy);

    crate::layout_move::move_into_layout(|| false).unwrap();
    // a file which only the top has: what Pinohub brings to `user/` would be read in its place
    fs::write(folder.join("mine.tsv"), "a\tb\n").unwrap();
    record_sync();
    assert!(!recorded_sync());
    fs::create_dir(folder.join("custom-dictionaries")).unwrap();
    fs::rename(folder.join("mine.tsv"), folder.join("custom-dictionaries/second.tsv")).unwrap();
    record_sync();
    assert!(!recorded_sync());
    crate::layout_move::move_into_layout(|| false).unwrap();
    // one which is not read any more, as an older program writes it again: it does not hold the sync back
    words(&folder, "ふる");
    record_sync();
    record_sync();
    assert!(recorded_sync());
    assert!(recorded(&home.places().app.unwrap()).unwrap());
}

#[test]
fn the_old_folder_is_used_until_it_has_moved() {
    let home = Home::new("before");
    home.install();
    assert_eq!(home.places().folder(), home.old());
    assert_eq!(crate::default_path().unwrap(), home.old().join(SETTINGS));
}

#[test]
fn everything_moves_and_both_paths_name_one_file() {
    let home = Home::new("move");
    home.install();
    let before = contents(&home.old());
    assert_eq!(home.places().migrate(), Outcome::Moved);
    home.assert_moved();
    let new = home.new_folder();
    for (relative, content) in &before {
        assert_eq!(&fs::read(new.join(relative)).unwrap(), content, "{}", relative.display());
        assert!(same(&new.join(relative), &home.old().join(relative)));
    }
    assert_eq!(learned(&new), BTreeSet::from(["はじめ".into()]));
    assert_eq!(word(&new), "とうろく");
    check_settings(&new.join(SETTINGS)).unwrap();
    assert_eq!(crate::default_path().unwrap(), new.join(SETTINGS));
    // The copy from before: settings, tables, histories and word lists, not dictionaries and models.
    let backups: Vec<_> = fs::read_dir(new.join("local"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("before-move-"))
        .collect();
    let [backup] = backups.as_slice() else {
        panic!("{backups:?}");
    };
    for name in [SETTINGS, "romaji.tsv", LEARNING, "user_dictionary.tsv", "custom-dictionaries/mine.tsv", "special-characters/greek.tsv", "mode_learning.tsv"] {
        assert!(backup.join(name).is_file(), "{name}");
    }
    for name in ["mozc.kdict", "dictionaries", "models"] {
        assert!(!backup.join(name).exists(), "{name}");
    }
    assert_eq!(home.places().migrate(), Outcome::Nothing);
}

impl Home {
    /// Moved by an earlier start, and into the layout
    fn moved(name: &str) -> Self {
        let home = Self::new(name);
        home.install();
        assert_eq!(home.places().migrate(), Outcome::Moved);
        crate::layout_move::move_into_layout(|| false).unwrap();
        home
    }

    fn copies(&self) -> Vec<PathBuf> {
        crate::layout::places(&self.new_folder(), "local")
            .into_iter()
            .flat_map(|local| fs::read_dir(local).into_iter().flatten().flatten())
            .map(|entry| entry.path())
            .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("before-move-"))
            .collect()
    }

    /// A start of the tool after the one which moved
    fn remove_copies(&self) -> Result<app_paths::old::Removed, app_paths::old::Refused> {
        self.places().remove_copies(earlier_move().unwrap(), &|_| None)
    }
}

#[test]
fn the_start_after_the_move_removes_the_copies() {
    let home = Home::new("cleanup");
    home.install();
    let earlier = earlier_move().unwrap();
    assert_eq!(home.places().migrate(), Outcome::Moved);
    crate::layout_move::move_into_layout(|| false).unwrap();
    let done = home.places().remove_copies(earlier, &|_| None);
    assert_eq!(done, Err(app_paths::old::Refused::NotMoved), "not in the run which moves");
    let [copy] = home.copies().try_into().unwrap();

    let done = home.remove_copies().unwrap();
    assert_eq!((done.left, done.failed.len()), (0, 0), "{done:?}");
    assert!(!copy.exists());
    let new = home.new_folder();
    assert!(links_to(&home.old(), &new), "the link stays");
    assert_eq!(learned(&new.join("app")), BTreeSet::from(["はじめ".into()]));
    assert_eq!(word(&new.join("user")), "とうろく");
    // Nothing is left to do, also when an old version runs again
    assert_eq!(home.remove_copies().unwrap(), Default::default());
}

#[test]
fn a_copy_without_its_file_stays() {
    let home = Home::moved("cleanup-alone");
    let new = home.new_folder();
    let [copy] = home.copies().try_into().unwrap();
    fs::remove_file(new.join("user/final.tsv")).unwrap();
    fs::write(new.join("user/romaji.tsv"), "").unwrap();
    fs::write(new.join(SETTINGS), "{ broken").unwrap();
    fs::write(new.join("user/user_dictionary.tsv"), b"\xff\xfe").unwrap();

    let done = home.remove_copies().unwrap();
    assert!(done.removed > 0 && done.failed.is_empty(), "{done:?}");
    let left: BTreeSet<_> = contents_names(&copy);
    let stays = ["final.tsv", "romaji.tsv", SETTINGS, "user_dictionary.tsv"];
    assert_eq!(left, stays.into_iter().map(String::from).collect());
}

#[test]
fn the_file_which_is_read_stands_in_for_a_copy() {
    let home = Home::moved("cleanup-order");
    let new = home.new_folder();
    let [copy] = home.copies().try_into().unwrap();
    // `user/` is read before the top of the folder: what is there is emptied, another of the name is not
    fs::copy(new.join("user/final.tsv"), new.join("final.tsv")).unwrap();
    fs::write(new.join("user/final.tsv"), "").unwrap();
    home.remove_copies().unwrap();
    assert!(copy.join("final.tsv").is_file());
}

fn contents_names(folder: &Path) -> BTreeSet<String> {
    scan(folder)
        .unwrap()
        .into_iter()
        .filter(|(_, kind)| *kind == Kind::File)
        .map(|(relative, _)| relative.to_string_lossy().replace('\\', "/"))
        .collect()
}

#[test]
fn no_copy_goes_while_the_unified_folder_is_replaced() {
    let home = Home::moved("cleanup-replaced");
    let env = |name: &str| (name == app_paths::HOME_ENV).then(|| "elsewhere".into());
    let done = home.places().remove_copies(earlier_move().unwrap(), &env);
    assert_eq!(done, Err(app_paths::old::Refused::Replaced));
    let [copy] = home.copies().try_into().unwrap();
    assert!(copy.join(SETTINGS).is_file());
}

#[test]
fn nothing_behind_a_link_goes_with_the_copies() {
    let home = Home::moved("cleanup-link");
    let [copy] = home.copies().try_into().unwrap();
    // The user's own, with names which the folder has
    let mine = home.root.join("mine");
    fs::create_dir(&mine).unwrap();
    fs::write(mine.join("romaji.tsv"), "mine").unwrap();
    link_folder(&mine, &copy.join("linked")).unwrap();
    // And a whole copy which is a link
    let other = copy.with_file_name("before-move-1");
    link_folder(&mine, &other).unwrap();

    let done = home.remove_copies().unwrap();
    assert!(done.failed.is_empty(), "{done:?}");
    assert!(mine.join("romaji.tsv").is_file());
    assert!(is_link(&copy.join("linked")) && is_link(&other));
    assert_eq!(contents_names(&mine), BTreeSet::from(["romaji.tsv".into()]));
}

#[test]
fn a_copy_which_cannot_be_removed_goes_at_a_later_start() {
    let home = Home::moved("cleanup-held");
    let [copy] = home.copies().try_into().unwrap();
    let held = copy.join("special-characters");
    #[cfg(unix)]
    let hold = |on: bool| {
        use std::os::unix::fs::PermissionsExt;
        let mode = if on { 0o500 } else { 0o700 };
        fs::set_permissions(&held, fs::Permissions::from_mode(mode)).unwrap();
    };
    #[cfg(unix)]
    hold(true);
    #[cfg(windows)]
    let open = {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new().read(true).share_mode(0).open(held.join("greek.tsv")).unwrap()
    };
    let done = home.remove_copies().unwrap();
    assert_eq!(done.failed.len(), 1, "{done:?}");
    assert!(held.join("greek.tsv").exists());
    assert!(!copy.join(SETTINGS).exists());

    #[cfg(unix)]
    hold(false);
    #[cfg(windows)]
    drop(open);
    let done = home.remove_copies().unwrap();
    assert!(done.failed.is_empty(), "{done:?}");
    assert!(!copy.exists());
}

#[test]
fn old_and_new_processes_write_the_same_files() {
    let home = Home::new("processes");
    home.install();
    // A process of an old version keeps the paths it started with.
    let old = home.old();
    let running = Store::open(old.join(LEARNING), 0.0).unwrap();
    assert_eq!(home.places().migrate(), Outcome::Moved);
    let new = home.places().folder();
    learn(&old, "古い版");
    learn(&new, "新しい版");
    let seen: BTreeSet<String> = running.items().unwrap().into_iter().map(|item| item.surface).collect();
    let all = BTreeSet::from(["はじめ".into(), "古い版".into(), "新しい版".into()]);
    assert_eq!(seen, all);
    assert_eq!(learned(&new), all);
    words(&old, "古い版の語");
    assert_eq!(word(&new), "古い版の語");
    words(&new, "新しい版の語");
    assert_eq!(word(&old), "新しい版の語");
}

#[test]
fn a_move_that_stops_anywhere_keeps_input_and_finishes_later() {
    for swap in [true, false] {
        let mut steps = Vec::new();
        {
            let home = Home::new("steps");
            home.install();
            assert_eq!(
                home.run(swap, &mut |step| {
                    steps.push(step.to_owned());
                    false
                }),
                Outcome::Moved
            );
        }
        for name in ["listed", "linked", "mirrored", "verified", "backed up", "link made", "recorded", "absorbed"] {
            assert!(steps.iter().any(|step| step == name), "{name} of {steps:?}");
        }
        for (at, step) in steps.iter().enumerate() {
            println!("swap {swap}: stop {at} ({step})");
            let home = Home::new("stop");
            home.install();
            let before = contents(&home.old());
            let mut count = 0;
            let stopped = home.run(swap, &mut |_| {
                count += 1;
                count - 1 == at
            });
            assert_eq!(stopped, Outcome::Kept("interrupted".into()));
            // What a process that starts now gets
            let folder = home.places().folder();
            check_settings(&folder.join(SETTINGS)).unwrap();
            assert_eq!(learned(&folder), BTreeSet::from(["はじめ".into()]));
            assert_eq!(word(&folder), "とうろく");
            // An old process (while ~/.kakiume is there) and a new one go on writing.
            let mut expected = BTreeSet::from(["はじめ".into(), "新しい版".into()]);
            if home.old().join(SETTINGS).exists() {
                learn(&home.old(), "古い版");
                expected.insert("古い版".into());
            }
            learn(&folder, "新しい版");
            words(&folder, "途中の語");

            let outcome = home.run(swap, &mut |_| false);
            assert!(matches!(outcome, Outcome::Moved | Outcome::Nothing), "{step}: {outcome:?}");
            home.assert_moved();
            let new = home.new_folder();
            assert_eq!(learned(&new), expected, "{step}");
            assert_eq!(word(&new), "途中の語", "{step}");
            for (relative, content) in &before {
                assert_eq!(&fs::read(new.join(relative)).unwrap(), content, "{step}: {}", relative.display());
            }
            check_settings(&home.old().join(SETTINGS)).unwrap();
        }
    }
}

#[test]
fn a_history_and_a_word_list_replaced_while_moving_are_not_lost() {
    // Before the check: the move waits for the next run. After it: the old folder is taken in once it is aside.
    for at in ["mirrored", "backed up"] {
        for swap in [true, false] {
            let home = Home::new("replaced");
            home.install();
            let old = home.old();
            let merged = home.root.join("merged.tsv");
            fs::copy(old.join(LEARNING), &merged).unwrap();
            learn_in(&merged, "他のデバイス");
            let outcome = home.run(swap, &mut |step| {
                if step == at {
                    replace(&old.join(LEARNING), &fs::read(&merged).unwrap());
                    replace(&old.join("user_dictionary.tsv"), "# kakiume-user-dictionary 1\nよみ\t差し替え\t名詞\t\n".as_bytes());
                }
                false
            });
            if outcome != Outcome::Moved {
                assert_eq!(at, "mirrored", "{outcome:?}");
                assert!(is_folder(&old));
                assert_eq!(home.places().migrate(), Outcome::Moved);
            }
            home.assert_moved();
            let new = home.new_folder();
            assert_eq!(learned(&new), BTreeSet::from(["はじめ".into(), "他のデバイス".into()]), "{at}");
            assert_eq!(word(&new), "差し替え", "{at}");
        }
    }
}

#[test]
fn a_save_after_the_switch_stays() {
    let home = Home::new("saved");
    home.install();
    let new = home.new_folder();
    let outcome = home.run(true, &mut |step| {
        if step == "recorded" {
            std::thread::sleep(std::time::Duration::from_millis(50));
            words(&new, "移した後の語");
        }
        false
    });
    assert_eq!(outcome, Outcome::Moved);
    home.assert_moved();
    assert_eq!(word(&new), "移した後の語");
    assert_eq!(set_aside(&new, "user_dictionary.tsv").len(), 1);
}

#[test]
fn different_files_in_the_new_folder_are_set_aside() {
    let home = Home::new("different");
    home.install();
    let new = home.new_folder();
    fs::create_dir_all(new.join("logs")).unwrap();
    fs::write(new.join("romaji.tsv"), "other").unwrap();
    fs::write(new.join("final.tsv"), "N\tん\n").unwrap();
    learn(&new, "新しい場所");
    assert_eq!(home.places().migrate(), Outcome::Moved);
    home.assert_moved();
    assert_eq!(fs::read_to_string(new.join("romaji.tsv")).unwrap(), include_str!("../../examples/romaji.tsv"));
    let [aside] = set_aside(&new, "romaji.tsv").try_into().unwrap();
    assert_eq!(fs::read_to_string(new.join(aside)).unwrap(), "other");
    assert!(set_aside(&new, "final.tsv").is_empty());
    assert_eq!(learned(&new), BTreeSet::from(["はじめ".into(), "新しい場所".into()]));
}

#[test]
fn the_record_of_the_move_is_read_from_either_layout() {
    let home = Home::new("layout-record");
    home.install();
    let new = home.new_folder();
    fs::create_dir_all(new.join("app/local")).unwrap();
    assert_eq!(home.places().folder(), home.old());
    write_record(&home.places().app.unwrap()).unwrap();
    assert!(new.join("app/local/migration-state.json").is_file());
    assert!(!present(&new.join("local")));
    assert_eq!(home.places().folder(), new);
    // As a move of `local/` that has not finished leaves it
    fs::create_dir_all(new.join("local")).unwrap();
    fs::rename(new.join("app/local/migration-state.json"), new.join("local/migration-state.json")).unwrap();
    assert_eq!(home.places().folder(), new);
}

#[test]
fn what_a_folder_put_back_learned_joins_the_new_layout() {
    let home = Home::new("layout-merge");
    let new = home.new_folder();
    for folder in ["app", "user"] {
        fs::create_dir_all(new.join(folder)).unwrap();
    }
    assert_eq!(home.places().migrate(), Outcome::Nothing);
    assert!(new.join("app/local/migration-state.json").is_file());
    learn(&new.join("app"), "あと");
    // Settings and history put back into ~/.kakiume, as an earlier version would use them
    home.install();
    assert_eq!(home.places().migrate(), Outcome::Nothing);
    assert_eq!(learned(&new.join("app")), ["あと".to_owned(), "はじめ".to_owned()].into());
    assert!(!present(&new.join(LEARNING)));
}

#[test]
fn a_new_install_keeps_its_files_when_a_folder_appears() {
    let home = Home::new("appears");
    home.install();
    // The new folder is the one in use; ~/.kakiume has only files that something put there.
    let new = home.new_folder();
    fs::create_dir_all(&new).unwrap();
    fs::rename(home.old().join(SETTINGS), new.join(SETTINGS)).unwrap();
    fs::write(new.join("romaji.tsv"), include_str!("../../examples/romaji.tsv")).unwrap();
    fs::write(home.old().join("romaji.tsv"), "from dotfiles").unwrap();
    assert_eq!(home.places().folder(), new);
    assert_eq!(home.places().migrate(), Outcome::Moved);
    home.assert_moved();
    assert_eq!(fs::read_to_string(new.join("romaji.tsv")).unwrap(), include_str!("../../examples/romaji.tsv"));
    let [aside] = set_aside(&new, "romaji.tsv").try_into().unwrap();
    assert_eq!(fs::read_to_string(new.join(aside)).unwrap(), "from dotfiles");
    assert!(new.join("final.tsv").is_file());
}

#[test]
fn paths_that_still_work_after_the_move() {
    let home = Home::new("paths");
    home.install();
    let full = |name: &str| home.old().join(name).to_string_lossy().replace('\\', "/");
    home.settings(&format!(
        ", \"learning\": {{\"path\": \"~/.kakiume/learning.tsv\"}}, \"user_dictionary\": {{\"path\": \"{}\"}}, \
         \"conversion\": {{\"backend\": \"dictionary\", \"model\": \"models/model.gguf\"}}, \
         \"disabled_dictionaries\": [\"extra.kdict\", \"custom-dictionaries/mine.tsv\"]",
        full("user_dictionary.tsv")
    ));
    assert_eq!(home.places().migrate(), Outcome::Moved);
    home.assert_moved();
    check_settings(&home.new_folder().join(SETTINGS)).unwrap();
}

#[test]
fn a_path_that_would_name_another_file_keeps_the_folder() {
    let home = Home::new("outside");
    home.install();
    fs::create_dir_all(home.root.join("sync")).unwrap();
    for setting in [
        ", \"learning\": {\"path\": \"../sync/learning.tsv\"}",
        ", \"user_dictionary\": {\"path\": \"../sync/words.tsv\"}",
    ] {
        home.settings(setting);
        home.assert_stays("would change");
        // The new folder is left as it was.
        assert!(!home.new_folder().join(SETTINGS).exists());
        assert!(!home.new_folder().join("romaji.tsv").exists());
        assert!(!home.new_folder().join("dictionaries").exists());
    }
}

#[test]
fn broken_settings_keep_the_folder() {
    let home = Home::new("broken");
    home.install();
    fs::write(home.old().join(SETTINGS), "{").unwrap();
    home.assert_stays("cannot be loaded");
    home.settings("");
    assert_eq!(home.places().migrate(), Outcome::Moved);
}

#[test]
fn an_unreadable_record_keeps_the_folder() {
    let home = Home::new("record");
    home.install();
    let app = home.places().app.unwrap();
    fs::create_dir_all(app.local_dir()).unwrap();
    fs::write(app.migration_state_json(), "not json").unwrap();
    // Input goes on with the old folder.
    assert_eq!(home.places().folder(), home.old());
    assert!(matches!(home.places().migrate(), Outcome::Kept(_)));
    assert!(is_folder(&home.old()));
}

#[test]
fn another_data_root_keeps_the_folder() {
    let home = Home::new("override");
    home.install();
    let mut places = home.places();
    places.overridden = true;
    assert!(matches!(places.migrate(), Outcome::Kept(_)));
    assert!(is_folder(&home.old()));
}

#[test]
fn a_link_of_the_users_own_stays() {
    let home = Home::new("own-link");
    home.install();
    let dotfiles = home.root.join("dotfiles");
    fs::rename(home.old(), &dotfiles).unwrap();
    link_folder(&dotfiles, &home.old()).unwrap();
    assert_eq!(home.places().migrate(), Outcome::Kept("~/.kakiume is a link of its own".into()));
    assert!(links_to(&home.old(), &dotfiles));
    assert_eq!(home.places().folder(), home.old());
}

#[test]
fn a_folder_made_again_gives_its_history_to_the_new_one() {
    let home = Home::new("again");
    home.install();
    assert_eq!(home.places().migrate(), Outcome::Moved);
    let new = home.new_folder();
    // A folder with settings of its own is where the link was; an old process writes there.
    remove_link(&home.old()).unwrap();
    fs::create_dir(home.old()).unwrap();
    home.settings("");
    fs::write(home.old().join("romaji.tsv"), "from dotfiles").unwrap();
    learn(&home.old(), "作り直し");
    Store::open(home.old().join(LEARNING), 0.0).unwrap().clear().unwrap();
    learn(&home.old(), "クリアの後");
    assert_eq!(home.places().folder(), new);
    for _ in 0..2 {
        assert_eq!(home.places().migrate(), Outcome::Nothing);
    }
    assert!(is_folder(&home.old()));
    // Clearing the other history does not clear this one.
    let all = BTreeSet::from(["はじめ".into(), "作り直し".into(), "クリアの後".into()]);
    assert_eq!(learned(&new), all);
    assert_eq!(fs::read_to_string(new.join("romaji.tsv")).unwrap(), include_str!("../../examples/romaji.tsv"));
    // Running again adds nothing.
    let size = fs::metadata(new.join(LEARNING)).unwrap().len();
    home.places().migrate();
    assert_eq!(fs::metadata(new.join(LEARNING)).unwrap().len(), size);
}

/// What dotfiles from before the move leave after it: a folder without settings where the link was. An old
/// process has written there.
fn replace_the_link(home: &Home) {
    remove_link(&home.old()).unwrap();
    fs::create_dir(home.old()).unwrap();
    fs::write(home.old().join("romaji.tsv"), "from dotfiles").unwrap();
    words(&home.old(), "配布の語");
    learn(&home.old(), "作り直し");
}

fn assert_relinked(home: &Home) {
    home.assert_moved();
    let new = home.new_folder();
    // What a version before the move reads is whole again.
    check_settings(&home.old().join(SETTINGS)).unwrap();
    assert_eq!(fs::read_to_string(new.join("romaji.tsv")).unwrap(), include_str!("../../examples/romaji.tsv"));
    assert_eq!(learned(&new), BTreeSet::from(["はじめ".into(), "作り直し".into()]));
    assert_eq!(word(&new), "とうろく配布の語");
    let kept: Vec<PathBuf> = fs::read_dir(home.places().app.unwrap().local_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("replaced-"))
        .collect();
    let [kept] = kept.try_into().unwrap();
    assert_eq!(fs::read_to_string(kept.join("romaji.tsv")).unwrap(), "from dotfiles");
}

#[test]
fn a_folder_without_settings_makes_way_for_the_link() {
    for swap in [true, false] {
        let home = Home::new("relink");
        home.install();
        assert_eq!(home.places().migrate(), Outcome::Moved);
        replace_the_link(&home);
        assert_eq!(home.places().folder(), home.new_folder());
        assert_eq!(home.run(swap, &mut |_| false), Outcome::Moved);
        assert_relinked(&home);
        assert_eq!(home.places().migrate(), Outcome::Nothing);
    }
}

#[test]
fn a_stopped_relink_is_finished_by_the_next_run() {
    for swap in [true, false] {
        for at in ["replaced folder moved", "relinked", "replaced folder merged"] {
            // One swap of the names has nothing in between.
            if at == "replaced folder moved" && swap && cfg!(target_os = "linux") {
                continue;
            }
            let home = Home::new("relink-stop");
            home.install();
            assert_eq!(home.places().migrate(), Outcome::Moved);
            replace_the_link(&home);
            assert_eq!(home.run(swap, &mut |step| step == at), Outcome::Kept("interrupted".into()), "{at}");
            assert_eq!(home.places().folder(), home.new_folder());
            check_settings(&home.new_folder().join(SETTINGS)).unwrap();
            home.places().migrate();
            assert_relinked(&home);
        }
    }
}

#[test]
fn a_resumed_move_decides_as_the_first_run_did() {
    let home = Home::new("resume");
    home.install();
    let old = home.old();
    let stopped = home.run(true, &mut |step| {
        if step == "backed up" {
            replace(&old.join("user_dictionary.tsv"), "# kakiume-user-dictionary 1\nよみ\t差し替え\t名詞\t\n".as_bytes());
        }
        step == "recorded"
    });
    assert_eq!(stopped, Outcome::Kept("interrupted".into()));
    // A run that stops while it takes in the old folder may have taken in the settings already.
    fs::remove_file(home.root.join(ASIDE).join(SETTINGS)).unwrap();
    assert_eq!(home.places().migrate(), Outcome::Moved);
    home.assert_moved();
    assert_eq!(word(&home.new_folder()), "差し替え");
}

#[test]
fn files_deleted_between_two_runs_do_not_come_back() {
    let home = Home::new("deleted");
    home.install();
    let stopped = home.run(true, &mut |step| step == "mirrored");
    assert_eq!(stopped, Outcome::Kept("interrupted".into()));
    fs::remove_file(home.old().join("dictionaries/extra.kdict")).unwrap();
    assert_eq!(home.places().migrate(), Outcome::Moved);
    home.assert_moved();
    assert!(!home.new_folder().join("dictionaries/extra.kdict").exists());
}

#[test]
fn a_journal_merge_keeps_every_line_once() {
    let home = Home::new("journal");
    let (into, from) = (home.root.join("mode_learning.tsv"), home.root.join("other.tsv"));
    fs::write(&from, "# kakiume-mode-learning 1\nM\t1\nM\t2\nM\t3 half").unwrap();
    merge_journal(&into, &from).unwrap();
    assert_eq!(fs::read_to_string(&into).unwrap(), "# kakiume-mode-learning 1\nM\t1\nM\t2\n");
    fs::write(&into, "# kakiume-mode-learning 1\nM\t2\nM\t9").unwrap();
    merge_journal(&into, &from).unwrap();
    assert_eq!(fs::read_to_string(&into).unwrap(), "# kakiume-mode-learning 1\nM\t2\nM\t9\nM\t1\n");
}

#[cfg(unix)]
#[test]
fn links_in_the_folder_lead_to_the_same_files() {
    use std::os::unix::fs::symlink;
    let home = Home::new("links");
    home.install();
    let old = home.old();
    let outside = home.root.join("dotfiles");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("outside.tsv"), "outside").unwrap();
    symlink("romaji.tsv", old.join("inside.tsv")).unwrap();
    symlink("../dotfiles/outside.tsv", old.join("outside.tsv")).unwrap();
    symlink(&outside, old.join("outside-folder")).unwrap();
    symlink(old.join("final.tsv"), old.join("full.tsv")).unwrap();
    symlink("../nothing/here", old.join("dangling")).unwrap();
    assert_eq!(home.places().migrate(), Outcome::Moved);
    home.assert_moved();
    let new = home.new_folder();
    for name in ["inside.tsv", "outside.tsv", "outside-folder", "full.tsv", "dangling"] {
        assert!(is_link(&new.join(name)), "{name}");
    }
    assert!(same(&new.join("inside.tsv"), &new.join("romaji.tsv")));
    assert!(same(&new.join("full.tsv"), &new.join("final.tsv")));
    assert_eq!(fs::read_link(new.join("inside.tsv")).unwrap(), Path::new("romaji.tsv"));
    // A full path into the old folder now names the new one, so it does not depend on the old link.
    assert_eq!(fs::read_link(new.join("full.tsv")).unwrap(), physical(&new).join("final.tsv"));
    assert_eq!(fs::read_to_string(new.join("outside.tsv")).unwrap(), "outside");
    assert!(same(&new.join("outside-folder"), &outside));
    assert_eq!(fs::read_link(new.join("dangling")).unwrap(), physical(&home.root).join("nothing/here"));
}

#[cfg(unix)]
#[test]
fn the_new_folder_inside_the_old_one_keeps_it() {
    let home = Home::new("same");
    home.install();
    fs::create_dir_all(home.root.join(".3pino-works")).unwrap();
    std::os::unix::fs::symlink(home.old(), home.new_folder()).unwrap();
    assert!(matches!(home.places().migrate(), Outcome::Kept(_)));
    assert!(is_folder(&home.old()));
    assert!(home.old().join(SETTINGS).is_file());
}

#[cfg(unix)]
#[test]
fn moving_is_no_change_of_the_settings() {
    let home = Home::new("stamp");
    home.install();
    let before = change_time(&home.old().join(SETTINGS)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(home.places().migrate(), Outcome::Moved);
    let settings = home.new_folder().join(SETTINGS);
    assert_eq!(change_time(&settings).unwrap(), before);
    // A change after it counts.
    replace(&settings, b"{}");
    assert!(change_time(&settings).unwrap() > before);
}

/// llama.cpp keeps the model mapped in every process that has used it; a process may also have a file open.
/// Windows cannot rename a folder then, or can: either way nothing is lost.
#[cfg(windows)]
#[test]
fn a_mapped_model_and_an_open_file_lose_nothing() {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    extern "system" {
        fn CreateFileMappingW(file: *mut c_void, attributes: *mut c_void, protect: u32, high: u32, low: u32, name: *const u16) -> *mut c_void;
        fn MapViewOfFile(mapping: *mut c_void, access: u32, high: u32, low: u32, bytes: usize) -> *mut c_void;
        fn UnmapViewOfFile(address: *const c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const PAGE_READONLY: u32 = 2;
    const FILE_MAP_READ: u32 = 4;
    for mapped in [true, false] {
        let home = Home::new("in-use");
        home.install();
        let before = contents(&home.old());
        let file = fs::File::open(home.old().join("models/model.gguf")).unwrap();
        let view = if mapped {
            // SAFETY: a read-only view of an open file; the handles are closed as llama.cpp closes them.
            let view = unsafe {
                let mapping = CreateFileMappingW(file.as_raw_handle().cast(), std::ptr::null_mut(), PAGE_READONLY, 0, 0, std::ptr::null());
                assert!(!mapping.is_null());
                let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
                CloseHandle(mapping);
                view
            };
            assert!(!view.is_null());
            Some(view)
        } else {
            None
        };
        let open = (!mapped).then_some(file);
        let outcome = home.places().migrate();
        println!("{}: {outcome:?}", if mapped { "mapped model" } else { "open file" });
        if outcome != Outcome::Moved {
            assert!(matches!(outcome, Outcome::Kept(_)), "{outcome:?}");
            assert!(is_folder(&home.old()));
            assert_eq!(home.places().folder(), home.old());
            assert_eq!(contents(&home.old()), before);
        }
        learn(&home.places().folder(), "使用中");
        drop(open);
        if let Some(view) = view {
            // SAFETY: the view made above, not used since.
            unsafe { UnmapViewOfFile(view) };
        }
        let again = home.places().migrate();
        assert!(matches!(again, Outcome::Moved | Outcome::Nothing), "{again:?}");
        home.assert_moved();
        assert_eq!(learned(&home.new_folder()), BTreeSet::from(["はじめ".into(), "使用中".into()]));
    }
}
