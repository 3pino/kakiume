//! Always-on, size-bounded diagnostic log shared by all Kakiume processes.
//!
//! Storage, rotation and secret redaction are `diag-log`'s multi-process log. Each process
//! appends to its own file pair in `~/.3pino-works/kakiume/app/logs`, so Windows TSF host processes never contend.
//! Callers must never pass typed text, preedit, commits, candidates, dictionary words or
//! error messages (they can quote any of these).

pub use diag_log::Level;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const DIAG_DIR_ENV: &str = "KAKIUME_DIAG_DIR";
const SCOPE: &str = "ime";

/// `~/.3pino-works/kakiume/app/logs`, or `logs` where the folder has not moved to that layout yet
/// (`layout`; under `THREEPINO_WORKS_HOME` when set), or `KAKIUME_DIAG_DIR`.
pub fn default_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os(DIAG_DIR_ENV).filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let logs = diag_log::desktop_logs_dir("kakiume").map_err(|e| e.to_string())?;
    Ok(match logs.parent() {
        Some(folder) => crate::layout::app_path(folder, "logs"),
        None => logs,
    })
}

static MUTED: AtomicBool = AtomicBool::new(false);

/// Stops this process from writing the log, for one which only reads the user's files (`kakiume-dict check`, which
/// may read a copy of them): what it meets is not what the input method met.
pub fn mute() {
    MUTED.store(true, Ordering::Relaxed);
}

// The writer and its folder, which may move while the process runs.
static GLOBAL: Mutex<Option<(PathBuf, diag_log::MultiProcessLog)>> = Mutex::new(None);
static BACKOFF: Mutex<Backoff> = Mutex::new(Backoff {
    failures: 0,
    until: None,
});

const MAX_FAILURES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(5 * 60);

/// A process that cannot write the log (a sandbox that may not create files) would otherwise
/// retry on every line, on the thread that handles the keys: `diag-log` waits about 20 ms each
/// time on Windows.
struct Backoff {
    /// Failed writes in a row.
    failures: u32,
    until: Option<Instant>,
}

impl Backoff {
    fn write(&mut self, now: Instant, write: impl FnOnce() -> bool) {
        if self.until.is_some_and(|until| now < until) {
            return;
        }
        if write() {
            self.failures = 0;
            self.until = None;
        } else {
            self.failures = self.failures.saturating_add(1);
            if self.failures >= MAX_FAILURES {
                self.until = Some(now + PAUSE);
            }
        }
    }
}

/// The folder inside the log folder for what conversion does (requests, loads, failures).
/// Apart from the key log, which typing fills in about half an hour.
pub const CONVERSION_DIR: &str = "conversion";
static CONVERSION: Mutex<Option<(PathBuf, diag_log::MultiProcessLog)>> = Mutex::new(None);

pub fn log(level: Level, message: &str) {
    write(&GLOBAL, None, level, SCOPE, message);
}

/// Writes to the conversion log. The same rule: no text, candidates, words or error messages.
pub fn conversion(level: Level, message: &str) {
    write(
        &CONVERSION,
        Some(CONVERSION_DIR),
        level,
        "conversion",
        message,
    );
}

fn write(
    log: &Mutex<Option<(PathBuf, diag_log::MultiProcessLog)>>,
    folder: Option<&str>,
    level: Level,
    scope: &str,
    message: &str,
) {
    if MUTED.load(Ordering::Relaxed) || (cfg!(test) && std::env::var_os(DIAG_DIR_ENV).is_none()) {
        return;
    }
    let (Ok(mut dir), Ok(mut writer), Ok(mut backoff)) = (default_dir(), log.lock(), BACKOFF.lock())
    else {
        return;
    };
    if let Some(folder) = folder {
        dir.push(folder);
    }
    if writer.as_ref().is_none_or(|(known, _)| *known != dir) {
        *writer = Some((dir.clone(), diag_log::MultiProcessLog::new(dir)));
    }
    if let Some((_, writer)) = writer.as_ref() {
        // Logging must never disturb input.
        backoff.write(Instant::now(), || {
            writer.append(level, scope, message).is_ok()
        });
    }
}

pub fn info(message: &str) {
    log(Level::Info, message);
}

pub fn warn(message: &str) {
    log(Level::Warn, message);
}

pub fn error(message: &str) {
    log(Level::Error, message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_failures_pause_writing() {
        let mut backoff = Backoff {
            failures: 0,
            until: None,
        };
        let start = Instant::now();
        let mut tries = 0;
        let mut write = |backoff: &mut Backoff, now, ok| {
            backoff.write(now, || {
                tries += 1;
                ok
            });
            tries
        };
        // A success in between starts the count again.
        for ok in [false, false, true, false, false, false] {
            write(&mut backoff, start, ok);
        }
        assert_eq!(write(&mut backoff, start, false), 6);
        // After the pause one try is made; its failure pauses again, its success resumes.
        assert_eq!(write(&mut backoff, start + PAUSE, false), 7);
        assert_eq!(write(&mut backoff, start + PAUSE, true), 7);
        assert_eq!(write(&mut backoff, start + PAUSE * 2, true), 8);
        assert_eq!(write(&mut backoff, start + PAUSE * 2, true), 9);
    }
}
