//! Conversion settings editor and one-click installers for the Mozc OSS dictionary, additional dictionaries, and zenz GGUF model.
use crate::commands::Files;
use kakiume_core::{
    add_binary_dictionary, configured_binary_dictionaries, conversion_settings,
    remove_binary_dictionary, save_conversion_settings, ConversionSettings, Dictionary,
};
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

const ZENZ_V3_2: ZenzVariant = ZenzVariant {
    version: "v3.2",
    filename: "zenz-v3.2-small-Q5_K_M.gguf",
    url: "https://huggingface.co/Miwa-Keita/zenz-v3.2-small-gguf/resolve/main/ggml-model-Q5_K_M.gguf",
};

fn zenz_variant(variant: &str) -> Result<&'static ZenzVariant, String> {
    match variant {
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

struct ExtraDictSource {
    filename: &'static str,
    url: &'static str,
    bzip2: bool,
}

struct ExtraDictPreset {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    setting_path: &'static str,
    sources: &'static [ExtraDictSource],
}

const EXTRA_DICTIONARIES: &[ExtraDictPreset] = &[
    ExtraDictPreset {
        id: "ut-basic",
        name: "UT 辞書（基本: Wikipedia・人名・地名）",
        description: "mozcdic-ut の Wikipedia・人名・地名・郵便番号データを追加します（utuhiro78）。",
        setting_path: "dicts/ut-basic.kdict",
        sources: &[
            ExtraDictSource {
                filename: "mozcdic-ut-personal-names.txt",
                url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-personal-names/main/mozcdic-ut-personal-names.txt.bz2",
                bzip2: true,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-place-names.txt",
                url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-place-names/main/mozcdic-ut-place-names.txt.bz2",
                bzip2: true,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-jawiki.txt",
                url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-jawiki/main/mozcdic-ut-jawiki.txt.bz2",
                bzip2: true,
            },
        ],
    },
    ExtraDictPreset {
        id: "ut-sudachidict",
        name: "UT 辞書（SudachiDict）",
        description: "SudachiDict ベースの現代語彙・固有名詞を追加します（mozcdic-ut-sudachidict）。",
        setting_path: "dicts/ut-sudachidict.kdict",
        sources: &[ExtraDictSource {
            filename: "mozcdic-ut-sudachidict.txt",
            url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-sudachidict/main/mozcdic-ut-sudachidict.txt.bz2",
            bzip2: true,
        }],
    },
    ExtraDictPreset {
        id: "ut-neologd",
        name: "UT 辞書（NEologd）",
        description: "Web 由来の新語・固有名詞を追加します（mozcdic-ut-neologd）。",
        setting_path: "dicts/ut-neologd.kdict",
        sources: &[ExtraDictSource {
            filename: "mozcdic-ut-neologd.txt",
            url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-neologd/main/mozcdic-ut-neologd.txt.bz2",
            bzip2: true,
        }],
    },
    ExtraDictPreset {
        id: "ut-general",
        name: "UT 辞書（SKK・EDICT2・Canna）",
        description: "SKK-JISYO・EDICT2・alt-cannadic 由来の語彙を追加します（utuhiro78）。",
        setting_path: "dicts/ut-general.kdict",
        sources: &[
            ExtraDictSource {
                filename: "mozcdic-ut-skk-jisyo.txt",
                url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-skk-jisyo/main/mozcdic-ut-skk-jisyo.txt.bz2",
                bzip2: true,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-edict2.txt",
                url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-edict2/main/mozcdic-ut-edict2.txt.bz2",
                bzip2: true,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-alt-cannadic.txt",
                url: "https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-alt-cannadic/main/mozcdic-ut-alt-cannadic.txt.bz2",
                bzip2: true,
            },
        ],
    },
    ExtraDictPreset {
        id: "ime-memes",
        name: "インターネットミーム・サブカル辞書",
        description: "ネットスラング・サブカル用語を追加します（maebahesioru/ime-dictionaries）。",
        setting_path: "dicts/ime-memes.kdict",
        sources: &[ExtraDictSource {
            filename: "all_ime_dictionary.txt",
            url: "https://raw.githubusercontent.com/maebahesioru/ime-dictionaries/main/all_ime_dictionary.txt",
            bzip2: false,
        }],
    },
];

fn extra_dictionary(id: &str) -> Result<&'static ExtraDictPreset, String> {
    EXTRA_DICTIONARIES
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("未知の追加辞書です: {id}"))
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConversionProgress {
    pub task: String,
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
pub struct ExtraDictionaryDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub setting_path: String,
    pub resolved_path: String,
    pub installed: bool,
    pub enabled: bool,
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
    pub extra_dictionaries: Vec<ExtraDictionaryDto>,
    pub options: ConversionOptionsDto,
}

fn is_editable_json(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jsonc"))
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
    let folder = files.folder();
    let configured = configured_binary_dictionaries(settings_path).unwrap_or_default();
    let extra_dictionaries = EXTRA_DICTIONARIES
        .iter()
        .map(|preset| {
            let resolved = folder.map(|dir| dir.join(preset.setting_path));
            let installed = resolved.as_deref().is_some_and(Path::is_file);
            let want = preset.setting_path.replace('\\', "/");
            let enabled = configured.iter().any(|p| p.replace('\\', "/") == want);
            ExtraDictionaryDto {
                id: preset.id.into(),
                name: preset.name.into(),
                description: preset.description.into(),
                setting_path: preset.setting_path.into(),
                resolved_path: resolved
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| preset.setting_path.into()),
                installed,
                enabled,
            }
        })
        .collect();
    Ok(ConversionPageState {
        settings_path: Some(settings_path.display().to_string()),
        settings_exists,
        editable,
        dictionary_path: dictionary.map(|p| p.display().to_string()),
        dictionary_exists,
        dictionary_has_pos,
        extra_dictionaries,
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
            task: "mozc".into(),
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
                task: "mozc".into(),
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
            task: "mozc".into(),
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
            task: "mozc".into(),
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
pub async fn conversion_install_extra_dictionary(
    app: AppHandle,
    files: State<'_, Files>,
    id: String,
) -> Result<ConversionPageState, String> {
    let _guard = InstallGuard::acquire()?;
    let preset = extra_dictionary(&id)?;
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
    let base_path = files
        .dictionary()
        .filter(|p| p.is_file())
        .ok_or("土台となる Mozc 辞書が見つかりません。先に上の「Mozc 最新辞書」をインストールしてください。")?;

    let client = http_client()?;
    let tmp_dir_path = folder.join(format!(".extra-dict-tmp-{}-{}", preset.id, std::process::id()));
    std::fs::create_dir_all(&tmp_dir_path)
        .map_err(|e| format!("{}: {e}", tmp_dir_path.display()))?;
    let _tmp_dir_guard = TempPath::dir(tmp_dir_path.clone());

    let mut source_files: Vec<(PathBuf, bool, PathBuf)> = Vec::with_capacity(preset.sources.len());
    let total_sources = preset.sources.len() as u64;
    for (idx, source) in preset.sources.iter().enumerate() {
        emit_progress(
            &app,
            ConversionProgress {
                task: preset.id.into(),
                stage: "download",
                message: format!(
                    "{} をダウンロードしています… ({}/{})",
                    source.filename,
                    idx + 1,
                    total_sources
                ),
                current: idx as u64,
                total: Some(total_sources),
            },
        );
        let mut resp = client
            .get(source.url)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|e| format!("{} の取得に失敗しました: {e}", source.filename))?;
        if !resp.status().is_success() {
            return Err(format!(
                "{} の取得に失敗しました (HTTP {})",
                source.filename,
                resp.status()
            ));
        }
        let content_total = resp.content_length();
        let download_path = if source.bzip2 {
            tmp_dir_path.join(format!("{}.bz2", source.filename))
        } else {
            tmp_dir_path.join(source.filename)
        };
        let txt_path = tmp_dir_path.join(source.filename);
        let mut out = std::fs::File::create(&download_path)
            .map_err(|e| format!("{}: {e}", download_path.display()))?;
        let mut downloaded = 0u64;
        let mut last_emitted = 0u64;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("{} のダウンロード中に通信が途切れました: {e}", source.filename))?
        {
            out.write_all(&chunk)
                .map_err(|e| format!("{}: {e}", download_path.display()))?;
            downloaded += chunk.len() as u64;
            if downloaded - last_emitted >= 256 * 1024
                || content_total.is_some_and(|t| downloaded >= t)
            {
                last_emitted = downloaded;
                let mb = downloaded as f64 / (1024.0 * 1024.0);
                let label = if let Some(total) = content_total {
                    format!(
                        "{} をダウンロード中 ({}/{}) : {:.1} / {:.1} MB",
                        source.filename,
                        idx + 1,
                        total_sources,
                        mb,
                        total as f64 / (1024.0 * 1024.0)
                    )
                } else {
                    format!(
                        "{} をダウンロード中 ({}/{}) : {:.1} MB",
                        source.filename,
                        idx + 1,
                        total_sources,
                        mb
                    )
                };
                emit_progress(
                    &app,
                    ConversionProgress {
                        task: preset.id.into(),
                        stage: "download",
                        message: label,
                        current: downloaded,
                        total: content_total,
                    },
                );
            }
        }
        out.flush()
            .map_err(|e| format!("{}: {e}", download_path.display()))?;
        source_files.push((download_path, source.bzip2, txt_path));
    }

    emit_progress(
        &app,
        ConversionProgress {
            task: preset.id.into(),
            stage: "compile",
            message: format!("{} を展開・コンパイルしています…", preset.name),
            current: 0,
            total: None,
        },
    );

    let target = folder.join(preset.setting_path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let tmp_kdict_path = folder.join(format!(".{}.kdict.tmp.{}", preset.id, std::process::id()));
    let mut tmp_kdict_guard = TempPath::file(tmp_kdict_path.clone());
    let out_file = tmp_kdict_path.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let mut tsv_paths = Vec::with_capacity(source_files.len());
        for (raw_path, is_bz2, txt_path) in source_files {
            if is_bz2 {
                let src = std::fs::File::open(&raw_path)
                    .map_err(|e| format!("{}: {e}", raw_path.display()))?;
                let mut reader = bzip2_rs::DecoderReader::new(std::io::BufReader::new(src));
                let mut dst = std::fs::File::create(&txt_path)
                    .map_err(|e| format!("{}: {e}", txt_path.display()))?;
                std::io::copy(&mut reader, &mut dst)
                    .map_err(|e| format!("{} の展開に失敗しました: {e}", raw_path.display()))?;
            }
            tsv_paths.push(txt_path);
        }
        let base = Dictionary::load_compiled(&base_path)?;
        let path_refs: Vec<&Path> = tsv_paths.iter().map(PathBuf::as_path).collect();
        let compiled = Dictionary::from_mozc_tsv(&base, &path_refs)?;
        compiled.write_compiled(&out_file)
    })
    .await
    .map_err(|e| e.to_string())??;

    std::fs::rename(&tmp_kdict_path, &target)
        .map_err(|e| format!("{}: {e}", target.display()))?;
    tmp_kdict_guard.persist();

    emit_progress(
        &app,
        ConversionProgress {
            task: preset.id.into(),
            stage: "configure",
            message: "settings.jsonc に追加しています…".into(),
            current: total_sources,
            total: Some(total_sources),
        },
    );

    add_binary_dictionary(&settings_path, preset.setting_path)?;
    build_state(&files)
}

#[tauri::command]
pub fn conversion_remove_extra_dictionary(
    files: State<Files>,
    id: String,
) -> Result<ConversionPageState, String> {
    let _guard = InstallGuard::acquire()?;
    let preset = extra_dictionary(&id)?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?;
    ensure_settings_jsonc(settings_path)?;
    remove_binary_dictionary(settings_path, preset.setting_path)?;
    if let Some(folder) = files.folder() {
        let target = folder.join(preset.setting_path);
        if target.exists() {
            std::fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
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
            task: "zenz".into(),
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
                    task: "zenz".into(),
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
            task: "zenz".into(),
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
        assert!(after_dict.extra_dictionaries.iter().all(|d| !d.installed && !d.enabled));

        let extra_path = dir.join("dicts/ut-basic.kdict");
        std::fs::create_dir_all(extra_path.parent().unwrap()).unwrap();
        std::fs::write(&extra_path, "dummy-extra").unwrap();
        add_binary_dictionary(&settings, "dicts/ut-basic.kdict").unwrap();
        let with_extra = build_state(&files).unwrap();
        let ut_basic = with_extra
            .extra_dictionaries
            .iter()
            .find(|d| d.id == "ut-basic")
            .unwrap();
        assert!(ut_basic.installed);
        assert!(ut_basic.enabled);

        remove_binary_dictionary(&settings, "dicts/ut-basic.kdict").unwrap();
        let after_remove = build_state(&files).unwrap();
        let ut_basic_removed = after_remove
            .extra_dictionaries
            .iter()
            .find(|d| d.id == "ut-basic")
            .unwrap();
        assert!(ut_basic_removed.installed);
        assert!(!ut_basic_removed.enabled);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn zenz_variant_rejects_unknown_name() {
        assert_eq!(zenz_variant("v3.2").unwrap().version, "v3.2");
        assert!(zenz_variant("v3").is_err());
        assert!(zenz_variant("v1").is_err());
    }

    #[test]
    fn extra_dictionary_presets_are_valid_and_unique() {
        let mut ids = std::collections::HashSet::new();
        let mut paths = std::collections::HashSet::new();
        for preset in EXTRA_DICTIONARIES {
            assert!(ids.insert(preset.id));
            assert!(paths.insert(preset.setting_path));
            assert!(!preset.sources.is_empty());
            assert!(extra_dictionary(preset.id).is_ok());
        }
        assert!(extra_dictionary("unknown").is_err());
    }

    #[test]
    fn http_client_initializes_tls_provider() {
        assert!(http_client().is_ok());
    }
}
