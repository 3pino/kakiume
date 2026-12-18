//! Always-on, size-bounded diagnostic log shared by all Kakiume processes.
//!
//! Each process appends to its own rotating file pair (`p-<start_ms>-<pid>.log` and
//! `p-<start_ms>-<pid>.1.log`) inside `~/.kakiume/diag` so multiple Windows TSF
//! host processes never contend on rotation locks. The tool merges all files
//! chronologically into a single report and tracks clears via a `.cleared` marker.
//! Callers must never pass typed text, preedit, commits, or sensitive values.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const DIAG_DIR_ENV: &str = "KAKIUME_DIAG_DIR";
const CLEARED_FILE: &str = ".cleared";
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILES: usize = 40;
const MAX_LINE_CHARS: usize = 1000;
const MAX_REPORT_BYTES: usize = 512 * 1024;
const MAX_REPORT_LINES: usize = 5000;
const TIMESTAMP_LEN: usize = 23; // YYYY-MM-DD HH:mm:ss.SSS

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Warn,
            2 => Self::Error,
            _ => Self::Info,
        }
    }

    fn tag(self) -> char {
        match self {
            Self::Info => 'I',
            Self::Warn => 'W',
            Self::Error => 'E',
        }
    }
}

#[cfg(windows)]
mod sys {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;

    const FILE_SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;

    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    extern "system" {
        fn GetLocalTime(system_time: *mut SystemTime);
        fn GetCurrentThreadId() -> u32;
    }

    pub fn local_timestamp() -> String {
        let mut st = SystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            st.year, st.month, st.day, st.hour, st.minute, st.second, st.milliseconds
        )
    }

    pub fn thread_id() -> u64 {
        u64::from(unsafe { GetCurrentThreadId() })
    }

    pub fn open_shared_append(path: &Path) -> std::io::Result<std::fs::File> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .share_mode(FILE_SHARE_ALL)
            .open(path)
    }

    pub fn open_shared_read(path: &Path) -> std::io::Result<std::fs::File> {
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_ALL)
            .open(path)
    }

    pub fn remove_if_unheld(path: &Path) {
        if OpenOptions::new().write(true).share_mode(0).open(path).is_ok() {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn clear_file(path: &Path) {
        if OpenOptions::new().write(true).share_mode(0).open(path).is_ok() {
            let _ = std::fs::remove_file(path);
        } else if let Ok(file) = OpenOptions::new()
            .write(true)
            .share_mode(FILE_SHARE_ALL)
            .open(path)
        {
            let _ = file.set_len(0);
        }
    }
}

#[cfg(unix)]
mod sys {
    use std::cell::Cell;
    use std::ffi::{c_char, c_int, c_long};
    use std::fs::{File, OpenOptions};
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[repr(C)]
    struct Tm {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        tm_gmtoff: c_long,
        tm_zone: *const c_char,
    }

    extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }

    static NEXT_TID: AtomicU64 = AtomicU64::new(1);
    thread_local! {
        static TID: Cell<u64> = const { Cell::new(0) };
    }

    pub fn local_timestamp() -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let secs = now.as_secs() as i64;
        let millis = now.subsec_millis();
        // Safety: Tm is plain C integers/pointers and initialized immediately by localtime_r.
        let mut tm: Tm = unsafe { std::mem::zeroed() };
        let ok = unsafe { !localtime_r(&secs, &mut tm).is_null() };
        if !ok {
            return format!("1970-01-01 00:00:00.{millis:03}");
        }
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
            millis
        )
    }

    pub fn thread_id() -> u64 {
        TID.with(|cell| {
            let id = cell.get();
            if id != 0 {
                return id;
            }
            let assigned = NEXT_TID.fetch_add(1, Ordering::Relaxed);
            cell.set(assigned);
            assigned
        })
    }

    pub fn open_shared_append(path: &Path) -> std::io::Result<File> {
        OpenOptions::new().create(true).append(true).open(path)
    }

    pub fn open_shared_read(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }

    fn pid_alive(path: &Path) -> bool {
        let Some(stem) = super::parse_log_pid(path) else {
            return false;
        };
        Path::new("/proc").join(stem.to_string()).exists()
    }

    pub fn remove_if_unheld(path: &Path) {
        let is_rotated = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".1.log"));
        if is_rotated || !pid_alive(path) {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn clear_file(path: &Path) {
        let is_rotated = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".1.log"));
        if is_rotated || !pid_alive(path) {
            let _ = std::fs::remove_file(path);
        } else if let Ok(file) = OpenOptions::new().write(true).open(path) {
            // Keep the inode for a live writer opened with O_APPEND so future logs stay visible.
            let _ = file.set_len(0);
        }
    }
}

#[cfg(unix)]
fn parse_log_pid(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let body = name
        .strip_prefix("p-")?
        .strip_suffix(".1.log")
        .or_else(|| name.strip_prefix("p-")?.strip_suffix(".log"))?;
    let (_, pid) = body.rsplit_once('-')?;
    pid.parse().ok()
}

fn is_log_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("p-") && n.ends_with(".log"))
}

fn process_name() -> String {
    let raw = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "kakiume".to_owned());
    raw.chars()
        .map(|c| {
            if c.is_control() || c == ' ' || c == ']' || c == ':' {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn sanitize_message(message: &str) -> String {
    let mut out = String::with_capacity(message.len().min(MAX_LINE_CHARS));
    for ch in message.chars() {
        if out.len() >= MAX_LINE_CHARS {
            break;
        }
        if ch == '\n' || ch == '\r' || ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Default directory for diagnostic logs: `~/.kakiume/diag` (or `KAKIUME_DIAG_DIR` when set).
pub fn default_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os(DIAG_DIR_ENV).filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(crate::config::home()?.join(".kakiume").join("diag"))
}

/// Current local timestamp formatted as `YYYY-MM-DD HH:mm:ss.SSS`.
pub fn local_timestamp_string() -> String {
    sys::local_timestamp()
}

/// Compact local timestamp suitable for exported file names (`YYYYMMDD-HHMMSS`).
pub fn export_stamp() -> String {
    let ts = sys::local_timestamp();
    let b = ts.as_bytes();
    if b.len() >= 19 {
        format!(
            "{}{}{}-{}{}{}",
            &ts[0..4],
            &ts[5..7],
            &ts[8..10],
            &ts[11..13],
            &ts[14..16],
            &ts[17..19]
        )
    } else {
        "00000000-000000".to_owned()
    }
}

static INSTANCE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Bounded per-process log writer targeting one directory.
pub struct Writer {
    dir: PathBuf,
    current: PathBuf,
    previous: PathBuf,
    proc_name: String,
    pid: u32,
    file: Option<File>,
    written: u64,
    pruned: bool,
    max_file_bytes: u64,
}

impl Writer {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_limit(dir, MAX_FILE_BYTES)
    }

    fn with_limit(dir: PathBuf, max_file_bytes: u64) -> Self {
        let start_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let pid = std::process::id();
        let seq = INSTANCE_SEQ.fetch_add(1, Ordering::Relaxed);
        let stem = if seq == 0 {
            format!("p-{start_ms}-{pid}")
        } else {
            format!("p-{start_ms}-{pid}-{seq}")
        };
        let current = dir.join(format!("{stem}.log"));
        let previous = dir.join(format!("{stem}.1.log"));
        Self {
            dir,
            current,
            previous,
            proc_name: process_name(),
            pid,
            file: None,
            written: 0,
            pruned: false,
            max_file_bytes,
        }
    }

    pub fn write(&mut self, level: Level, message: &str) {
        let _ = self.try_write(level, message);
    }

    fn try_write(&mut self, level: Level, message: &str) -> std::io::Result<()> {
        if !self.pruned {
            self.pruned = true;
            let _ = fs::create_dir_all(&self.dir);
            prune_dir(&self.dir, MAX_TOTAL_BYTES, MAX_FILES, Some(&self.current));
        }
        if self.file.is_none() {
            fs::create_dir_all(&self.dir)?;
            let file = sys::open_shared_append(&self.current)?;
            self.written = file.metadata().map(|m| m.len()).unwrap_or(0);
            self.file = Some(file);
        }
        if self.written >= self.max_file_bytes {
            self.rotate()?;
        }
        let line = format!(
            "{} {} [{}:{}:{}] {}\n",
            sys::local_timestamp(),
            level.tag(),
            self.proc_name,
            self.pid,
            sys::thread_id(),
            sanitize_message(message)
        );
        if let Some(file) = self.file.as_mut() {
            file.write_all(line.as_bytes())?;
            self.written = self.written.saturating_add(line.len() as u64);
        }
        Ok(())
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        self.file = None;
        let _ = fs::remove_file(&self.previous);
        let _ = fs::rename(&self.current, &self.previous);
        let file = sys::open_shared_append(&self.current)?;
        self.written = 0;
        self.file = Some(file);
        Ok(())
    }

    fn reset_handle(&mut self) {
        self.file = None;
        self.written = 0;
    }
}

static GLOBAL: OnceLock<Option<Mutex<Writer>>> = OnceLock::new();

fn global_writer() -> Option<&'static Mutex<Writer>> {
    GLOBAL
        .get_or_init(|| {
            if cfg!(test) && std::env::var_os(DIAG_DIR_ENV).is_none() {
                return None;
            }
            let dir = default_dir().ok()?;
            Some(Mutex::new(Writer::new(dir)))
        })
        .as_ref()
}

pub fn log(level: Level, message: &str) {
    let Some(writer) = global_writer() else {
        return;
    };
    if let Ok(mut guard) = writer.lock() {
        guard.write(level, message);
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

fn prune_dir(dir: &Path, max_bytes: u64, max_files: usize, keep: Option<&Path>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_log_file(p))
        .filter_map(|p| {
            let meta = fs::metadata(&p).ok()?;
            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            Some((mtime, meta.len(), p))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut kept = 0usize;
    let mut bytes = 0u64;
    for (_, len, path) in files {
        if keep.is_some_and(|k| k == path) {
            kept += 1;
            bytes = bytes.saturating_add(len);
            continue;
        }
        if kept < max_files && bytes.saturating_add(len) <= max_bytes {
            kept += 1;
            bytes = bytes.saturating_add(len);
        } else {
            sys::remove_if_unheld(&path);
        }
    }
}

fn has_timestamp_prefix(line: &str) -> bool {
    let b = line.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    b.len() > TIMESTAMP_LEN
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b' '
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19)
        && b[19] == b'.'
        && digits(20..23)
        && b[23] == b' '
}

/// Reads all diagnostic logs in `dir` merged chronologically (oldest first).
pub fn read_dir(dir: &Path) -> Result<String, String> {
    if !dir.exists() {
        return Ok(String::new());
    }
    let cutoff = fs::read_to_string(dir.join(CLEARED_FILE))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| s.len() == TIMESTAMP_LEN);
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_log_file(p))
        .collect();
    paths.sort();

    let mut lines: Vec<String> = Vec::new();
    for path in paths {
        let Ok(file) = sys::open_shared_read(&path) else {
            continue;
        };
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(Result::ok) {
            if !has_timestamp_prefix(&line) {
                continue;
            }
            if let Some(ref c) = cutoff {
                if &line[..TIMESTAMP_LEN] <= c.as_str() {
                    continue;
                }
            }
            lines.push(line);
        }
    }
    lines.sort_by(|a, b| a[..TIMESTAMP_LEN].cmp(&b[..TIMESTAMP_LEN]));

    let min_start = lines.len().saturating_sub(MAX_REPORT_LINES);
    let mut total_bytes = 0usize;
    let mut take_from = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(min_start).rev() {
        let next = total_bytes + line.len() + 1;
        if next > MAX_REPORT_BYTES {
            break;
        }
        total_bytes = next;
        take_from = idx;
    }
    let start = take_from;

    let mut out = String::with_capacity(total_bytes);
    if start > 0 {
        out.push_str(&format!("... (省略 {start} 行)\n"));
    }
    for line in &lines[start..] {
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

/// Clears diagnostic logs in `dir`, marking a cutoff timestamp so running processes cannot re-expose old lines.
pub fn clear_dir(dir: &Path) -> Result<(), String> {
    if let Some(writer) = GLOBAL.get().and_then(Option::as_ref) {
        if let Ok(mut guard) = writer.lock() {
            if guard.dir == dir {
                guard.reset_handle();
            }
        }
    }
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stamp = sys::local_timestamp();
    fs::write(dir.join(CLEARED_FILE), format!("{stamp}\n"))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if is_log_file(&path) {
            sys::clear_file(&path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let seq = INSTANCE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kakiume-diag-test-{name}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writer_sanitizes_newlines_and_rotates_on_limit() {
        let dir = temp_dir("rotate");
        let mut w = Writer::with_limit(dir.clone(), 200);
        for i in 0..8 {
            w.write(Level::Info, &format!("line {i}\nnext"));
        }
        assert!(w.previous.exists(), "expected rotated .1.log");
        assert!(w.current.exists(), "expected active .log");
        let report = read_dir(&dir).unwrap();
        assert!(report.contains("line 7 next"));
        assert!(!report.contains("line 7\nnext"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_merges_multiple_files_in_timestamp_order() {
        let dir = temp_dir("merge");
        fs::write(
            dir.join("p-1-100.log"),
            "2026-12-18 14:00:02.000 I [a:100:1] second\n2026-12-18 14:00:04.000 W [a:100:1] fourth\n",
        )
        .unwrap();
        fs::write(
            dir.join("p-2-200.log"),
            "2026-12-18 14:00:01.000 I [b:200:1] first\n2026-12-18 14:00:03.000 E [b:200:1] third\n",
        )
        .unwrap();
        let report = read_dir(&dir).unwrap();
        let lines: Vec<&str> = report.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].ends_with("first"));
        assert!(lines[1].ends_with("second"));
        assert!(lines[2].ends_with("third"));
        assert!(lines[3].ends_with("fourth"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_hides_old_lines_and_keeps_future_writes() {
        let dir = temp_dir("clear");
        fs::write(
            dir.join("p-1-100.log"),
            "2020-01-01 00:00:01.000 I [old:100:1] stale\n",
        )
        .unwrap();
        clear_dir(&dir).unwrap();
        assert_eq!(read_dir(&dir).unwrap(), "");
        let mut w = Writer::new(dir.clone());
        std::thread::sleep(std::time::Duration::from_millis(5));
        w.write(Level::Info, "after clear");
        let report = read_dir(&dir).unwrap();
        assert!(!report.contains("stale"));
        assert!(report.contains("after clear"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_removes_oldest_files_beyond_count_or_size() {
        let dir = temp_dir("prune");
        for i in 0..5 {
            let p = dir.join(format!("p-{i}-99999999.log"));
            fs::write(&p, "x".repeat(100)).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        prune_dir(&dir, 250, 10, None);
        let remaining: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| is_log_file(&e.path()))
            .collect();
        assert!(remaining.len() <= 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
