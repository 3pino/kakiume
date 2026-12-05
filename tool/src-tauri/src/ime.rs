//! Makes the running input method read the settings again (after the tool saved a file it reads, or
//! after an update replaced its files). Linux reads the settings when fcitx5 starts; Windows reads them
//! when the application that types starts, which the tool cannot do for them.

/// What `reload_ime` did.
#[derive(serde::Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Reloaded {
    /// fcitx5 was restarted.
    Done,
    /// Not done: the applications (Windows) or fcitx5 (no known way here) must be restarted by hand.
    Manual,
}

// Async, on its own thread: it waits for fcitx5 to go away, which must not stop the window.
#[tauri::command]
pub async fn reload_ime() -> Result<Reloaded, String> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "linux")]
        return linux::reload();
        #[cfg(not(target_os = "linux"))]
        Ok(Reloaded::Manual)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Reloaded;
    use std::process::Command;
    use std::time::Duration;

    const KWIN: [&str; 3] = ["org.kde.KWin", "/VirtualKeyboard", "org.kde.kwin.VirtualKeyboard"];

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

    fn set_enabled(on: bool) -> Result<(), String> {
        let [service, object, interface] = KWIN;
        busctl(&["set-property", service, object, interface, "enabled", "b", if on { "true" } else { "false" }]).map(|_| ())
    }

    /// KDE Plasma (Wayland) starts fcitx5 itself and connects it as the input method; a fcitx5 started
    /// by hand is not connected (nothing can be typed). The way to restart it is to switch the virtual
    /// keyboard off and on. Elsewhere (X11) `fcitx5-remote -r` is enough.
    pub fn reload() -> Result<Reloaded, String> {
        let [service, object, interface] = KWIN;
        if let Ok(value) = busctl(&["get-property", service, object, interface, "enabled"]) {
            if value != "b true" {
                return Ok(Reloaded::Manual); // KWin is not running fcitx5
            }
            set_enabled(false)?;
            std::thread::sleep(Duration::from_millis(1500));
            set_enabled(true)?;
            return Ok(Reloaded::Done);
        }
        // `fcitx5-remote -r` starts fcitx5 when none is running (D-Bus activation), so ask first whether one is.
        if busctl(&["--auto-start=no", "status", "org.fcitx.Fcitx5"]).is_err() {
            return Ok(Reloaded::Manual);
        }
        match Command::new("fcitx5-remote").arg("-r").status() {
            Ok(status) if status.success() => Ok(Reloaded::Done),
            _ => Ok(Reloaded::Manual),
        }
    }
}
