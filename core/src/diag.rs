//! Always-on, size-bounded diagnostic log shared by all Kakiume processes.
//!
//! Storage, rotation and secret redaction are `diag-log`'s multi-process log (the report,
//! preview and clearing are the tool's `tauri-plugin-diag`). Each process appends to its own
//! file pair in `~/.3pino-works/kakiume/logs`, so Windows TSF host processes never contend.
//! Callers must never pass typed text, preedit, commits, candidates, dictionary words or
//! error messages (they can quote any of these).

pub use diag_log::Level;

use std::path::PathBuf;
use std::sync::OnceLock;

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

pub fn log(level: Level, message: &str) {
    let writer = GLOBAL.get_or_init(|| {
        if cfg!(test) && std::env::var_os(DIAG_DIR_ENV).is_none() {
            return None;
        }
        default_dir().ok().map(diag_log::MultiProcessLog::new)
    });
    if let Some(writer) = writer {
        // Logging must never disturb input.
        let _ = writer.append(level, SCOPE, message);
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
