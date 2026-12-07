//! Conversion settings editor and one-click installers for the Mozc OSS dictionary and zenz GGUF model.
use crate::commands::Files;
use kakiume_core::{conversion_settings, save_conversion_settings, ConversionSettings, Dictionary};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

const PROGRESS_EVENT: &str = "kakiume://conversion-progress";

const MOZC_FILES: [&str; 12] = [
    "id.def",
    "connection_single_column.txt",
    "dictionary00.txt",
    "dictionary01.txt",
    "dictionary02.txt",
    "dictionary03.txt",
    "dictionary04.txt",
    "dictionary05.txt",
    "dictionary06.txt",
    "dictionary07.txt",
    "dictionary08.txt",
    "dictionary09.txt",
];

struct ZenzVariant {
    version: &'static str,
    filename: &'static str,
    url: &'static str,
}

const ZENZ_V3: ZenzVariant = ZenzVariant {
    version: "v3",
    filename: "zenz-v3-small-Q5_K_M.gguf",
    url: "https://huggingface.co/Miwa-Keita/zenz-v3-small-gguf/resolve/main/ggml-model-Q5_K_M.gguf",
};

const ZENZ_V3_2: ZenzVariant = ZenzVariant {
    version: "v3.2",
    filename: "zenz-v3.2-small-Q5_K_M.gguf",
    url: "https://huggingface.co/Miwa-Keita/zenz-v3.2-small-gguf/resolve/main/ggml-model-Q5_K_M.gguf",
};

fn zenz_variant(variant: &str) -> Result<&'static ZenzVariant, String> {
    match variant {
        "v3" => Ok(&ZENZ_V3),
        "v3.2" => Ok(&ZENZ_V3_2),
        _ => Err(format!("未知のモデル版です: {variant}")),
    }
}

static INSTALLING: AtomicBool = AtomicBool::new(false);

struct InstallGuard;
impl InstallGuard {
    fn acquire() -> Result<Self, String> {
        INSTALLING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| Self)
            .map_err(|_| "別のダウンロードまたはインストールを実行中です。完了までお待ちください。".into())
    }
}
impl Drop for InstallGuard {
    fn drop(&mut self) {
        INSTALLING.store(false, Ordering::SeqCst);
    }
}

struct TempPath {
    path: PathBuf,
    dir: bool,
    active: bool,
}
impl TempPath {
    fn file(path: PathBuf) -> Self {
        Self { path, dir: false, active: true }
    }
    fn dir(path: PathBuf) -> Self {
        Self { path, dir: true, active: true }
    }
    fn persist(&mut self) {
        self.active = false;
    }
}
impl Drop for TempPath {
    fn drop(&mut self) {
        if self.active {
            if self.dir {
                let _ = std::fs::remove_dir_all(&self.path);
            } else {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConversionProgress {
    pub task: &'static str,
    pub stage: &'static str,
    pub message: String,
    pub current: u64,
    pub total: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConversionOptionsDto {
    pub backend: String,
    pub model: String,
    pub model_resolved: String,
    pub model_exists: bool,
    pub model_version: String,
    pub inference_limit: usize,
    pub candidates: usize,
    pub threads: i32,
    pub gpu_layers: u32,
    pub margin: f64,
    pub live_window: usize,
    pub live_context: usize,
    pub english: bool,
    pub numbers: bool,
}

impl From<ConversionSettings> for ConversionOptionsDto {
    fn from(value: ConversionSettings) -> Self {
        let model_exists = value.model_resolved.is_file();
        Self {
            backend: value.backend,
            model: value.model,
            model_resolved: value.model_resolved.display().to_string(),
            model_exists,
            model_version: value.model_version,
            inference_limit: value.inference_limit,
            candidates: value.candidates,
            threads: value.threads,
            gpu_layers: value.gpu_layers,
            margin: value.margin,
            live_window: value.live_window,
            live_context: value.live_context,
            english: value.english,
            numbers: value.numbers,
        }
    }
}

impl ConversionOptionsDto {
    fn to_core(&self) -> ConversionSettings {
        ConversionSettings {
            backend: self.backend.clone(),
            model: self.model.clone(),
            model_resolved: PathBuf::from(&self.model_resolved),
            model_version: self.model_version.clone(),
            inference_limit: self.inference_limit,
            candidates: self.candidates,
            threads: self.threads,
            gpu_layers: self.gpu_layers,
            margin: self.margin,
            live_window: self.live_window,
            live_context: self.live_context,
            english: self.english,
            numbers: self.numbers,
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConversionPageState {
    pub settings_path: Option<String>,
    pub settings_exists: bool,
    pub editable: bool,
    pub dictionary_path: Option<String>,
    pub dictionary_exists: bool,
    pub dictionary_has_pos: Option<bool>,
    pub options: ConversionOptionsDto,
}

fn is_editable_json(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("jsonc"))
}

fn ensure_settings_jsonc(path: &Path) -> Result<(), String> {
    if !is_editable_json(path) {
        return Err(format!("{}: settings.jsonc 以外はここで変更できません", path.display()));
    }
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, "{\n}\n").map_err(|e| format!("{}: {e}", path.display()))
}

fn build_state(files: &Files) -> Result<ConversionPageState, String> {
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?;
    let settings_exists = settings_path.exists();
    let editable = is_editable_json(settings_path);
    let options = ConversionOptionsDto::from(conversion_settings(settings_path)?);
    let dictionary = files.dictionary();
    let dictionary_exists = dictionary.as_deref().is_some_and(Path::exists);
    let dictionary_has_pos = match dictionary.as_deref() {
        Some(path) if path.is_file() => Dictionary::compiled_has_pos(path).ok(),
        _ => None,
    };
    Ok(ConversionPageState {
        settings_path: Some(settings_path.display().to_string()),
        settings_exists,
        editable,
        dictionary_path: dictionary.map(|p| p.display().to_string()),
        dictionary_exists,
        dictionary_has_pos,
        options,
    })
}

fn emit_progress(app: &AppHandle, progress: ConversionProgress) {
    let _ = app.emit_to("main", PROGRESS_EVENT, progress);
}

fn http_client() -> Result<reqwest::Client, String> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::Client::builder()
        .user_agent("kakiume-tool")
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP クライアントの初期化に失敗しました: {e}"))
}

#[tauri::command]
pub fn conversion_load(files: State<Files>) -> Result<ConversionPageState, String> {
    build_state(&files)
}

#[tauri::command]
pub fn conversion_save(files: State<Files>, options: ConversionOptionsDto) -> Result<ConversionPageState, String> {
    let path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?;
    ensure_settings_jsonc(path)?;
    save_conversion_settings(path, &options.to_core())?;
    build_state(&files)
}

async fn resolve_mozc_ref(client: &reqwest::Client) -> String {
    let Ok(resp) = client
        .get("https://api.github.com/repos/google/mozc/commits?sha=master&path=src/data/dictionary_oss&per_page=1")
        .timeout(Duration::from_secs(15))
        .send()
        .await
    else {
        return "master".into();
    };
    if !resp.status().is_success() {
        return "master".into();
    }
    let Ok(bytes) = resp.bytes().await else {
        return "master".into();
    };
    let Ok(commits) = serde_json::from_slice::<Vec<serde_json::Value>>(&bytes) else {
        return "master".into();
    };
    commits
        .first()
        .and_then(|c| c.get("sha"))
        .and_then(|v| v.as_str())
        .filter(|sha| sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_owned)
        .unwrap_or_else(|| "master".into())
}

#[tauri::command]
pub async fn conversion_install_mozc(
    app: AppHandle,
    files: State<'_, Files>,
) -> Result<ConversionPageState, String> {
    let _guard = InstallGuard::acquire()?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?
        .to_path_buf();
    ensure_settings_jsonc(&settings_path)?;
    let folder = files
        .folder()
        .ok_or("設定フォルダーの場所がわかりません")?
        .to_path_buf();
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;

    let client = http_client()?;

    emit_progress(
        &app,
        ConversionProgress {
            task: "mozc",
            stage: "download",
            message: "Mozc の最新版を確認しています…".into(),
            current: 0,
            total: Some(MOZC_FILES.len() as u64),
        },
    );

    let git_ref = resolve_mozc_ref(&client).await;
    let tmp_dir_path = folder.join(format!(".mozc-oss-tmp-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir_path)
        .map_err(|e| format!("{}: {e}", tmp_dir_path.display()))?;
    let _tmp_dir_guard = TempPath::dir(tmp_dir_path.clone());

    for (idx, name) in MOZC_FILES.iter().enumerate() {
        emit_progress(
            &app,
            ConversionProgress {
                task: "mozc",
                stage: "download",
                message: format!("ダウンロード中 ({}/{}) : {name}", idx + 1, MOZC_FILES.len()),
                current: idx as u64,
                total: Some(MOZC_FILES.len() as u64),
            },
        );
        let url = format!(
            "https://raw.githubusercontent.com/google/mozc/{git_ref}/src/data/dictionary_oss/{name}"
        );
        let resp = client
            .get(&url)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| format!("{name} の取得に失敗しました: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("{name} の取得に失敗しました (HTTP {})", resp.status()));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("{name} の読み込みに失敗しました: {e}"))?;
        let dest = tmp_dir_path.join(name);
        std::fs::write(&dest, &bytes).map_err(|e| format!("{}: {e}", dest.display()))?;
    }

    emit_progress(
        &app,
        ConversionProgress {
            task: "mozc",
            stage: "compile",
            message: "Mozc 辞書をコンパイルしています…".into(),
            current: MOZC_FILES.len() as u64,
            total: Some(MOZC_FILES.len() as u64),
        },
    );

    let target = folder.join("mozc.kdict");
    let tmp_kdict_path = folder.join(format!(".mozc.kdict.tmp.{}", std::process::id()));
    let mut tmp_kdict_guard = TempPath::file(tmp_kdict_path.clone());
    let src_dir = tmp_dir_path.clone();
    let out_file = tmp_kdict_path.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let dictionary = Dictionary::load_mozc_oss(&src_dir)?;
        dictionary.write_compiled(&out_file)
    })
    .await
    .map_err(|e| e.to_string())??;

    std::fs::rename(&tmp_kdict_path, &target)
        .map_err(|e| format!("{}: {e}", target.display()))?;
    tmp_kdict_guard.persist();

    emit_progress(
        &app,
        ConversionProgress {
            task: "mozc",
            stage: "configure",
            message: "settings.jsonc を更新しています…".into(),
            current: MOZC_FILES.len() as u64,
            total: Some(MOZC_FILES.len() as u64),
        },
    );

    files.choose_dictionary(target, "mozc.kdict")?;
    build_state(&files)
}

#[tauri::command]
pub async fn conversion_install_zenz(
    app: AppHandle,
    files: State<'_, Files>,
    variant: String,
) -> Result<ConversionPageState, String> {
    let _guard = InstallGuard::acquire()?;
    let spec = zenz_variant(&variant)?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?
        .to_path_buf();
    ensure_settings_jsonc(&settings_path)?;
    let folder = files
        .folder()
        .ok_or("設定フォルダーの場所がわかりません")?
        .to_path_buf();
    let models_dir = folder.join("models");
    std::fs::create_dir_all(&models_dir)
        .map_err(|e| format!("{}: {e}", models_dir.display()))?;

    let client = http_client()?;

    emit_progress(
        &app,
        ConversionProgress {
            task: "zenz",
            stage: "download",
            message: format!("{} をダウンロードしています…", spec.filename),
            current: 0,
            total: None,
        },
    );

    let mut resp = client
        .get(spec.url)
        .send()
        .await
        .map_err(|e| format!("zenz モデルのダウンロード開始に失敗しました: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "zenz モデルのダウンロードに失敗しました (HTTP {})",
            resp.status()
        ));
    }

    let total = resp.content_length();
    let tmp_path = models_dir.join(format!(".{}.tmp.{}", spec.filename, std::process::id()));
    let mut tmp_guard = TempPath::file(tmp_path.clone());
    let mut file =
        std::fs::File::create(&tmp_path).map_err(|e| format!("{}: {e}", tmp_path.display()))?;

    let mut downloaded: u64 = 0;
    let mut last_emitted: u64 = 0;
    let mut header = [0u8; 4];
    let mut header_len = 0usize;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("ダウンロード中に通信が途切れました: {e}"))?
    {
        if header_len < 4 {
            let take = (4 - header_len).min(chunk.len());
            header[header_len..header_len + take].copy_from_slice(&chunk[..take]);
            header_len += take;
        }
        file.write_all(&chunk)
            .map_err(|e| format!("{}: {e}", tmp_path.display()))?;
        downloaded += chunk.len() as u64;
        if downloaded - last_emitted >= 256 * 1024 || total.is_some_and(|t| downloaded >= t) {
            last_emitted = downloaded;
            emit_progress(
                &app,
                ConversionProgress {
                    task: "zenz",
                    stage: "download",
                    message: format!("{} をダウンロード中…", spec.filename),
                    current: downloaded,
                    total,
                },
            );
        }
    }
    file.flush()
        .map_err(|e| format!("{}: {e}", tmp_path.display()))?;
    drop(file);

    if header_len < 4 || &header != b"GGUF" || downloaded < 1024 * 1024 {
        return Err("ダウンロードしたファイルが有効な GGUF モデルではありません".into());
    }

    let target = models_dir.join(spec.filename);
    std::fs::rename(&tmp_path, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    tmp_guard.persist();

    emit_progress(
        &app,
        ConversionProgress {
            task: "zenz",
            stage: "configure",
            message: "settings.jsonc を更新しています…".into(),
            current: downloaded,
            total,
        },
    );

    let mut current = conversion_settings(&settings_path)?;
    current.backend = "zenz".into();
    current.model = format!("models/{}", spec.filename);
    current.model_version = spec.version.into();
    save_conversion_settings(&settings_path, &current)?;

    build_state(&files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Options, Page};

    #[test]
    fn loads_defaults_and_saves_conversion_settings() {
        let dir = std::env::temp_dir().join(format!("kakiume-conv-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.jsonc");
        let files = Files::new(Options {
            page: Page::Conversion,
            settings: Some(settings.clone()),
            register: None,
        });

        let initial = build_state(&files).unwrap();
        assert!(!initial.settings_exists);
        assert!(initial.editable);
        assert_eq!(initial.options.backend, "zenz");
        assert!(!initial.dictionary_exists);

        ensure_settings_jsonc(&settings).unwrap();
        let mut edited = initial.options.clone();
        edited.backend = "dictionary".into();
        edited.threads = 4;
        edited.english = false;
        save_conversion_settings(&settings, &edited.to_core()).unwrap();

        let reloaded = build_state(&files).unwrap();
        assert!(reloaded.settings_exists);
        assert_eq!(reloaded.options.backend, "dictionary");
        assert_eq!(reloaded.options.threads, 4);
        assert!(!reloaded.options.english);

        let dict = dir.join("mozc.kdict");
        std::fs::write(&dict, "dummy").unwrap();
        files.choose_dictionary(dict.clone(), "mozc.kdict").unwrap();
        let after_dict = build_state(&files).unwrap();
        assert_eq!(after_dict.dictionary_path.as_deref(), Some(dict.to_string_lossy().as_ref()));
        assert!(after_dict.dictionary_exists);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn zenz_variant_rejects_unknown_name() {
        assert_eq!(zenz_variant("v3").unwrap().version, "v3");
        assert_eq!(zenz_variant("v3.2").unwrap().version, "v3.2");
        assert!(zenz_variant("v1").is_err());
    }

    #[test]
    fn http_client_initializes_tls_provider() {
        assert!(http_client().is_ok());
    }
}
