//! Diagnostic report builder, export, and log clearing for `kakiume-tool`.
use crate::commands::Files;
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Manager, State};

const MAX_CONFIG_BYTES: usize = 16 * 1024;

pub struct ExportedLog(pub Mutex<Option<PathBuf>>);

impl Default for ExportedLog {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

#[derive(Serialize)]
pub struct DiagExport {
    pub path: String,
    pub name: String,
}

fn diag_dir(files: &Files) -> Result<PathBuf, String> {
    match files.folder() {
        Some(folder) => Ok(folder.join("diag")),
        None => kakiume_core::diag::default_dir(),
    }
}

fn home_dir() -> Option<String> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var(key).ok().filter(|s| !s.is_empty())
}

fn redact_home(text: &str) -> String {
    let Some(home) = home_dir() else {
        return text.to_owned();
    };
    let trimmed = home.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return text.to_owned();
    }
    let mut out = text.replace(trimmed, "~");
    if cfg!(windows) {
        let slashed = trimmed.replace('\\', "/");
        out = out.replace(&slashed, "~");
    }
    out
}

fn read_snippet(path: &Path) -> String {
    match fs::read_to_string(path) {
        Ok(text) => {
            let clean = redact_home(text.trim_end());
            if clean.len() <= MAX_CONFIG_BYTES {
                clean
            } else {
                let mut end = MAX_CONFIG_BYTES;
                while !clean.is_char_boundary(end) {
                    end -= 1;
                }
                format!("{}\n... (省略)", &clean[..end])
            }
        }
        Err(err) => format!("（読めませんでした: {err}）"),
    }
}

fn path_label(path: Option<&Path>) -> String {
    match path {
        Some(p) => redact_home(&p.display().to_string()),
        None => "（無効）".to_owned(),
    }
}

#[cfg(windows)]
mod platform {
    use super::redact_home;
    use std::ffi::c_void;
    use std::path::Path;

    type Hkey = *mut c_void;
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001usize as Hkey;
    const HKEY_LOCAL_MACHINE: Hkey = 0x8000_0002usize as Hkey;
    const KEY_READ: u32 = 0x20019;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const KEY_WOW64_32KEY: u32 = 0x0200;
    const ERROR_SUCCESS: i32 = 0;
    const REG_SZ: u32 = 1;
    const REG_EXPAND_SZ: u32 = 2;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            key: Hkey,
            sub_key: *const u16,
            options: u32,
            sam_desired: u32,
            result: *mut Hkey,
        ) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            value_name: *const u16,
            reserved: *mut u32,
            value_type: *mut u32,
            data: *mut u8,
            data_bytes: *mut u32,
        ) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn read_reg_sz(root: Hkey, sub_key: &str, value_name: Option<&str>, sam: u32) -> Option<String> {
        let sub_w = to_wide(sub_key);
        let mut handle: Hkey = std::ptr::null_mut();
        if unsafe { RegOpenKeyExW(root, sub_w.as_ptr(), 0, sam, &mut handle) } != ERROR_SUCCESS {
            return None;
        }
        let name_w = value_name.map(to_wide);
        let name_ptr = name_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
        let mut kind = 0u32;
        let mut bytes = 0u32;
        let rc = unsafe {
            RegQueryValueExW(
                handle,
                name_ptr,
                std::ptr::null_mut(),
                &mut kind,
                std::ptr::null_mut(),
                &mut bytes,
            )
        };
        if rc != ERROR_SUCCESS || (kind != REG_SZ && kind != REG_EXPAND_SZ) || bytes < 2 {
            unsafe { RegCloseKey(handle) };
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize + 1) / 2];
        let rc = unsafe {
            RegQueryValueExW(
                handle,
                name_ptr,
                std::ptr::null_mut(),
                &mut kind,
                buf.as_mut_ptr() as *mut u8,
                &mut bytes,
            )
        };
        unsafe { RegCloseKey(handle) };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let len = (bytes as usize / 2).min(buf.len());
        let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    pub fn os_summary() -> String {
        let base = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let sam = KEY_READ | KEY_WOW64_64KEY;
        let name = read_reg_sz(HKEY_LOCAL_MACHINE, key, Some("ProductName"), sam);
        let disp = read_reg_sz(HKEY_LOCAL_MACHINE, key, Some("DisplayVersion"), sam);
        let build = read_reg_sz(HKEY_LOCAL_MACHINE, key, Some("CurrentBuildNumber"), sam);
        let parts: Vec<String> = [name, disp, build.map(|b| format!("build {b}"))]
            .into_iter()
            .flatten()
            .collect();
        if parts.is_empty() {
            base
        } else {
            format!("{base} ({})", parts.join(" "))
        }
    }

    pub fn ime_status() -> Vec<(String, String)> {
        let sub = r"Software\Classes\CLSID\{409a49a3-d87c-4712-a15a-191d31f1d130}\InprocServer32";
        let mut out = Vec::new();
        for (label, sam) in [
            ("IME 登録 (x64)", KEY_READ | KEY_WOW64_64KEY),
            ("IME 登録 (x86)", KEY_READ | KEY_WOW64_32KEY),
        ] {
            let found = read_reg_sz(HKEY_CURRENT_USER, sub, None, sam)
                .map(|p| ("HKCU", p))
                .or_else(|| read_reg_sz(HKEY_LOCAL_MACHINE, sub, None, sam).map(|p| ("HKLM", p)));
            let value = match found {
                Some((hive, path)) => {
                    let exists = Path::new(&path).exists();
                    format!("{hive} {} (存在={exists})", redact_home(&path))
                }
                None => "（未登録）".to_owned(),
            };
            out.push((label.to_owned(), value));
        }
        out
    }
}

#[cfg(not(windows))]
mod platform {
    use std::fs;
    use std::process::Command;

    pub fn os_summary() -> String {
        let mut parts = vec![format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)];
        if let Ok(os_release) = fs::read_to_string("/etc/os-release") {
            if let Some(name) = os_release.lines().find_map(|l| {
                l.strip_prefix("PRETTY_NAME=")
                    .map(|v| v.trim_matches('"').to_owned())
            }) {
                parts.push(name);
            }
        }
        if let Ok(session) = std::env::var("XDG_SESSION_TYPE") {
            if !session.is_empty() {
                parts.push(format!("session={session}"));
            }
        }
        if let Ok(desktop) = std::env::var("XDG_CURRENT_DESKTOP") {
            if !desktop.is_empty() {
                parts.push(format!("desktop={desktop}"));
            }
        }
        parts.join(" ")
    }

    pub fn ime_status() -> Vec<(String, String)> {
        let fcitx5 = Command::new("busctl")
            .args(["--user", "--auto-start=no", "status", "org.fcitx.Fcitx5"])
            .output()
            .map(|o| if o.status.success() { "動作中" } else { "停止" })
            .unwrap_or("不明");
        vec![("fcitx5".to_owned(), fcitx5.to_owned())]
    }
}

pub fn build_report(version: &str, files: &Files) -> Result<String, String> {
    let mut out = Vec::new();
    out.push("Kakiume 診断ログ".to_owned());
    out.push(format!(
        "作成: {}",
        kakiume_core::diag::local_timestamp_string()
    ));
    out.push(format!("版: v{version}"));
    out.push(format!("OS: {}", platform::os_summary()));

    out.push(String::new());
    out.push("---- 状態 ----".to_owned());
    out.push(format!(
        "設定ファイル: {}",
        path_label(files.settings_path.as_deref())
    ));
    if let Err(err) = &files.files {
        out.push(format!("設定エラー: {}", redact_home(err)));
    }
    let romaji = files.romaji();
    let symbols = files.symbols();
    let bindings = files.bindings();
    out.push(format!("ローマ字表: {}", path_label(romaji.as_deref())));
    out.push(format!("記号入力: {}", path_label(symbols.as_deref())));
    out.push(format!(
        "キー割り当て: {}",
        bindings
            .as_deref()
            .map(|p| redact_home(&p.display().to_string()))
            .unwrap_or_else(|| "（標準）".to_owned())
    ));
    let keyevent_setting = files
        .settings_path
        .as_deref()
        .and_then(|p| kakiume_core::setting_string(p, "keyevent").ok().flatten());
    out.push(format!(
        "keyevent: {}",
        keyevent_setting.as_deref().unwrap_or("（標準）")
    ));
    if let Some(settings_path) = files.settings_path.as_deref() {
        match kakiume_core::conversion_settings(settings_path) {
            Ok(conv) => {
                let model = redact_home(&conv.model_resolved.display().to_string());
                let model_exists = conv.model_resolved.exists();
                out.push(format!(
                    "文字変換: backend={:?} model={model} (存在={model_exists})",
                    conv.backend
                ));
            }
            Err(err) => out.push(format!("文字変換: エラー ({})", redact_home(&err))),
        }
    }
    let dicts: Vec<String> = files
        .dictionaries()
        .iter()
        .map(|p| redact_home(&p.display().to_string()))
        .collect();
    out.push(format!(
        "辞書: {}",
        if dicts.is_empty() {
            "（なし）".to_owned()
        } else {
            dicts.join(", ")
        }
    ));
    out.push(format!(
        "学習履歴: {}",
        path_label(files.personal().and_then(|p| p.learning.as_deref()))
    ));
    out.push(format!(
        "ユーザー辞書: {}",
        path_label(files.personal().and_then(|p| p.user_dictionary.as_deref()))
    ));
    for (k, v) in platform::ime_status() {
        out.push(format!("{k}: {v}"));
    }

    out.push(String::new());
    out.push("---- 設定ファイルの内容 ----".to_owned());
    if let Some(settings_path) = files.settings_path.as_deref() {
        if settings_path.exists() {
            out.push("[settings.jsonc]".to_owned());
            out.push(read_snippet(settings_path));
        }
    }
    if let Some(bindings_path) = bindings.as_deref() {
        if bindings_path.exists() {
            out.push(String::new());
            out.push("[bindings]".to_owned());
            out.push(read_snippet(bindings_path));
        }
    }
    if let Some(ref script) = keyevent_setting {
        let script_path = Path::new(script);
        let resolved = if script_path.is_absolute() {
            Some(script_path.to_path_buf())
        } else {
            files.folder().map(|f| f.join(script_path))
        };
        if let Some(path) = resolved.filter(|p| p.exists()) {
            out.push(String::new());
            out.push(format!("[{script}]"));
            out.push(read_snippet(&path));
        }
    }

    out.push(String::new());
    out.push("---- ログ（古い順） ----".to_owned());
    let dir = diag_dir(files)?;
    let logs = kakiume_core::diag::read_dir(&dir)?;
    if logs.trim().is_empty() {
        out.push("（ログはまだありません）".to_owned());
    } else {
        out.push(redact_home(logs.trim_end()));
    }
    out.push(String::new());
    Ok(out.join("\n"))
}

fn reserve_export_file(dir: &Path, stem: &str, ext: &str) -> Result<(PathBuf, File), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for n in 0..100 {
        let name = if n == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        let candidate = dir.join(&name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("{}: {err}", candidate.display())),
        }
    }
    Err("保存先のファイル名を作れませんでした".to_owned())
}

#[tauri::command]
pub fn diag_build_report(app: tauri::AppHandle, files: State<Files>) -> Result<String, String> {
    let version = app.package_info().version.to_string();
    build_report(&version, &files)
}

#[tauri::command]
pub fn diag_export(
    app: tauri::AppHandle,
    files: State<Files>,
    exported: State<ExportedLog>,
) -> Result<DiagExport, String> {
    let version = app.package_info().version.to_string();
    let text = build_report(&version, &files)?;
    let dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().desktop_dir())
        .unwrap_or_else(|_| std::env::temp_dir());
    let stem = format!("kakiume-log-{}", kakiume_core::diag::export_stamp());
    let (path, mut file) = reserve_export_file(&dir, &stem, "txt")?;
    file.write_all(text.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("{stem}.txt"));
    let path_str = path.display().to_string();
    if let Ok(mut guard) = exported.0.lock() {
        *guard = Some(path);
    }
    Ok(DiagExport {
        path: path_str,
        name,
    })
}

fn export_folder_for_path<'a>(exported: &'a Option<PathBuf>, path: &str) -> Result<&'a Path, String> {
    let saved = exported
        .as_deref()
        .ok_or_else(|| "保存したログが見つかりません".to_owned())?;
    if saved != Path::new(path) {
        return Err("保存したログ以外のファイルは開けません".to_owned());
    }
    saved
        .parent()
        .ok_or_else(|| "保存フォルダが見つかりません".to_owned())
}

#[tauri::command]
pub fn diag_open_export(exported: State<ExportedLog>, path: String) -> Result<(), String> {
    let guard = exported.0.lock().map_err(|e| e.to_string())?;
    let dir = export_folder_for_path(&guard, &path)?;
    crate::commands::open_path_in_os(dir, false)
}

#[tauri::command]
pub fn diag_clear(files: State<Files>) -> Result<(), String> {
    let dir = diag_dir(&files)?;
    kakiume_core::diag::clear_dir(&dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Options, Page};

    #[test]
    fn reserve_export_file_avoids_collisions() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-diag-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (p1, _) = reserve_export_file(&dir, "kakiume-log", "txt").unwrap();
        let (p2, _) = reserve_export_file(&dir, "kakiume-log", "txt").unwrap();
        assert_eq!(p1.file_name().unwrap(), "kakiume-log.txt");
        assert_eq!(p2.file_name().unwrap(), "kakiume-log-1.txt");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_report_includes_settings_bindings_and_diag_logs() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-diag-report-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("diag")).unwrap();
        fs::write(dir.join("romaji.tsv"), "a あ\n").unwrap();
        fs::write(dir.join("bindings.tsv"), "imeoff\tEnter>Space\time_on\n").unwrap();
        let settings = dir.join("settings.jsonc");
        fs::write(
            &settings,
            r#"{ "romaji": "romaji.tsv", "bindings": "bindings.tsv" }"#,
        )
        .unwrap();
        fs::write(
            dir.join("diag/p-1-100.log"),
            "2026-12-18 14:00:00.000 I [notepad.exe:100:1] native_message vk=13 up=0\n",
        )
        .unwrap();

        let files = Files::new(Options {
            page: Page::Settings,
            settings: Some(settings),
            register: None,
        });
        let report = build_report("0.11.4", &files).unwrap();
        assert!(report.contains("Kakiume 診断ログ"));
        assert!(report.contains("版: v0.11.4"));
        assert!(report.contains("Enter>Space"));
        assert!(report.contains("native_message vk=13 up=0"));

        kakiume_core::diag::clear_dir(&dir.join("diag")).unwrap();
        let cleared = build_report("0.11.4", &files).unwrap();
        assert!(cleared.contains("（ログはまだありません）"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_folder_for_path_returns_parent_directory() {
        let saved = Some(PathBuf::from("/tmp/downloads/kakiume-log.txt"));
        let dir = export_folder_for_path(&saved, "/tmp/downloads/kakiume-log.txt").unwrap();
        assert_eq!(dir, Path::new("/tmp/downloads"));
        assert!(export_folder_for_path(&saved, "/tmp/other.txt").is_err());
        assert!(export_folder_for_path(&None, "/tmp/downloads/kakiume-log.txt").is_err());
    }
}
