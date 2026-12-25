//! Always-on, size-bounded diagnostic log shared by all Kakiume processes.
//!
//! Storage, rotation and secret redaction are `diag-log`'s multi-process log (the report,
//! preview and clearing are the tool's `tauri-plugin-diag`). Each process appends to its own
//! file pair in `~/.3pino-works/kakiume/logs`, so Windows TSF host processes never contend.
//! Callers must never pass typed text, preedit, commits, candidates, dictionary words or
//! error messages (they can quote any of these).

pub use diag_log::Level;

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const DIAG_DIR_ENV: &str = "KAKIUME_DIAG_DIR";
const SCOPE: &str = "ime";

/// `~/.3pino-works/kakiume/logs` (under `THREEPINO_WORKS_HOME` when set), or `KAKIUME_DIAG_DIR`.
pub fn default_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os(DIAG_DIR_ENV).filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    diag_log::desktop_logs_dir("kakiume").map_err(|e| e.to_string())
}

static GLOBAL: OnceLock<Option<diag_log::MultiProcessLog>> = OnceLock::new();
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

pub fn log(level: Level, message: &str) {
    let writer = GLOBAL.get_or_init(|| {
        if cfg!(test) && std::env::var_os(DIAG_DIR_ENV).is_none() {
            return None;
        }
        default_dir().ok().map(diag_log::MultiProcessLog::new)
    });
    if let (Some(writer), Ok(mut backoff)) = (writer, BACKOFF.lock()) {
        // Logging must never disturb input.
        backoff.write(Instant::now(), || {
            writer.append(level, SCOPE, message).is_ok()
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
