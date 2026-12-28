//! Makes the running input method take what the tool saved or what an update installed: Linux reads the settings and
//! loads the addon when fcitx5 starts, so fcitx5 is restarted; Windows does both when the application that types
//! starts, which the tool cannot do for them. Also tells whether fcitx5 still runs from before an update or a change
//! of settings.jsonc.

/// What a reload did.
#[derive(serde::Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux restarts anything
pub enum Reloaded {
    /// fcitx5 was restarted, or none was running (it takes the new files when it starts).
    Done,
    /// Not done: the applications (Windows) or fcitx5 (no way from here) must be restarted by hand.
    Manual,
}

/// Why a reload failed.
#[derive(PartialEq, Eq, Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux restarts anything
pub enum Failure {
    /// KWin's virtual keyboard was switched off and KWin did not say it is on again.
    KeyboardOff(String),
    /// No new fcitx5 that can type came up.
    NotStarted,
    /// KWin or fcitx5 could not be asked.
    Other(String),
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl Failure {
    /// What the screen says.
    fn japanese(&self) -> &'static str {
        match self {
            Self::KeyboardOff(_) => "仮想キーボードがオフのままです",
            Self::NotStarted => "fcitx5 が起動しません",
            Self::Other(_) => "fcitx5 を操作できません",
        }
    }
}

/// Exit codes of `kakiume-tool --reload-ime` ([`reload_from_command_line`]), which Pinohub reads, and the tool from its
/// own child process. 2 is the usage error: what a version without the option answers.
const EXIT_DONE: i32 = 0;
const EXIT_FAILED: i32 = 1;
const EXIT_MANUAL: i32 = 3;
const EXIT_KEYBOARD_OFF: i32 = 4;
const EXIT_NOT_STARTED: i32 = 5;

/// The exit code of a reload, and what goes to standard error.
fn report(reloaded: &Result<Reloaded, Failure>) -> (i32, Option<String>) {
    match reloaded {
        Ok(Reloaded::Done) => (EXIT_DONE, None),
        Ok(Reloaded::Manual) => (
            EXIT_MANUAL,
            Some("restart the input method by hand (on Windows, the applications you type into)".into()),
        ),
        Err(Failure::KeyboardOff(why)) => (EXIT_KEYBOARD_OFF, Some(format!("KWin's virtual keyboard may still be off: {why}"))),
        Err(Failure::NotStarted) => (EXIT_NOT_STARTED, Some("fcitx5 did not start again".into())),
        Err(Failure::Other(why)) => (EXIT_FAILED, Some(why.clone())),
    }
}

// Async, on its own thread: it waits for fcitx5 to come back, which must not stop the window.
#[tauri::command]
pub async fn reload_ime() -> Result<Reloaded, String> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "linux")]
        return linux::reload_in_child().map_err(|failure| failure.japanese().to_owned());
        #[cfg(not(target_os = "linux"))]
        Ok(Reloaded::Manual)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Whether a Kakiume that an update has replaced still runs: it would not find files that move now.
pub fn old_version_running() -> bool {
    #[cfg(target_os = "linux")]
    return linux::old_version_running();
    #[cfg(windows)]
    return kakiume_core::layout_move::old_version_loaded();
    #[cfg(not(any(target_os = "linux", windows)))]
    false
}

/// Whether fcitx5 still runs Kakiume as it was before an update replaced its files or before settings.jsonc changed:
/// a name of that change, `None` when it is up to date.
#[tauri::command]
pub async fn ime_stale() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| -> Option<String> {
        #[cfg(target_os = "linux")]
        return linux::stale();
        #[cfg(not(target_os = "linux"))]
        None
    })
    .await
    .unwrap_or_default()
}

/// At the tool's start: a reload that was cut off may have left KWin's virtual keyboard off.
pub fn restore_at_start() {
    #[cfg(target_os = "linux")]
    std::thread::spawn(linux::restore);
}

/// `kakiume-tool --reload-ime`: the reload with no window; the exit code says what happened.
pub fn reload_from_command_line() -> i32 {
    #[cfg(target_os = "linux")]
    let reloaded = linux::reload();
    #[cfg(not(target_os = "linux"))]
    let reloaded: Result<Reloaded, Failure> = Ok(Reloaded::Manual);
    let (code, said) = report(&reloaded);
    if let Some(said) = said {
        eprintln!("{said}");
    }
    code
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Failure, Reloaded, EXIT_DONE, EXIT_KEYBOARD_OFF, EXIT_MANUAL, EXIT_NOT_STARTED};
    use std::fs::File;
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    const KWIN: [&str; 3] = ["org.kde.KWin", "/VirtualKeyboard", "org.kde.kwin.VirtualKeyboard"];
    const FCITX: [&str; 3] = ["org.fcitx.Fcitx5", "/controller", "org.fcitx.Fcitx.Controller1"];
    /// How long KWin's virtual keyboard stays off.
    const OFF: Duration = Duration::from_millis(1500);
    /// How often the running fcitx5 is looked for.
    const POLL: Duration = Duration::from_millis(200);
    /// The polls a new fcitx5 has to come up (10 s), and an ended one to go (5 s).
    const COMEBACK: u32 = 50;
    const GONE: u32 = 25;

    fn busctl(args: &[&str]) -> Result<String, String> {
        let output = Command::new("busctl")
            .arg("--user")
            .args(args)
            .output()
            .map_err(|error| format!("busctl: {error}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }

    fn kwin_property(name: &str) -> Result<bool, String> {
        let [service, object, interface] = KWIN;
        busctl(&["get-property", service, object, interface, name]).map(|value| value == "b true")
    }

    /// Calls fcitx5. Never starts one, which D-Bus activation would do.
    fn fcitx(method: &str) -> Result<String, String> {
        let [service, object, interface] = FCITX;
        busctl(&["--auto-start=no", "call", service, object, interface, method])
    }

    /// A file of this computer's state (`local/` of `~/.3pino-works/kakiume`, where it is now).
    fn local_file(name: &str) -> Option<PathBuf> {
        let app = tauri_kit::app_paths::WorksHome::resolve().ok()?.app("kakiume").ok()?;
        Some(kakiume_core::layout::app_path(app.root(), "local").join(name))
    }

    /// The file `name` of `local/` in either layout: it may have been written before a move.
    fn local_files(name: &str) -> Vec<PathBuf> {
        let app = tauri_kit::app_paths::WorksHome::resolve().ok().and_then(|home| home.app("kakiume").ok());
        app.map_or_else(Vec::new, |app| {
            kakiume_core::layout::places(app.root(), Path::new("local").join(name)).into()
        })
    }

    /// Left while the virtual keyboard is off ([`switch_off`]).
    const MARK: &str = "virtual-keyboard-off";

    /// A running fcitx5 of this user.
    struct Fcitx {
        pid: u32,
        /// The compositor started it and gave it the connection that types (`WAYLAND_SOCKET`, or KWin is its parent).
        bound: bool,
    }

    fn read(path: impl AsRef<Path>) -> String {
        std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default()
    }

    /// The value of a line of `/proc/<pid>/status` (`PPid:\t2171`).
    fn status_value<'a>(status: &'a str, name: &str) -> Option<&'a str> {
        status.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':')).map(str::trim)
    }

    fn started_by_compositor(environ: &str, parent: &str) -> bool {
        // KWin passes the connection in WAYLAND_SOCKET (fcitx5 reads the same variable to refuse to restart itself)
        parent.starts_with("kwin_wayland") || environ.split('\0').any(|variable| variable.starts_with("WAYLAND_SOCKET="))
    }

    fn running() -> Vec<Fcitx> {
        let (Ok(own), Ok(entries)) = (std::fs::metadata("/proc/self"), std::fs::read_dir("/proc")) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                let dir = entry.path();
                if read(dir.join("comm")).trim_end() != "fcitx5" || entry.metadata().ok()?.uid() != own.uid() {
                    return None;
                }
                let status = read(dir.join("status"));
                // A zombie has ended
                if status_value(&status, "State").is_some_and(|state| state.starts_with('Z')) {
                    return None;
                }
                let parent = status_value(&status, "PPid").map(|ppid| read(format!("/proc/{ppid}/comm"))).unwrap_or_default();
                Some(Fcitx { pid, bound: started_by_compositor(&read(dir.join("environ")), &parent) })
            })
            .collect()
    }

    /// What a reload asks of the desktop ([`System`]; a script in the tests).
    trait Desktop {
        fn running(&mut self) -> Vec<Fcitx>;
        /// The switch of KWin's virtual keyboard.
        fn kwin_enabled(&mut self) -> Result<bool, String>;
        /// Whether a virtual keyboard is chosen in KDE's settings at all (not 「なし」).
        fn kwin_available(&mut self) -> Result<bool, String>;
        fn set_kwin_enabled(&mut self, on: bool) -> Result<(), String>;
        /// fcitx5's answer to `CanRestart`; `None` when it does not answer.
        fn can_restart(&mut self) -> Option<bool>;
        fn exit_fcitx(&mut self);
        fn restart_fcitx(&mut self) -> Result<(), String>;
        fn marked(&mut self) -> bool;
        fn set_mark(&mut self, off: bool);
        fn sleep(&mut self, time: Duration);
    }

    struct System;

    impl Desktop for System {
        fn running(&mut self) -> Vec<Fcitx> {
            running()
        }

        fn kwin_enabled(&mut self) -> Result<bool, String> {
            kwin_property("enabled")
        }

        fn kwin_available(&mut self) -> Result<bool, String> {
            kwin_property("available")
        }

        fn set_kwin_enabled(&mut self, on: bool) -> Result<(), String> {
            let [service, object, interface] = KWIN;
            busctl(&["set-property", service, object, interface, "enabled", "b", if on { "true" } else { "false" }]).map(|_| ())
        }

        fn can_restart(&mut self) -> Option<bool> {
            match fcitx("CanRestart").as_deref() {
                Ok("b true") => Some(true),
                Ok("b false") => Some(false),
                _ => None,
            }
        }

        fn exit_fcitx(&mut self) {
            // Whether it went is seen from the processes
            let _ = fcitx("Exit");
        }

        fn restart_fcitx(&mut self) -> Result<(), String> {
            fcitx("Restart").map(|_| ())
        }

        fn marked(&mut self) -> bool {
            local_files(MARK).iter().any(|path| path.exists())
        }

        fn set_mark(&mut self, off: bool) {
            let Some(path) = local_file(MARK) else { return };
            if off {
                let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, ""));
                if written.is_err() {
                    kakiume_core::diag::warn("fcitx5 reload: the mark of the switched-off keyboard is not written");
                }
            } else {
                for path in local_files(MARK) {
                    let _ = std::fs::remove_file(path);
                }
            }
        }

        fn sleep(&mut self, time: Duration) {
            std::thread::sleep(time);
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Way {
        /// No fcitx5 runs: nothing holds the old files.
        Nothing,
        /// Switch KWin's virtual keyboard off and on: KWin then starts fcitx5 again and connects it.
        Kwin,
        /// fcitx5 restarts itself (X11, GNOME, sway).
        Restart,
        /// No way from here.
        Manual,
    }

    /// How to restart the fcitx5 that runs. KWin and fcitx5 are asked only when the answer matters.
    fn way(running: &[Fcitx], desktop: &mut impl Desktop) -> Way {
        if running.is_empty() {
            return Way::Nothing;
        }
        // A fcitx5 that a compositor connected to cannot restart itself (`CanRestart` is false): KWin connects its own
        // child, or with Fcitx 5 Wayland Launcher a fcitx5 that is not its child
        let can_restart = if running.iter().any(|fcitx| fcitx.bound) { Some(false) } else { desktop.can_restart() };
        match can_restart {
            Some(true) => Way::Restart,
            // With the virtual keyboard off, switching it would turn on what the user turned off
            Some(false) if desktop.kwin_enabled() == Ok(true) => Way::Kwin,
            _ => Way::Manual,
        }
    }

    /// Switches KWin's virtual keyboard on, asked again until KWin says it is on.
    fn switch_on(desktop: &mut impl Desktop) -> Result<(), Failure> {
        let mut last = String::from("it stayed off");
        for attempt in 0..5 {
            if attempt > 0 {
                desktop.sleep(Duration::from_secs(1));
            }
            if let Err(error) = desktop.set_kwin_enabled(true) {
                last = error;
            }
            match desktop.kwin_enabled() {
                Ok(true) => {
                    desktop.set_mark(false);
                    return Ok(());
                }
                Ok(false) => {}
                Err(error) => last = error,
            }
        }
        Err(Failure::KeyboardOff(last))
    }

    /// Switches KWin's virtual keyboard off. KWin writes the switch into kwinrc, so a keyboard left off stays off after
    /// the next login too: it is marked until it is on again, and a later run switches it on when this one was cut off
    /// ([`restore_keyboard`]).
    fn switch_off(desktop: &mut impl Desktop) -> Result<(), Failure> {
        desktop.set_mark(true);
        if let Err(error) = desktop.set_kwin_enabled(false) {
            // It may have gone off all the same: on again, and fcitx5 is left as it is
            switch_on(desktop)?;
            return Err(Failure::Other(error));
        }
        desktop.sleep(OFF);
        Ok(())
    }

    /// Ends the fcitx5 that runs, if any, and waits until it is gone.
    fn exit_running(desktop: &mut impl Desktop) {
        if desktop.running().is_empty() {
            return;
        }
        desktop.exit_fcitx();
        for _ in 0..GONE {
            if desktop.running().is_empty() {
                break;
            }
            desktop.sleep(POLL);
        }
    }

    /// The fcitx5 that came up after the virtual keyboard was switched on.
    #[derive(Debug, PartialEq, Eq)]
    enum Up {
        Connected,
        /// Running, but not connected to KWin: it cannot type in Wayland applications.
        Unconnected,
        Nothing,
    }

    /// Waits until KWin has connected a new fcitx5 (`CanRestart` is false then). With Fcitx 5 Wayland Launcher fcitx5 is
    /// up a second or so before it is connected, so it counts as unconnected only at the end.
    fn wait_for_connected(desktop: &mut impl Desktop, old: &[u32]) -> Up {
        let mut up = Up::Nothing;
        for _ in 0..COMEBACK {
            let now = desktop.running();
            if !now.is_empty() && !now.iter().any(|fcitx| old.contains(&fcitx.pid)) {
                match desktop.can_restart() {
                    Some(false) => return Up::Connected,
                    Some(true) => up = Up::Unconnected,
                    // It does not answer over D-Bus: KWin's own child is connected all the same
                    None if now.iter().any(|fcitx| fcitx.bound) => up = Up::Connected,
                    None => {}
                }
            }
            desktop.sleep(POLL);
        }
        up
    }

    /// With the virtual keyboard off: switches it on and waits until KWin has connected a new fcitx5. First ends a fcitx5
    /// that is still there, which would keep KWin's from starting: one that keeps running without its connection
    /// (`fcitx5 -k`), or one D-Bus started meanwhile (`fcitx5-remote`). When one got there first all the same, off and on
    /// once more.
    fn start_through_kwin(desktop: &mut impl Desktop, old: &[u32]) -> Result<(), Failure> {
        for retried in [false, true] {
            exit_running(desktop);
            switch_on(desktop)?;
            match wait_for_connected(desktop, old) {
                Up::Connected => return Ok(()),
                Up::Unconnected if !retried => switch_off(desktop)?,
                _ => break,
            }
        }
        Err(Failure::NotStarted)
    }

    /// Waits until the processes of `old` are gone and a new fcitx5 is there (`Restart` starts it).
    fn wait_for_new(desktop: &mut impl Desktop, old: &[u32]) -> Result<Reloaded, Failure> {
        let mut old_left = false;
        for _ in 0..COMEBACK {
            let now = desktop.running();
            old_left = now.iter().any(|fcitx| old.contains(&fcitx.pid));
            if !old_left && !now.is_empty() {
                return Ok(Reloaded::Done);
            }
            desktop.sleep(POLL);
        }
        if old_left {
            Ok(Reloaded::Manual)
        } else {
            Err(Failure::NotStarted)
        }
    }

    /// A reload cut off while the virtual keyboard was off (a logout, a kill) left it off: switches it on again and
    /// starts fcitx5, unless the user has chosen no virtual keyboard (「なし」) since. `true` when it did.
    fn restore_keyboard(desktop: &mut impl Desktop) -> Result<bool, Failure> {
        if !desktop.marked() {
            return Ok(false);
        }
        match desktop.kwin_enabled() {
            Ok(false) if desktop.kwin_available() != Ok(false) => start_through_kwin(desktop, &[]).map(|()| true),
            // It is on again (the user, or KWin), or there is nothing to switch on
            Ok(_) => {
                desktop.set_mark(false);
                Ok(false)
            }
            // Not in a KDE session now: another time
            Err(_) => Ok(false),
        }
    }

    fn reload_with(desktop: &mut impl Desktop) -> (Way, Result<Reloaded, Failure>) {
        // Switched on again, KWin starts fcitx5 with the files as they are now: nothing more to restart
        match restore_keyboard(desktop) {
            Ok(true) => return (Way::Kwin, Ok(Reloaded::Done)),
            Err(failure) => return (Way::Kwin, Err(failure)),
            Ok(false) => {}
        }
        let before = desktop.running();
        let old: Vec<u32> = before.iter().map(|fcitx| fcitx.pid).collect();
        let how = way(&before, desktop);
        let reloaded = match how {
            Way::Nothing => Ok(Reloaded::Done),
            Way::Manual => Ok(Reloaded::Manual),
            Way::Kwin => switch_off(desktop)
                .and_then(|()| start_through_kwin(desktop, &old))
                .map(|()| Reloaded::Done),
            Way::Restart => match desktop.restart_fcitx() {
                Ok(()) => wait_for_new(desktop, &old),
                Err(error) => Err(Failure::Other(error)),
            },
        };
        (how, reloaded)
    }

    /// One reload at a time (the tool and Pinohub can ask at once). The lock goes with the process.
    fn lock() -> Option<File> {
        let path = local_file("reload.lock")?;
        std::fs::create_dir_all(path.parent()?).ok()?;
        let file = File::options().create(true).write(true).truncate(false).open(path).ok()?;
        file.lock().ok()?;
        Some(file)
    }

    /// Restarts the running fcitx5. KDE Plasma (Wayland): KWin connects fcitx5 to type, so a fcitx5 that restarts itself,
    /// or one started by hand, could not; KWin starts it again when its virtual keyboard is switched off and on.
    /// Elsewhere fcitx5 restarts itself. `fcitx5-remote -r` is not enough: it only reads fcitx5's own settings again, and
    /// neither the addon nor its settings.
    pub fn reload() -> Result<Reloaded, Failure> {
        let _lock = lock();
        let (how, reloaded) = reload_with(&mut System);
        // This log takes no error messages (kakiume_core::diag)
        let result = match reloaded {
            Ok(Reloaded::Done) => "done",
            Ok(Reloaded::Manual) => "manual",
            Err(_) => "failed",
        };
        kakiume_core::diag::info(&format!("fcitx5 reload: {how:?}, {result}"));
        reloaded
    }

    /// At the tool's start ([`restore_keyboard`]).
    pub fn restore() {
        if !System.marked() {
            return;
        }
        // After a reload that runs now, which takes the mark away itself
        let _lock = lock();
        match restore_keyboard(&mut System) {
            Ok(true) => kakiume_core::diag::info("fcitx5 reload: the virtual keyboard left off is on again"),
            Ok(false) => {}
            Err(_) => kakiume_core::diag::warn("fcitx5 reload: the virtual keyboard left off is not switched on"),
        }
    }

    /// What the exit code of `--reload-ime` says (the child of [`reload_in_child`]).
    fn outcome(code: Option<i32>) -> Result<Reloaded, Failure> {
        match code {
            Some(EXIT_DONE) => Ok(Reloaded::Done),
            Some(EXIT_MANUAL) => Ok(Reloaded::Manual),
            Some(EXIT_KEYBOARD_OFF) => Err(Failure::KeyboardOff("see the child process".into())),
            Some(EXIT_NOT_STARTED) => Err(Failure::NotStarted),
            code => Err(Failure::Other(format!("--reload-ime ended with {code:?}"))),
        }
    }

    /// [`reload`] in a process of its own (this program with `--reload-ime`): closing the window in the middle does not
    /// stop it half way.
    pub fn reload_in_child() -> Result<Reloaded, Failure> {
        // /proc/self/exe is this program even after an update replaced its file
        let status = Command::new("/proc/self/exe")
            .arg(crate::options::RELOAD_IME)
            .process_group(0)
            .status()
            .map_err(|error| Failure::Other(error.to_string()))?;
        outcome(status.code())
    }

    /// The lines of `/proc/<pid>/maps` of Kakiume's libraries (`kakiume.so`, `libkakiume_core.so`): for each, whether
    /// its file was deleted or replaced.
    fn kakiume_libraries(maps: &str) -> impl Iterator<Item = bool> + '_ {
        maps.lines().filter_map(|line| {
            let (path, deleted) = match line.strip_suffix(" (deleted)") {
                Some(path) => (path, true),
                None => (line, false),
            };
            let name = path.rsplit('/').next()?;
            (name.contains("kakiume") && name.contains(".so")).then_some(deleted)
        })
    }

    fn old_libraries(maps: &str) -> bool {
        kakiume_libraries(maps).any(|deleted| deleted)
    }

    /// When a process started: `starttime` in its `/proc/<pid>/stat` counts from the boot, as `/proc/uptime` does.
    fn started_at(stat: &str, uptime: &str, now: SystemTime) -> Option<SystemTime> {
        // The unit of the times in /proc (USER_HZ)
        const TICKS: f64 = 100.0;
        // The 22nd field; the name before it, in parentheses, may hold spaces
        let ticks: f64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
        let uptime: f64 = uptime.split_whitespace().next()?.parse().ok()?;
        now.checked_sub(Duration::try_from_secs_f64(uptime - ticks / TICKS).ok()?)
    }

    /// When a file was last written or put in place (a file renamed over it keeps its own older modification time).
    /// The move of the data folder is not counted.
    fn changed_at(path: &Path) -> Option<SystemTime> {
        kakiume_core::data_dir::change_time(path)
    }

    /// What a running fcitx5 has not taken yet, from each one's maps and start: the libraries an update replaced, or
    /// settings.jsonc, which Kakiume reads once in each fcitx5.
    fn outdated(fcitx5: &[(String, Option<SystemTime>)], settings: Option<&Path>) -> Option<String> {
        if fcitx5.iter().any(|(maps, _)| old_libraries(maps)) {
            return Some("libraries".into());
        }
        let settings = settings?;
        let changed = changed_at(settings)?;
        // One that has not loaded Kakiume yet reads the file when it does
        let read_before = fcitx5
            .iter()
            .any(|(maps, started)| kakiume_libraries(maps).next().is_some() && started.is_some_and(|started| changed > started));
        // Restarted on settings it cannot load (a mistake, a file half written), Kakiume takes no input: the fcitx5
        // that runs keeps the settings it has until the file is fixed
        (read_before && kakiume_core::check_settings(settings).is_ok())
            .then(|| format!("settings {:?}", changed.duration_since(UNIX_EPOCH).unwrap_or_default()))
    }

    /// Whether a fcitx5 has a replaced library of Kakiume, or a replaced tool still runs. What cannot be told counts
    /// as old.
    pub fn old_version_running() -> bool {
        running().iter().any(|fcitx| {
            std::fs::read_to_string(format!("/proc/{}/maps", fcitx.pid)).map_or(true, |maps| old_libraries(&maps))
        }) || std::fs::read_dir("/proc").map_or(true, |processes| {
            processes
                .flatten()
                .filter_map(|process| std::fs::read_link(process.path().join("exe")).ok())
                .any(|program| old_tool(&program))
        })
    }

    /// The program of a process as `/proc/<pid>/exe` names it.
    fn old_tool(program: &Path) -> bool {
        let name = program.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        name.starts_with("kakiume-tool") && name.ends_with(" (deleted)")
    }

    /// [`outdated`] of the running fcitx5: what is left when it was not restarted after an update (`dpkg -i` from a
    /// terminal, or a restart that failed), or after settings.jsonc was edited.
    pub fn stale() -> Option<String> {
        // Not while a reload runs, when the old fcitx5 is still there
        let _lock = lock();
        let fcitx5: Vec<_> = running()
            .iter()
            .map(|fcitx| {
                let process = format!("/proc/{}", fcitx.pid);
                let started = started_at(&read(format!("{process}/stat")), &read("/proc/uptime"), SystemTime::now());
                (read(format!("{process}/maps")), started)
            })
            .collect();
        // The file fcitx5 reads, whatever `--settings` this tool got
        outdated(&fcitx5, kakiume_core::default_path().ok().as_deref())
    }

    #[cfg(test)]
    mod tests {
        use super::super::report;
        use super::*;

        /// A fcitx5 of the script.
        #[derive(Clone, Copy)]
        struct Proc {
            pid: u32,
            bound: bool,
            /// The polls until KWin's connection is there (0: connected); `None`: not connected to KWin.
            connects_in: Option<u32>,
        }

        enum Restarts {
            Works,
            DoesNothing,
            EndsOnly,
        }

        /// A desktop as a script: KWin's virtual keyboard starting fcitx5, and what can go wrong.
        struct Fake {
            /// The first one has the D-Bus name.
            running: Vec<Proc>,
            enabled: bool,
            available: bool,
            marked: bool,
            /// KWin starts fcitx5 itself (else through Fcitx 5 Wayland Launcher).
            child: bool,
            /// The polls until the Launcher has passed the connection.
            connect_delay: u32,
            /// fcitx5 does not end when KWin takes the connection away (`fcitx5 -k`).
            keeps_running: bool,
            /// KWin starts no fcitx5.
            no_start: bool,
            /// `fcitx5-remote` runs while the keyboard is off.
            remote_while_off: bool,
            /// D-Bus starts an unconnected fcitx5 right before KWin's, this many times.
            races: u32,
            off_fails: bool,
            on_failures: u32,
            restarts: Restarts,
            next_pid: u32,
            done: Vec<&'static str>,
        }

        impl Fake {
            /// KDE Plasma with 「Fcitx 5」: KWin's own child.
            fn kde() -> Self {
                Self {
                    running: vec![Proc { pid: 1, bound: true, connects_in: Some(0) }],
                    enabled: true,
                    available: true,
                    marked: false,
                    child: true,
                    connect_delay: 0,
                    keeps_running: false,
                    no_start: false,
                    remote_while_off: false,
                    races: 0,
                    off_fails: false,
                    on_failures: 0,
                    restarts: Restarts::Works,
                    next_pid: 2,
                    done: Vec::new(),
                }
            }

            /// KDE Plasma with 「Fcitx 5 Wayland Launcher」: a fcitx5 D-Bus started, connected a second later.
            fn launcher() -> Self {
                Self {
                    running: vec![Proc { pid: 1, bound: false, connects_in: Some(0) }],
                    child: false,
                    connect_delay: 5,
                    ..Self::kde()
                }
            }

            /// X11 or GNOME: a fcitx5 that started on its own.
            fn x11() -> Self {
                Self {
                    running: vec![Proc { pid: 1, bound: false, connects_in: None }],
                    ..Self::kde()
                }
            }

            fn start(&mut self, bound: bool, connects_in: Option<u32>) {
                self.running.push(Proc { pid: self.next_pid, bound, connects_in });
                self.next_pid += 1;
            }

            fn pids(&self) -> Vec<u32> {
                self.running.iter().map(|p| p.pid).collect()
            }

            fn connected(&self) -> bool {
                self.running.first().is_some_and(|p| p.connects_in == Some(0))
            }

            fn reload(&mut self) -> (Way, Result<Reloaded, Failure>) {
                reload_with(self)
            }
        }

        impl Desktop for Fake {
            fn running(&mut self) -> Vec<Fcitx> {
                self.running.iter().map(|p| Fcitx { pid: p.pid, bound: p.bound }).collect()
            }

            fn kwin_enabled(&mut self) -> Result<bool, String> {
                Ok(self.enabled)
            }

            fn kwin_available(&mut self) -> Result<bool, String> {
                Ok(self.available)
            }

            fn set_kwin_enabled(&mut self, on: bool) -> Result<(), String> {
                if !on {
                    self.done.push("off");
                    if self.off_fails {
                        return Err("off failed".into());
                    }
                    self.enabled = false;
                    if !self.keeps_running {
                        self.running.retain(|p| p.connects_in.is_none());
                    }
                    if self.remote_while_off && self.running.is_empty() {
                        self.start(false, None);
                    }
                    return Ok(());
                }
                if self.on_failures > 0 {
                    self.on_failures -= 1;
                    return Err("busy".into());
                }
                if !self.enabled {
                    self.enabled = true;
                    self.done.push("on");
                    if self.races > 0 {
                        self.races -= 1;
                        self.start(false, None);
                    }
                    if self.available && !self.no_start && self.running.is_empty() {
                        self.start(self.child, Some(if self.child { 0 } else { self.connect_delay }));
                    }
                }
                Ok(())
            }

            fn can_restart(&mut self) -> Option<bool> {
                self.running.first().map(|p| p.connects_in != Some(0))
            }

            fn exit_fcitx(&mut self) {
                self.done.push("exit");
                if !self.running.is_empty() {
                    self.running.remove(0);
                }
            }

            fn restart_fcitx(&mut self) -> Result<(), String> {
                self.done.push("restart");
                match self.restarts {
                    Restarts::Works => {
                        self.running.clear();
                        self.start(false, None);
                    }
                    Restarts::DoesNothing => {}
                    Restarts::EndsOnly => self.running.clear(),
                }
                Ok(())
            }

            fn marked(&mut self) -> bool {
                self.marked
            }

            fn set_mark(&mut self, off: bool) {
                self.marked = off;
            }

            fn sleep(&mut self, _: Duration) {
                for p in &mut self.running {
                    p.connects_in = p.connects_in.map(|polls| polls.saturating_sub(1));
                }
            }
        }

        const DONE: Result<Reloaded, Failure> = Ok(Reloaded::Done);

        #[test]
        fn kwin_restarts_its_own_fcitx5() {
            let mut fake = Fake::kde();
            assert_eq!(fake.reload(), (Way::Kwin, DONE));
            assert_eq!(fake.done, ["off", "on"]);
            assert_eq!(fake.pids(), [2]);
            assert!(fake.enabled && fake.connected() && !fake.marked);
        }

        #[test]
        fn a_fcitx5_the_wayland_launcher_connected_is_restarted_through_kwin() {
            let mut fake = Fake::launcher();
            assert_eq!(fake.reload(), (Way::Kwin, DONE));
            assert_eq!(fake.done, ["off", "on"]);
            assert_eq!(fake.pids(), [2]);
            assert!(fake.enabled && fake.connected());
        }

        #[test]
        fn a_fcitx5_that_keeps_running_is_ended() {
            let mut fake = Fake { keeps_running: true, ..Fake::launcher() };
            assert_eq!(fake.reload(), (Way::Kwin, DONE));
            assert_eq!(fake.done, ["off", "exit", "on"]);
            assert!(fake.connected() && fake.pids() == [2]);
        }

        #[test]
        fn a_fcitx5_that_dbus_started_meanwhile_is_not_left_in_place_of_kwins() {
            // While the keyboard is off
            let mut fake = Fake { remote_while_off: true, ..Fake::kde() };
            assert_eq!(fake.reload(), (Way::Kwin, DONE));
            assert_eq!(fake.done, ["off", "exit", "on"]);
            assert!(fake.connected());
            // Right before KWin's: off and on once more
            let mut fake = Fake { races: 1, ..Fake::kde() };
            assert_eq!(fake.reload(), (Way::Kwin, DONE));
            assert_eq!(fake.done, ["off", "on", "off", "exit", "on"]);
            assert!(fake.connected() && fake.enabled && !fake.marked);
            // Twice: not a success, and the keyboard is on
            let mut fake = Fake { races: 2, ..Fake::kde() };
            assert_eq!(fake.reload().1, Err(Failure::NotStarted));
            assert!(fake.enabled && !fake.marked);
        }

        #[test]
        fn no_fcitx5_from_kwin_is_a_failure() {
            let mut fake = Fake { no_start: true, ..Fake::kde() };
            assert_eq!(fake.reload().1, Err(Failure::NotStarted));
            assert_eq!(fake.done, ["off", "on"]);
            assert!(fake.enabled && !fake.marked);
        }

        #[test]
        fn the_virtual_keyboard_is_switched_on_again_whatever_happens() {
            let mut fake = Fake { on_failures: 2, ..Fake::kde() };
            assert_eq!(fake.reload().1, DONE);
            assert!(fake.enabled && !fake.marked);
            // It stays off: the failure says so, and the mark stays for the next run
            let mut fake = Fake { on_failures: u32::MAX, ..Fake::kde() };
            assert_eq!(fake.reload().1, Err(Failure::KeyboardOff("busy".into())));
            assert!(!fake.enabled && fake.marked);
            // The switch-off fails: nothing is ended
            let mut fake = Fake { off_fails: true, ..Fake::kde() };
            assert_eq!(fake.reload().1, Err(Failure::Other("off failed".into())));
            assert_eq!(fake.done, ["off"]);
            assert!(fake.enabled && !fake.marked && fake.pids() == [1]);
        }

        #[test]
        fn a_reload_cut_off_while_the_keyboard_was_off_is_undone_by_the_next() {
            let cut_off = || Fake { running: Vec::new(), enabled: false, marked: true, ..Fake::kde() };
            let mut fake = cut_off();
            assert_eq!(fake.reload(), (Way::Kwin, DONE));
            assert_eq!(fake.done, ["on"]);
            assert!(fake.enabled && fake.connected() && !fake.marked);
            // At the tool's start too, ending a fcitx5 that runs without KWin
            let mut fake = cut_off();
            fake.start(false, None);
            assert_eq!(restore_keyboard(&mut fake), Ok(true));
            assert_eq!(fake.done, ["exit", "on"]);
            assert!(fake.connected());
        }

        #[test]
        fn a_keyboard_the_user_turned_off_stays_off() {
            // No mark: the user's own choice
            let mut fake = Fake { enabled: false, ..Fake::kde() };
            assert_eq!(fake.reload(), (Way::Manual, Ok(Reloaded::Manual)));
            assert!(fake.done.is_empty() && !fake.enabled);
            // 「なし」 chosen after a reload was cut off
            let mut fake = Fake { running: Vec::new(), enabled: false, available: false, marked: true, ..Fake::kde() };
            assert_eq!(fake.reload(), (Way::Nothing, DONE));
            assert!(fake.done.is_empty() && !fake.enabled && !fake.marked);
            // The user switched it on again: the mark is old
            let mut fake = Fake { marked: true, ..Fake::kde() };
            assert_eq!(restore_keyboard(&mut fake), Ok(false));
            assert!(fake.done.is_empty() && !fake.marked);
        }

        #[test]
        fn elsewhere_fcitx5_restarts_itself() {
            let mut fake = Fake::x11();
            assert_eq!(fake.reload(), (Way::Restart, DONE));
            assert_eq!(fake.done, ["restart"]);
            let mut fake = Fake { restarts: Restarts::DoesNothing, ..Fake::x11() };
            assert_eq!(fake.reload().1, Ok(Reloaded::Manual));
            let mut fake = Fake { restarts: Restarts::EndsOnly, ..Fake::x11() };
            assert_eq!(fake.reload().1, Err(Failure::NotStarted));
            let mut fake = Fake { running: Vec::new(), ..Fake::kde() };
            assert_eq!(fake.reload(), (Way::Nothing, DONE));
        }

        #[test]
        fn the_exit_code_carries_the_result_to_the_tool() {
            for result in [DONE, Ok(Reloaded::Manual), Err(Failure::NotStarted)] {
                assert_eq!(outcome(Some(report(&result).0)), result);
            }
            let off = outcome(Some(report(&Err(Failure::KeyboardOff("busy".into()))).0));
            assert!(matches!(off, Err(Failure::KeyboardOff(_))), "{off:?}");
            for code in [Some(report(&Err(Failure::Other("busctl".into()))).0), Some(2), None] {
                let other = outcome(code);
                assert!(matches!(other, Err(Failure::Other(_))), "{code:?}");
            }
        }

        #[test]
        fn a_replaced_library_of_kakiume_is_old() {
            let line = |path: &str| format!("73aa75b64000-73aa75b6c000 r-xp 00007000 103:02 36831249    {path}\n");
            let dir = "/usr/lib/x86_64-linux-gnu/fcitx5";
            for old in ["kakiume.so (deleted)", "libkakiume_core.so (deleted)", "kakiume.so.dpkg-tmp (deleted)"] {
                assert!(old_libraries(&line(&format!("{dir}/{old}"))), "{old}");
            }
            // Up to date, or another file was replaced (the model, another addon)
            let current = line(&format!("{dir}/kakiume.so")) + &line(&format!("{dir}/libmozc.so (deleted)"));
            assert!(!old_libraries(&current));
            assert!(!old_libraries(&line("/home/u/.3pino-works/kakiume/models/zenz-v3.2-small-Q5_K_M.gguf (deleted)")));
            assert!(!old_libraries(""));
        }

        #[test]
        fn a_replaced_tool_is_old() {
            assert!(old_tool(Path::new("/usr/bin/kakiume-tool (deleted)")));
            for current in ["/usr/bin/kakiume-tool", "/usr/bin/fcitx5 (deleted)"] {
                assert!(!old_tool(Path::new(current)), "{current}");
            }
        }

        #[test]
        fn a_fcitx5_that_read_settings_before_they_changed_is_outdated() {
            let dir = std::env::temp_dir().join(format!("kakiume-outdated-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("romaji.tsv"), "k\tか\n").unwrap();
            let settings = dir.join("settings.jsonc");
            // A later write is another time of change
            let write = |text: &str| {
                std::thread::sleep(Duration::from_millis(20));
                std::fs::write(&settings, text).unwrap();
            };
            let line = |path: &str| format!("73aa75b64000-73aa75b6c000 r-xp 00007000 103:02 36831249    {path}\n");
            let loaded = line("/usr/lib/x86_64-linux-gnu/fcitx5/libkakiume_core.so");
            let replaced = line("/usr/lib/x86_64-linux-gnu/fcitx5/libkakiume_core.so (deleted)");
            let without = line("/home/u/.3pino-works/kakiume/models/zenz.gguf");
            let started_long_ago = |maps: &str| [(maps.to_owned(), Some(UNIX_EPOCH))];
            let started_since = [(loaded.clone(), Some(SystemTime::now() + Duration::from_secs(3600)))];
            let asked = || outdated(&started_long_ago(&loaded), Some(&settings));

            write(r#"{"romaji": "romaji.tsv"}"#);
            let first = asked().expect("changed after the start");
            // Restarted since, or Kakiume not loaded yet, or no settings.jsonc
            assert_eq!(outdated(&started_since, Some(&settings)), None);
            assert_eq!(outdated(&started_long_ago(&without), Some(&settings)), None);
            assert_eq!(outdated(&started_long_ago(&loaded), Some(&dir.join("none.jsonc"))), None);
            assert_eq!(outdated(&[], Some(&settings)), None);

            // It cannot be loaded, half written or naming a file that is not there: fcitx5 keeps what it has
            for broken in [r#"{"romaji": "#, r#"{"romaji": "none.tsv"}"#] {
                write(broken);
                assert_eq!(asked(), None, "{broken}");
            }
            // An update's libraries are taken all the same
            assert_eq!(outdated(&started_long_ago(&replaced), Some(&settings)).as_deref(), Some("libraries"));
            // Fixed: another change, so the tool restarts fcitx5 for it
            write(r#"{"romaji": "romaji.tsv"}"#);
            assert!(asked().is_some_and(|change| change != first));
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn the_start_of_a_process_is_read_from_proc() {
            // starttime 12 s after the boot, 100 s ago
            let stat = "4321 (fcitx5 (x) ) S 1 4321 4321 0 -1 4194304 1 0 0 0 1 1 0 0 20 0 9 0 1200 0 0";
            let now = UNIX_EPOCH + Duration::from_secs(1000);
            assert_eq!(started_at(stat, "112.00 400.00\n", now), Some(now - Duration::from_secs(100)));
            assert_eq!(started_at("", "112.00", now), None);
            // A file written now changed after a process that started before
            let file = std::env::temp_dir().join(format!("kakiume-changed-{}", std::process::id()));
            let before = SystemTime::now() - Duration::from_secs(60);
            std::fs::write(&file, "{}").unwrap();
            assert!(changed_at(&file).is_some_and(|changed| changed > before));
            std::fs::remove_file(&file).unwrap();
            assert_eq!(changed_at(&file), None);
        }

        #[test]
        fn the_compositor_that_started_fcitx5_is_recognised() {
            assert!(started_by_compositor("HOME=/home/u\0WAYLAND_SOCKET=361\0", "systemd\n"));
            assert!(started_by_compositor("", "kwin_wayland\n"));
            assert!(!started_by_compositor("WAYLAND_DISPLAY=wayland-0\0DISPLAY=:1\0", "systemd\n"));
            let status = "Name:\tfcitx5\nState:\tS (sleeping)\nPPid:\t2171\n";
            assert_eq!(status_value(status, "PPid"), Some("2171"));
            assert_eq!(status_value(status, "Uid"), None);
        }
    }
}
