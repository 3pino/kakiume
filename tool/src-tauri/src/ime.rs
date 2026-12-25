//! Makes the running input method take what the tool saved or what an update installed: Linux reads the settings and
//! loads the addon when fcitx5 starts, so fcitx5 is restarted; Windows does both when the application that types
//! starts, which the tool cannot do for them. Also tells whether fcitx5 still runs from before an update.

/// What a reload did.
#[derive(serde::Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Reloaded {
    /// fcitx5 was restarted, or none was running (it takes the new files when it starts).
    Done,
    /// Not done: the applications (Windows) or fcitx5 (no way from here) must be restarted by hand.
    Manual,
}

/// Exit codes of `kakiume-tool --reload-ime` ([`reload_from_command_line`]), which Pinohub reads. 2 is the usage error:
/// what a version without the option answers.
const EXIT_DONE: i32 = 0;
const EXIT_FAILED: i32 = 1;
const EXIT_MANUAL: i32 = 3;

// Async, on its own thread: it waits for fcitx5 to come back, which must not stop the window.
#[tauri::command]
pub async fn reload_ime() -> Result<Reloaded, String> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "linux")]
        return linux::reload_in_child();
        #[cfg(not(target_os = "linux"))]
        Ok(Reloaded::Manual)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Whether fcitx5 still runs Kakiume as it was before an update replaced its files.
#[tauri::command]
pub async fn ime_stale() -> bool {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "linux")]
        return linux::stale();
        #[cfg(not(target_os = "linux"))]
        false
    })
    .await
    .unwrap_or(false)
}

/// `kakiume-tool --reload-ime`: the reload with no window; the exit code says what happened.
pub fn reload_from_command_line() -> i32 {
    #[cfg(target_os = "linux")]
    let reloaded = linux::reload();
    #[cfg(not(target_os = "linux"))]
    let reloaded: Result<Reloaded, String> = Ok(Reloaded::Manual);
    match reloaded {
        Ok(Reloaded::Done) => EXIT_DONE,
        Ok(Reloaded::Manual) => {
            eprintln!("restart the input method by hand (on Windows, the applications you type into)");
            EXIT_MANUAL
        }
        Err(error) => {
            eprintln!("{error}");
            EXIT_FAILED
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Reloaded, EXIT_DONE, EXIT_MANUAL};
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const KWIN: [&str; 3] = ["org.kde.KWin", "/VirtualKeyboard", "org.kde.kwin.VirtualKeyboard"];
    const FCITX: [&str; 3] = ["org.fcitx.Fcitx5", "/controller", "org.fcitx.Fcitx.Controller1"];
    /// How long the new fcitx5 has to appear.
    const COMEBACK: Duration = Duration::from_secs(10);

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

    fn kwin_enabled() -> Result<bool, String> {
        let [service, object, interface] = KWIN;
        busctl(&["get-property", service, object, interface, "enabled"]).map(|value| value == "b true")
    }

    fn set_kwin_enabled(on: bool) -> Result<(), String> {
        let [service, object, interface] = KWIN;
        busctl(&["set-property", service, object, interface, "enabled", "b", if on { "true" } else { "false" }]).map(|_| ())
    }

    /// Calls fcitx5. Never starts one, which D-Bus activation would do.
    fn fcitx(method: &str) -> Result<String, String> {
        let [service, object, interface] = FCITX;
        busctl(&["--auto-start=no", "call", service, object, interface, method])
    }

    /// A running fcitx5 of this user.
    struct Fcitx {
        pid: u32,
        /// The compositor started it and gave it the connection that types: only the compositor can start it again so
        /// that it types.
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

    #[derive(Debug, PartialEq, Eq)]
    enum Way {
        /// No fcitx5 runs: nothing holds the old files.
        Nothing,
        /// Switch KWin's virtual keyboard off and on: KWin then starts fcitx5 again.
        Kwin,
        /// fcitx5 restarts itself (X11, GNOME, sway).
        Restart,
        /// No way from here.
        Manual,
    }

    /// How to restart the fcitx5 that runs. KWin and fcitx5 are asked only when the answer matters.
    fn way(running: &[Fcitx], kwin_on: impl FnOnce() -> bool, can_restart: impl FnOnce() -> bool) -> Way {
        if running.is_empty() {
            Way::Nothing
        } else if running.iter().any(|fcitx| fcitx.bound) {
            // With the virtual keyboard off, switching it would turn on what the user turned off
            if kwin_on() { Way::Kwin } else { Way::Manual }
        } else if can_restart() {
            Way::Restart
        } else {
            Way::Manual
        }
    }

    /// Switches KWin's virtual keyboard off and on again. KWin writes the switch into kwinrc, so a keyboard left off stays
    /// off after the next login too: once the switch-off was asked for, it is switched on again whatever KWin answered,
    /// until KWin says it is on.
    fn switch_off_and_on(
        mut set: impl FnMut(bool) -> Result<(), String>,
        mut enabled: impl FnMut() -> Result<bool, String>,
        mut wait: impl FnMut(Duration),
    ) -> Result<(), String> {
        let off = set(false);
        if off.is_ok() {
            wait(Duration::from_millis(1500));
        }
        let mut last = String::from("it stayed off");
        for attempt in 0..5 {
            if attempt > 0 {
                wait(Duration::from_secs(1));
            }
            if let Err(error) = set(true) {
                last = error;
            }
            match enabled() {
                Ok(true) => return off,
                Ok(false) => {}
                Err(error) => last = error,
            }
        }
        Err(format!("KWin's virtual keyboard may still be off: {last}"))
    }

    /// Waits until the processes of `old` are gone and a new fcitx5 is there.
    fn wait_for_new(old: &[u32]) -> Result<Reloaded, String> {
        let deadline = Instant::now() + COMEBACK;
        loop {
            let now = running();
            let old_left = now.iter().any(|fcitx| old.contains(&fcitx.pid));
            if !old_left && !now.is_empty() {
                return Ok(Reloaded::Done);
            }
            if Instant::now() >= deadline {
                return if old_left { Ok(Reloaded::Manual) } else { Err("fcitx5 did not start again".into()) };
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Restarts the running fcitx5. KDE Plasma (Wayland): KWin starts fcitx5 and gives it the connection that types, so a
    /// fcitx5 that restarts itself, or one started by hand, could not type; KWin starts it again when its virtual keyboard
    /// is switched off and on. Elsewhere fcitx5 restarts itself. `fcitx5-remote -r` is not enough: it only reads fcitx5's
    /// own settings again, and neither the addon nor its settings.
    pub fn reload() -> Result<Reloaded, String> {
        let before = running();
        let old: Vec<u32> = before.iter().map(|fcitx| fcitx.pid).collect();
        let how = way(
            &before,
            || kwin_enabled() == Ok(true),
            || fcitx("CanRestart").is_ok_and(|answer| answer == "b true"),
        );
        let reloaded = match how {
            Way::Nothing => Ok(Reloaded::Done),
            Way::Manual => Ok(Reloaded::Manual),
            Way::Kwin => switch_off_and_on(set_kwin_enabled, kwin_enabled, std::thread::sleep).and_then(|()| wait_for_new(&old)),
            Way::Restart => fcitx("Restart").and_then(|_| wait_for_new(&old)),
        };
        // This log takes no error messages (kakiume_core::diag)
        let result = match reloaded {
            Ok(Reloaded::Done) => "done",
            Ok(Reloaded::Manual) => "manual",
            Err(_) => "failed",
        };
        kakiume_core::diag::info(&format!("fcitx5 reload: {how:?}, {result}"));
        reloaded
    }

    /// [`reload`] in a process of its own (this program with `--reload-ime`): closing the window in the middle does not
    /// leave KWin's virtual keyboard off.
    pub fn reload_in_child() -> Result<Reloaded, String> {
        // /proc/self/exe is this program even after an update replaced its file
        let output = Command::new("/proc/self/exe")
            .arg(crate::options::RELOAD_IME)
            .process_group(0)
            .output()
            .map_err(|error| error.to_string())?;
        match output.status.code() {
            Some(EXIT_DONE) => Ok(Reloaded::Done),
            Some(EXIT_MANUAL) => Ok(Reloaded::Manual),
            _ => Err(match String::from_utf8_lossy(&output.stderr).trim() {
                "" => output.status.to_string(),
                message => message.to_owned(),
            }),
        }
    }

    /// A line of `/proc/<pid>/maps` whose file, `kakiume.so` or `libkakiume_core.so`, was deleted or replaced.
    fn old_libraries(maps: &str) -> bool {
        maps.lines().any(|line| {
            line.strip_suffix(" (deleted)")
                .and_then(|path| path.rsplit('/').next())
                .is_some_and(|name| name.contains("kakiume") && name.contains(".so"))
        })
    }

    /// Whether a running fcitx5 still uses Kakiume's libraries from before their files were replaced: what is left when
    /// fcitx5 was not restarted after an update (`dpkg -i` from a terminal, or a restart that failed).
    pub fn stale() -> bool {
        running().iter().any(|fcitx| old_libraries(&read(format!("/proc/{}/maps", fcitx.pid))))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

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
            assert!(!old_libraries(&line("/home/u/.kakiume/models/zenz-v3.2-small-Q5_K_M.gguf (deleted)")));
            assert!(!old_libraries(""));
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

        #[test]
        fn the_way_to_restart_follows_how_fcitx5_was_started() {
            let plain = [Fcitx { pid: 1, bound: false }];
            let bound = [Fcitx { pid: 1, bound: true }];
            assert_eq!(way(&[], || true, || true), Way::Nothing);
            assert_eq!(way(&bound, || true, || false), Way::Kwin);
            // Nobody switches on a virtual keyboard that is off, and fcitx5 cannot restart itself then
            assert_eq!(way(&bound, || false, || true), Way::Manual);
            assert_eq!(way(&plain, || true, || true), Way::Restart);
            assert_eq!(way(&plain, || false, || false), Way::Manual);
        }

        #[test]
        fn the_virtual_keyboard_is_switched_on_again_whatever_happens() {
            // (the switch-off fails, how many switch-ons fail) -> (the answer, on at the end, switch-ons asked)
            let run = |off_fails: bool, on_failures: u32| {
                let on = std::cell::Cell::new(true);
                let asked = std::cell::Cell::new(0);
                let answer = switch_off_and_on(
                    |value| {
                        if !value {
                            if off_fails {
                                return Err("off failed".into());
                            }
                            on.set(false);
                            return Ok(());
                        }
                        asked.set(asked.get() + 1);
                        if asked.get() <= on_failures {
                            return Err("busy".into());
                        }
                        on.set(true);
                        Ok(())
                    },
                    || Ok(on.get()),
                    |_| {},
                );
                (answer, on.get(), asked.get())
            };
            assert_eq!(run(false, 0), (Ok(()), true, 1));
            assert_eq!(run(false, 2), (Ok(()), true, 3));
            assert_eq!(run(true, 0), (Err("off failed".into()), true, 1));
            let (answer, on, asked) = run(false, u32::MAX);
            assert!(answer.is_err() && !on);
            assert_eq!(asked, 5);
        }
    }
}
