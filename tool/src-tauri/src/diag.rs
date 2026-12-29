//! What Kakiume puts into the shared diagnostic report (`tauri-plugin-diag`): the state of the
//! IME and an excerpt of the settings. The report is sent to the server when the user asks, so
//! nothing here may carry typed text, candidates, dictionary words, script bodies, error messages
//! or the user name in a path.
use crate::commands::Files;
use serde_json::Value;
use std::path::Path;
use tauri::Manager;
use tauri_plugin_diag::{diag_log, DiagConfig, ExtraLog, ReportSection};

/// The newest part of the conversion log the report carries. The report is cut to 384 KiB, of
/// which the key log takes 256 KiB: this much fits beside it and the settings without a cut.
const CONVERSION_LOG_BYTES: usize = 64 * 1024;

pub fn config() -> DiagConfig {
    let config = DiagConfig::new("kakiume", "Kakiume", env!("CARGO_PKG_VERSION"))
        // The IME writes from each host process.
        .multi_process(true)
        // Panic messages can quote the text being converted.
        .strip_crash_body(true)
        .server_url(|_| tauri_plugin_pinohub::config::server_url())
        .context(|ctx| Some(context(&ctx.app.state::<Files>())))
        .extra_sections(|ctx| sections(&ctx.app.state::<Files>()))
        .extra_logs(|ctx| ctx.logs_dir.map(conversion_log).into_iter().collect())
        // The multi-process clear removes crash.log too (clearing it again is harmless), but knows
        // nothing of the conversion log or the old log folder.
        .clear_extra(|ctx| {
            if let Some(dir) = ctx.logs_dir {
                let _ = diag_log::clear_crash_log(dir);
                let _ = diag_log::clear_multi_dir(&dir.join(kakiume_core::diag::CONVERSION_DIR));
            }
            if let Ok(dir) = kakiume_core::data_dir::data_dir() {
                remove_old_logs(&dir.join("diag"));
                remove_old_logs(&dir.join("app/old/diag"));
            }
        });
    // The same folder as the IME, `KAKIUME_DIAG_DIR` included.
    match kakiume_core::diag::default_dir() {
        Ok(dir) => config.logs_dir_override(dir),
        Err(_) => config,
    }
}

/// What conversion did in every process (`kakiume_core::diag::conversion`), in a section of its
/// own: typing does not push it out, and cutting the key log leaves it.
fn conversion_log(logs_dir: &Path) -> ExtraLog {
    let dir = logs_dir.join(kakiume_core::diag::CONVERSION_DIR);
    ExtraLog::Inline {
        title: "conversion".to_owned(),
        content: diag_log::read_multi_dir(&dir, CONVERSION_LOG_BYTES)
            .unwrap_or_else(|_| "(read failed)".to_owned()),
        max_bytes: Some(CONVERSION_LOG_BYTES),
    }
}

fn home_dir() -> Option<String> {
    diag_log::current_home_dir()
}

/// Deletes the logs of earlier versions (`diag/p-*.log` in the data folder), which can hold error
/// messages and keys. An application not restarted since the update may still write there.
fn remove_old_logs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("p-") && name.ends_with(".log") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A path as `~/…` under the home folder. Elsewhere an absolute path is cut to its file name,
/// because its folders can name the user.
fn label_text(text: &str, home: Option<&str>) -> String {
    let home = home.map(|h| h.trim_end_matches(['/', '\\']));
    if let Some(rest) = home
        .filter(|h| !h.is_empty())
        .and_then(|h| text.strip_prefix(h))
    {
        if rest.is_empty() || rest.starts_with(['/', '\\']) {
            return format!("~{rest}");
        }
    }
    let absolute = text.starts_with(['/', '\\']) || text.as_bytes().get(1) == Some(&b':');
    if absolute || text.split(['/', '\\']).any(|part| part == "..") {
        text.rsplit(['/', '\\'])
            .find(|part| !part.is_empty())
            .unwrap_or_default()
            .to_owned()
    } else {
        text.to_owned()
    }
}

fn label(path: &Path) -> String {
    label_text(&path.to_string_lossy(), home_dir().as_deref())
}

fn path_label(path: Option<&Path>) -> String {
    path.map_or_else(|| "（無効）".to_owned(), label)
}

fn keyevent_setting(files: &Files) -> Option<String> {
    files
        .settings_path
        .as_deref()
        .and_then(|p| kakiume_core::setting_string(p, "keyevent").ok().flatten())
}

fn context(files: &Files) -> String {
    let mut out = vec![format!("OS: {}", platform::os_summary())];
    out.push(format!(
        "設定ファイル: {}",
        path_label(files.settings_path.as_deref())
    ));
    if files.files.is_err() {
        out.push("設定エラー: あり".to_owned());
    }
    out.push(format!(
        "ローマ字表: {}",
        path_label(files.romaji().as_deref())
    ));
    out.push(format!(
        "記号入力: {}",
        path_label(files.symbols().as_deref())
    ));
    out.push(format!(
        "キー割り当て: {}",
        files
            .bindings()
            .as_deref()
            .map_or_else(|| "（標準）".to_owned(), label)
    ));
    out.push(format!(
        "keyevent: {}",
        keyevent_setting(files).map_or_else(
            || "（標準）".to_owned(),
            |script| label_text(&script, home_dir().as_deref())
        )
    ));
    if let Some(settings_path) = files.settings_path.as_deref() {
        match kakiume_core::conversion_settings(settings_path) {
            Ok(conv) => out.push(format!(
                "文字変換: backend={:?} model={} (存在={})",
                conv.backend,
                label(&conv.model_resolved),
                conv.model_resolved.exists()
            )),
            Err(_) => out.push("文字変換: エラー".to_owned()),
        }
    }
    let dicts: Vec<String> = files.dictionaries().iter().map(|p| label(p)).collect();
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
    out.join("\n")
}

/// Settings values are numbers, switches, names and paths.
fn label_paths(value: &mut Value, home: Option<&str>) {
    match value {
        Value::String(text) if text.contains(['/', '\\']) => *text = label_text(text, home),
        Value::Array(items) => items.iter_mut().for_each(|v| label_paths(v, home)),
        Value::Object(map) => map.values_mut().for_each(|v| label_paths(v, home)),
        _ => {}
    }
}

/// Only the assignment rows that name a known command: comments and broken rows can hold anything.
fn bindings_excerpt(text: &str) -> String {
    let commands = kakiume_core::command_names();
    let rows: Vec<String> = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let (context, key, command) = (fields.next()?, fields.next()?, fields.next()?);
            (["input", "conversion", "imeoff"].contains(&context) && commands.contains(&command))
                .then(|| format!("{context}\t{key}\t{command}"))
        })
        .collect();
    rows.join("\n")
}

/// The settings (comments dropped) and key assignments. Scripts and tables are not included:
/// they hold the user's own phrases.
fn sections(files: &Files) -> Vec<ReportSection> {
    let mut out = Vec::new();
    if let Some(mut settings) = files
        .settings_path
        .as_deref()
        .and_then(|p| kakiume_core::settings_value(p).ok())
    {
        label_paths(&mut settings, home_dir().as_deref());
        out.push(ReportSection {
            title: "settings.jsonc".to_owned(),
            body: serde_json::to_string_pretty(&settings).unwrap_or_default(),
        });
    }
    if let Some(text) = files
        .bindings()
        .and_then(|p| std::fs::read_to_string(p).ok())
    {
        out.push(ReportSection {
            title: "bindings".to_owned(),
            body: bindings_excerpt(&text),
        });
    }
    out
}

#[cfg(windows)]
mod platform {
    use super::label;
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
        for (name, sam) in [
            ("IME 登録 (x64)", KEY_READ | KEY_WOW64_64KEY),
            ("IME 登録 (x86)", KEY_READ | KEY_WOW64_32KEY),
        ] {
            let found = read_reg_sz(HKEY_CURRENT_USER, sub, None, sam)
                .map(|p| ("HKCU", p))
                .or_else(|| read_reg_sz(HKEY_LOCAL_MACHINE, sub, None, sam).map(|p| ("HKLM", p)));
            let value = match found {
                Some((hive, path)) => {
                    let path = Path::new(&path);
                    format!("{hive} {} (存在={})", label(path), path.exists())
                }
                None => "（未登録）".to_owned(),
            };
            out.push((name.to_owned(), value));
        }
        out
    }
}

#[cfg(not(windows))]
mod platform {
    use std::fs;
    use std::process::Command;

    pub fn os_summary() -> String {
        let mut parts = vec![format!(
            "{} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )];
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
            .map(|o| {
                if o.status.success() {
                    "動作中"
                } else {
                    "停止"
                }
            })
            .unwrap_or("不明");
        vec![("fcitx5".to_owned(), fcitx5.to_owned())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Options, Page};
    use std::fs;
    use tauri_plugin_diag::{LogSource, ReportInput, ReportMeta};

    #[test]
    fn labels_paths_without_the_user_name() {
        let home = Some("/home/alice");
        assert_eq!(
            label_text("/home/alice/.3pino-works/kakiume/a", home),
            "~/.3pino-works/kakiume/a"
        );
        assert_eq!(label_text("/home/alice2/x.tsv", home), "x.tsv");
        assert_eq!(label_text("/mnt/alice/dict/x.kdict", home), "x.kdict");
        assert_eq!(label_text(r"D:\Users\alice\keys.lua", home), "keys.lua");
        assert_eq!(label_text("../alice/keys.lua", home), "keys.lua");
        assert_eq!(
            label_text("custom-dictionaries/a.tsv", home),
            "custom-dictionaries/a.tsv"
        );
    }

    #[test]
    fn delete_removes_the_old_log_files_only() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-old-logs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in ["p-1-100.log", "p-1-100.1.log", "note.txt", "other.log"] {
            fs::write(dir.join(name), "x").unwrap();
        }
        remove_old_logs(&dir);
        let mut left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["note.txt", "other.log"]);
        remove_old_logs(&dir.join("missing"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Every file that can hold the user's text is filled with a marker, and none may reach the report.
    #[test]
    fn typed_text_and_dictionaries_stay_out_of_the_report() {
        let dir = std::env::temp_dir().join(format!(
            "kakiume-tool-diag-report-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let logs = dir.join("logs");
        fs::create_dir_all(dir.join("custom-dictionaries")).unwrap();
        fs::write(dir.join("romaji.tsv"), "a\t秘密の表記\n").unwrap();
        fs::write(
            dir.join("keys.lua"),
            "function keyevent() insert('秘密の定型文') end\n",
        )
        .unwrap();
        fs::write(
            dir.join("bindings.tsv"),
            "# 秘密のメモ\nimeoff\tEnter>Space\time_on\t# 秘密の注記\ninput\ta\t秘密の行\n",
        )
        .unwrap();
        fs::write(dir.join("user.tsv"), "よみ\t秘密の単語\t名詞\n").unwrap();
        fs::write(dir.join("learning.tsv"), "秘密の履歴\n").unwrap();
        fs::write(dir.join("custom-dictionaries/a.tsv"), "よみ\t秘密の語\n").unwrap();
        let settings = dir.join("settings.jsonc");
        fs::write(
            &settings,
            r#"{
  // 秘密の下書き
  "romaji": "romaji.tsv", "keyevent": "keys.lua", "bindings": "bindings.tsv",
  "api_key": "sk-himitsu",
  "user_dictionary": { "path": "user.tsv" }
}"#,
        )
        .unwrap();
        diag_log::MultiProcessLog::new(&logs)
            .warn("ime", "core_error at=composition.rs:1")
            .unwrap();
        diag_log::MultiProcessLog::new(logs.join(kakiume_core::diag::CONVERSION_DIR))
            .warn("conversion", "input ended requests=3 applied=0")
            .unwrap();

        let files = Files::new(Options {
            page: Page::Settings,
            settings: Some(settings),
            register: None,
        });
        let mut input =
            ReportInput::new(ReportMeta::new("kakiume", "Kakiume", "0.0.0", "linux", "x"));
        input.context = Some(context(&files));
        input.extra_sections = sections(&files);
        input.extra_logs = vec![conversion_log(&logs)];
        input.log_source = LogSource::MultiProcess {
            dir: logs,
            max_bytes: 64 * 1024,
        };
        let text = diag_log::build_report(input).unwrap().text;
        assert!(text.contains("===== conversion ====="), "{text}");
        assert!(text.contains("input ended requests=3 applied=0"), "{text}");

        assert!(!text.contains("秘密"), "{text}");
        assert!(!text.contains("sk-himitsu"), "{text}");
        assert!(!text.contains("設定エラー"), "{text}");
        assert!(text.contains("core_error at=composition.rs:1"));
        assert!(text.contains("imeoff\tEnter>Space\time_on"));
        assert!(text.contains("\"keyevent\": \"keys.lua\""));
        // The folder is outside home, so only file names are written.
        assert!(!text.contains(&dir.display().to_string()), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }
}
