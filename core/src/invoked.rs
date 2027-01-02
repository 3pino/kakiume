//! The names of the programs in what they print. The texts are written as `3pino-works` runs the programs, which is
//! the one name that works in every terminal (on Windows they are on no `PATH`). A device whose `3pino-works` does not
//! run them, with an older Pinohub or none, is told the programs' own names, so that what it is told to run can be run.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Whether `3pino-works kakiume` is there. Starts that program to ask, so not for the input method's own process.
pub fn pinohub_commands() -> bool {
    static THERE: OnceLock<bool> = OnceLock::new();
    *THERE.get_or_init(|| {
        let mut command = Command::new("3pino-works");
        command.args(["help", "kakiume"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // The Kakiume tool has no console, and one would open for this
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command.status().is_ok_and(|status| status.success())
    })
}

/// `text` with the programs' own names.
pub fn own_names(text: &str) -> String {
    text.replace("3pino-works kakiume preview", "kakiume-preview").replace("3pino-works kakiume", "kakiume-dict")
}

/// `text`, written for `3pino-works kakiume`, as this device can run it.
pub fn runnable(text: &str) -> String {
    if pinohub_commands() {
        text.to_owned()
    } else {
        own_names(text)
    }
}
