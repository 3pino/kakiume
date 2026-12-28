//! Conversion settings editor and one-click installers for the Mozc OSS dictionary, additional dictionaries, and zenz GGUF model.
use crate::commands::{open_path_in_os, Files};
use kakiume_core::{
    conversion_settings, dictionary_is_disabled, disabled_dictionaries, folder_custom_dictionaries, layout,
    remove_binary_dictionary, save_conversion_settings, set_dictionary_enabled, ConversionSettings,
    Dictionary,
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_update_restart::{UpdateRestartExt, WorkGuard, WorkKind};
use tokio::sync::watch;

const PROGRESS_EVENT: &str = "kakiume://conversion-progress";

const MOZC_FILES: [(&str, &str); 15] = [
    ("dictionary_oss", "id.def"),
    ("dictionary_oss", "connection_single_column.txt"),
    ("dictionary_oss", "dictionary00.txt"),
    ("dictionary_oss", "dictionary01.txt"),
    ("dictionary_oss", "dictionary02.txt"),
    ("dictionary_oss", "dictionary03.txt"),
    ("dictionary_oss", "dictionary04.txt"),
    ("dictionary_oss", "dictionary05.txt"),
    ("dictionary_oss", "dictionary06.txt"),
    ("dictionary_oss", "dictionary07.txt"),
    ("dictionary_oss", "dictionary08.txt"),
    ("dictionary_oss", "dictionary09.txt"),
    ("rules", "special_pos.def"),
    ("rules", "segmenter.def"),
    ("rules", "boundary.def"),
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

/// Tells the installation that is running that an update is about to quit the tool
static INTERRUPT: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::channel(()).0);

/// One installation with downloads: the only one at a time, and work that an update asks about before it quits. `W`
/// is what registers that work: the plugin's guard, or nothing in the tests, which have no app
struct Installation<W = WorkGuard> {
    interrupted: watch::Receiver<()>,
    _work: W,
    _guard: InstallGuard,
}

impl Installation {
    fn start(app: &AppHandle) -> Result<Self, String> {
        Self::holding(|| app.update_restart().begin(WorkKind::Download))
    }
}

impl<W> Installation<W> {
    /// `work` is registered only once this is the only installation
    fn holding(work: impl FnOnce() -> W) -> Result<Self, String> {
        let guard = InstallGuard::acquire()?;
        Ok(Self {
            interrupted: INTERRUPT.subscribe(),
            _work: work(),
            _guard: guard,
        })
    }

    /// What `request` gives, unless an update quits the tool first: the caller then returns, which removes its
    /// temporary files
    async fn unless_interrupted<T>(&mut self, request: impl Future<Output = T>) -> Result<T, String> {
        tokio::select! {
            biased;
            _ = self.interrupted.changed() => Err("中断しました".into()),
            done = request => Ok(done),
        }
    }
}

/// Before an update quits the tool: stops the download. A dictionary that is being compiled is waited for, within the
/// 10 seconds the plugin lets an interruption take; what is left of it then is removed
pub fn interrupt_installation() {
    let _ = INTERRUPT.send(());
    let until = Instant::now() + Duration::from_secs(8);
    while INSTALLING.load(Ordering::SeqCst) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    for path in temps().drain(..) {
        remove_temp(&path);
    }
}

/// The temporary files and folders in use
static TEMPS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn temps() -> MutexGuard<'static, Vec<PathBuf>> {
    TEMPS.lock().unwrap_or_else(|e| e.into_inner())
}

fn remove_temp(path: &Path) {
    if path.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// A temporary file or folder, removed when dropped unless it was made permanent
struct TempPath {
    path: PathBuf,
    active: bool,
}
impl TempPath {
    fn new(path: PathBuf) -> Self {
        temps().push(path.clone());
        Self { path, active: true }
    }
    fn persist(&mut self) {
        self.active = false;
        temps().retain(|p| *p != self.path);
    }
}
impl Drop for TempPath {
    fn drop(&mut self) {
        if self.active {
            remove_temp(&self.path);
            self.persist();
        }
    }
}

#[derive(Clone, Copy)]
enum SourceFormat {
    Plain,
    Bzip2,
    Gzip,
    ZipCsv {
        entry_suffix: &'static str,
        shift_jis: bool,
    },
}

#[derive(Clone, Copy)]
enum SourceUrl {
    Static(&'static str),
    MozcRepo(&'static str),
    NaistWpdm {
        page: &'static str,
        fallback: &'static str,
    },
}

#[derive(Clone, Copy)]
enum DictBuilder {
    MozcTsv,
    MozcSingleKanji,
    MozcEmoji,
    MozcEmoticon,
    MozcSymbol,
    MozcReadingCorrection,
    KampoCsv,
    MedicalCsv,
    JmdictEnglish,
}

struct ExtraDictSource {
    filename: &'static str,
    url: SourceUrl,
    format: SourceFormat,
}

struct ExtraDictPreset {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    relative_path: &'static str,
    builder: DictBuilder,
    sources: &'static [ExtraDictSource],
}

const EXTRA_DICTIONARIES: &[ExtraDictPreset] = &[
    ExtraDictPreset {
        id: "mozc-single-kanji",
        name: "単漢字辞書（Mozc）",
        description: "Mozc 公式の単漢字データを追加します（google/mozc）。",
        relative_path: "dictionaries/mozc-single-kanji.kdict",
        builder: DictBuilder::MozcSingleKanji,
        sources: &[ExtraDictSource {
            filename: "single_kanji.tsv",
            url: SourceUrl::MozcRepo("src/data/single_kanji/single_kanji.tsv"),
            format: SourceFormat::Plain,
        }],
    },
    ExtraDictPreset {
        id: "mozc-emoji",
        name: "絵文字辞書（Mozc）",
        description: "Mozc 公式の絵文字・Unicode 読みデータを追加します（google/mozc）。",
        relative_path: "dictionaries/mozc-emoji.kdict",
        builder: DictBuilder::MozcEmoji,
        sources: &[
            ExtraDictSource {
                filename: "emoji_data.tsv",
                url: SourceUrl::MozcRepo("src/data/emoji/emoji_data.tsv"),
                format: SourceFormat::Plain,
            },
            ExtraDictSource {
                filename: "manual_emoji_data.tsv",
                url: SourceUrl::MozcRepo("src/data/emoji/manual_emoji_data.tsv"),
                format: SourceFormat::Plain,
            },
        ],
    },
    ExtraDictPreset {
        id: "mozc-emoticon",
        name: "顔文字辞書（Mozc）",
        description: "Mozc 公式の顔文字データを追加します（google/mozc）。",
        relative_path: "dictionaries/mozc-emoticon.kdict",
        builder: DictBuilder::MozcEmoticon,
        sources: &[ExtraDictSource {
            filename: "emoticon.tsv",
            url: SourceUrl::MozcRepo("src/data/emoticon/emoticon.tsv"),
            format: SourceFormat::Plain,
        }],
    },
    ExtraDictPreset {
        id: "mozc-symbol",
        name: "記号辞書（Mozc）",
        description: "Mozc 公式の各種記号データを追加します（google/mozc）。",
        relative_path: "dictionaries/mozc-symbol.kdict",
        builder: DictBuilder::MozcSymbol,
        sources: &[ExtraDictSource {
            filename: "symbol.tsv",
            url: SourceUrl::MozcRepo("src/data/symbol/symbol.tsv"),
            format: SourceFormat::Plain,
        }],
    },
    ExtraDictPreset {
        id: "mozc-reading-correction",
        name: "読み修正辞書（Mozc）",
        description: "「ふいんき→雰囲気」「いちよう→一応」等の誤読補正を追加します（google/mozc）。",
        relative_path: "dictionaries/mozc-reading-correction.kdict",
        builder: DictBuilder::MozcReadingCorrection,
        sources: &[ExtraDictSource {
            filename: "reading_correction.tsv",
            url: SourceUrl::MozcRepo("src/data/dictionary_oss/reading_correction.tsv"),
            format: SourceFormat::Plain,
        }],
    },
    ExtraDictPreset {
        id: "english-reading",
        name: "英語読み辞書（JMdict + CMUdict）",
        description: "「あっぷる→apple」「さーばー→server」等の英語表記読みを追加します（EDRDG / CMUdict）。",
        relative_path: "dictionaries/english-reading.kdict",
        builder: DictBuilder::JmdictEnglish,
        sources: &[
            ExtraDictSource {
                filename: "JMdict_e.xml",
                url: SourceUrl::Static("https://www.edrdg.org/pub/Nihongo/JMdict_e.gz"),
                format: SourceFormat::Gzip,
            },
            ExtraDictSource {
                filename: "cmudict.dict",
                url: SourceUrl::Static(
                    "https://raw.githubusercontent.com/cmusphinx/cmudict/master/cmudict.dict",
                ),
                format: SourceFormat::Plain,
            },
        ],
    },
    ExtraDictPreset {
        id: "ut-basic",
        name: "UT 辞書（基本: Wikipedia・人名・地名）",
        description: "mozcdic-ut の Wikipedia・人名・地名・郵便番号データを追加します（utuhiro78）。",
        relative_path: "dictionaries/ut-basic.kdict",
        builder: DictBuilder::MozcTsv,
        sources: &[
            ExtraDictSource {
                filename: "mozcdic-ut-personal-names.txt",
                url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-personal-names/main/mozcdic-ut-personal-names.txt.bz2"),
                format: SourceFormat::Bzip2,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-place-names.txt",
                url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-place-names/main/mozcdic-ut-place-names.txt.bz2"),
                format: SourceFormat::Bzip2,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-jawiki.txt",
                url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-jawiki/main/mozcdic-ut-jawiki.txt.bz2"),
                format: SourceFormat::Bzip2,
            },
        ],
    },
    ExtraDictPreset {
        id: "ut-sudachidict",
        name: "UT 辞書（SudachiDict）",
        description: "SudachiDict ベースの現代語彙・固有名詞を追加します（mozcdic-ut-sudachidict）。",
        relative_path: "dictionaries/ut-sudachidict.kdict",
        builder: DictBuilder::MozcTsv,
        sources: &[ExtraDictSource {
            filename: "mozcdic-ut-sudachidict.txt",
            url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-sudachidict/main/mozcdic-ut-sudachidict.txt.bz2"),
            format: SourceFormat::Bzip2,
        }],
    },
    ExtraDictPreset {
        id: "ut-neologd",
        name: "UT 辞書（NEologd）",
        description: "Web 由来の新語・固有名詞を追加します（mozcdic-ut-neologd）。",
        relative_path: "dictionaries/ut-neologd.kdict",
        builder: DictBuilder::MozcTsv,
        sources: &[ExtraDictSource {
            filename: "mozcdic-ut-neologd.txt",
            url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-neologd/main/mozcdic-ut-neologd.txt.bz2"),
            format: SourceFormat::Bzip2,
        }],
    },
    ExtraDictPreset {
        id: "ut-general",
        name: "UT 辞書（SKK・EDICT2・Canna）",
        description: "SKK-JISYO・EDICT2・alt-cannadic 由来の語彙を追加します（utuhiro78）。",
        relative_path: "dictionaries/ut-general.kdict",
        builder: DictBuilder::MozcTsv,
        sources: &[
            ExtraDictSource {
                filename: "mozcdic-ut-skk-jisyo.txt",
                url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-skk-jisyo/main/mozcdic-ut-skk-jisyo.txt.bz2"),
                format: SourceFormat::Bzip2,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-edict2.txt",
                url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-edict2/main/mozcdic-ut-edict2.txt.bz2"),
                format: SourceFormat::Bzip2,
            },
            ExtraDictSource {
                filename: "mozcdic-ut-alt-cannadic.txt",
                url: SourceUrl::Static("https://raw.githubusercontent.com/utuhiro78/mozcdic-ut-alt-cannadic/main/mozcdic-ut-alt-cannadic.txt.bz2"),
                format: SourceFormat::Bzip2,
            },
        ],
    },
    ExtraDictPreset {
        id: "kampo",
        name: "漢方・生薬辞書（KNApSAcK KAMPO）",
        description: "漢方処方・生薬名を追加します（NBDC KNApSAcK KAMPO、CC BY-SA 2.1 JP）。",
        relative_path: "dictionaries/kampo.kdict",
        builder: DictBuilder::KampoCsv,
        sources: &[
            ExtraDictSource {
                filename: "knapsack_kampo_core.csv",
                url: SourceUrl::Static(
                    "https://dbarchive.biosciencedbc.jp/data/knapsack-kampo/LATEST/knapsack_kampo_core.zip",
                ),
                format: SourceFormat::ZipCsv {
                    entry_suffix: "knapsack_kampo_core.csv",
                    shift_jis: true,
                },
            },
            ExtraDictSource {
                filename: "knapsack_kampo_syoyaku.csv",
                url: SourceUrl::Static(
                    "https://dbarchive.biosciencedbc.jp/data/knapsack-kampo/LATEST/knapsack_kampo_syoyaku.zip",
                ),
                format: SourceFormat::ZipCsv {
                    entry_suffix: "knapsack_kampo_syoyaku.csv",
                    shift_jis: true,
                },
            },
        ],
    },
    ExtraDictPreset {
        id: "medical",
        name: "医療・医薬品辞書（万病・百薬）",
        description: "NAIST 万病辞書・百薬辞書の病名・医薬品名を追加します（CC BY 4.0）。",
        relative_path: "dictionaries/medical.kdict",
        builder: DictBuilder::MedicalCsv,
        sources: &[
            ExtraDictSource {
                filename: "MANBYO_20210602.csv",
                url: SourceUrl::NaistWpdm {
                    page: "https://sociocom.naist.jp/download/manbyo_202106/",
                    fallback: "https://sociocom.naist.jp/download/manbyo_202106/?wpdmdl=3284",
                },
                format: SourceFormat::ZipCsv {
                    entry_suffix: "MANBYO_20210602.csv",
                    shift_jis: false,
                },
            },
            ExtraDictSource {
                filename: "HYAKUYAKU_20210706.csv",
                url: SourceUrl::NaistWpdm {
                    page: "https://sociocom.naist.jp/download/hyakuyaku_202107/",
                    fallback: "https://sociocom.naist.jp/download/hyakuyaku_202107/?wpdmdl=3443",
                },
                format: SourceFormat::ZipCsv {
                    entry_suffix: "HYAKUYAKU_20210706.csv",
                    shift_jis: false,
                },
            },
        ],
    },
    ExtraDictPreset {
        id: "ime-memes",
        name: "インターネットミーム・サブカル辞書",
        description: "ネットスラング・サブカル用語を追加します（maebahesioru/ime-dictionaries）。",
        relative_path: "dictionaries/ime-memes.kdict",
        builder: DictBuilder::MozcTsv,
        sources: &[ExtraDictSource {
            filename: "all_ime_dictionary.txt",
            url: SourceUrl::Static("https://raw.githubusercontent.com/maebahesioru/ime-dictionaries/main/all_ime_dictionary.txt"),
            format: SourceFormat::Plain,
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
    pub relative_path: String,
    pub resolved_path: String,
    pub installed: bool,
    pub enabled: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomDictionaryDto {
    pub name: String,
    pub relative_path: String,
    pub resolved_path: String,
    pub enabled: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CustomTsvInput {
    pub path: Option<String>,
    pub name: Option<String>,
    pub content: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomTsvInfo {
    pub name: String,
    pub entries: usize,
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
    pub custom_dictionaries_dir: Option<String>,
    pub extra_dictionaries: Vec<ExtraDictionaryDto>,
    pub custom_dictionaries: Vec<CustomDictionaryDto>,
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
    let folder = files.folder();
    let disabled = disabled_dictionaries(settings_path).unwrap_or_default();
    let base_mozc = folder
        .map(|dir| layout::app_path(dir, "dictionaries/mozc.kdict"))
        .filter(|p| p.is_file());
    let dictionary = base_mozc.or_else(|| files.dictionary());
    let dictionary_exists = dictionary.as_deref().is_some_and(Path::exists);
    let dictionary_has_pos = match dictionary.as_deref() {
        Some(path) if path.is_file() => Dictionary::compiled_has_pos(path).ok(),
        _ => None,
    };
    let extra_dictionaries = EXTRA_DICTIONARIES
        .iter()
        .map(|preset| {
            let resolved = folder.map(|dir| layout::app_path(dir, preset.relative_path));
            let installed = resolved.as_deref().is_some_and(Path::is_file);
            let enabled = installed
                && folder.zip(resolved.as_deref()).is_some_and(|(dir, path)| {
                    !dictionary_is_disabled(path, dir, &disabled)
                });
            ExtraDictionaryDto {
                id: preset.id.into(),
                name: preset.name.into(),
                description: preset.description.into(),
                relative_path: preset.relative_path.into(),
                resolved_path: resolved
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| preset.relative_path.into()),
                installed,
                enabled,
            }
        })
        .collect();
    let custom_dir = folder.map(|dir| layout::user_path(dir, "custom-dictionaries"));
    if let Some(dir) = custom_dir.as_deref() {
        if folder.is_some_and(Path::exists) && !dir.exists() {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    let custom_dictionaries = folder
        .and_then(|dir| {
            let dicts = folder_custom_dictionaries(dir).ok()?;
            Some(
                dicts
                    .into_iter()
                    .filter_map(|path| {
                        let name = path.file_name()?.to_str()?.to_owned();
                        let relative_path = format!("custom-dictionaries/{name}");
                        let enabled = !dictionary_is_disabled(&path, dir, &disabled);
                        Some(CustomDictionaryDto {
                            name,
                            relative_path,
                            resolved_path: path.display().to_string(),
                            enabled,
                        })
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    Ok(ConversionPageState {
        settings_path: Some(settings_path.display().to_string()),
        settings_exists,
        editable,
        dictionary_path: dictionary.map(|p| p.display().to_string()),
        dictionary_exists,
        dictionary_has_pos,
        custom_dictionaries_dir: custom_dir.map(|p| p.display().to_string()),
        extra_dictionaries,
        custom_dictionaries,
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

async fn resolve_mozc_ref_for(client: &reqwest::Client, repo_path: &str) -> String {
    let url = format!(
        "https://api.github.com/repos/google/mozc/commits?sha=master&path={repo_path}&per_page=1"
    );
    let Ok(resp) = client
        .get(&url)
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

async fn resolve_mozc_ref(client: &reqwest::Client) -> String {
    resolve_mozc_ref_for(client, "src/data/dictionary_oss").await
}

fn extract_wpdm_download_url(html: &str) -> Option<String> {
    let marker = "data-downloadurl=\"";
    let start = html.find(marker)? + marker.len();
    let end = html[start..].find('"')? + start;
    let raw = html[start..end].replace("&amp;", "&");
    raw.starts_with("https://").then_some(raw)
}

async fn resolve_source_url(
    client: &reqwest::Client,
    mozc_ref: &mut Option<String>,
    url: SourceUrl,
) -> String {
    match url {
        SourceUrl::Static(u) => u.into(),
        SourceUrl::MozcRepo(rel) => {
            let r = match mozc_ref {
                Some(existing) => existing.clone(),
                None => {
                    let resolved = resolve_mozc_ref_for(client, "src/data").await;
                    *mozc_ref = Some(resolved.clone());
                    resolved
                }
            };
            format!("https://raw.githubusercontent.com/google/mozc/{r}/{rel}")
        }
        SourceUrl::NaistWpdm { page, fallback } => {
            let Ok(resp) = client.get(page).timeout(Duration::from_secs(20)).send().await else {
                return fallback.into();
            };
            if !resp.status().is_success() {
                return fallback.into();
            }
            let Ok(html) = resp.text().await else {
                return fallback.into();
            };
            extract_wpdm_download_url(&html).unwrap_or_else(|| fallback.into())
        }
    }
}

fn decode_shift_jis(bytes: &[u8]) -> String {
    let (decoded, _, _) = encoding_rs::SHIFT_JIS.decode(bytes);
    decoded.into_owned()
}

fn extract_source_to_utf8(raw_path: &Path, format: SourceFormat, txt_path: &Path) -> Result<(), String> {
    match format {
        SourceFormat::Plain => Ok(()),
        SourceFormat::Bzip2 => {
            let src = std::fs::File::open(raw_path)
                .map_err(|e| format!("{}: {e}", raw_path.display()))?;
            let mut reader = bzip2_rs::DecoderReader::new(std::io::BufReader::new(src));
            let mut dst = std::fs::File::create(txt_path)
                .map_err(|e| format!("{}: {e}", txt_path.display()))?;
            std::io::copy(&mut reader, &mut dst)
                .map_err(|e| format!("{} の展開に失敗しました: {e}", raw_path.display()))?;
            Ok(())
        }
        SourceFormat::Gzip => {
            let src = std::fs::File::open(raw_path)
                .map_err(|e| format!("{}: {e}", raw_path.display()))?;
            let mut decoder = flate2::read::GzDecoder::new(std::io::BufReader::new(src));
            let mut dst = std::fs::File::create(txt_path)
                .map_err(|e| format!("{}: {e}", txt_path.display()))?;
            std::io::copy(&mut decoder, &mut dst)
                .map_err(|e| format!("{} の gzip 展開に失敗しました: {e}", raw_path.display()))?;
            Ok(())
        }
        SourceFormat::ZipCsv {
            entry_suffix,
            shift_jis,
        } => {
            let file = std::fs::File::open(raw_path)
                .map_err(|e| format!("{}: {e}", raw_path.display()))?;
            let mut archive = zip::ZipArchive::new(file)
                .map_err(|e| format!("{} の ZIP 読み込みに失敗しました: {e}", raw_path.display()))?;
            let index = (0..archive.len())
                .find(|&i| {
                    archive.by_index(i).is_ok_and(|entry| {
                        let Ok(name) = entry.name() else {
                            return false;
                        };
                        !name.starts_with("__MACOSX") && name.ends_with(entry_suffix)
                    })
                })
                .ok_or_else(|| format!("ZIP 内に {entry_suffix} が見つかりません"))?;
            let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
            let mut raw_bytes = Vec::new();
            entry
                .read_to_end(&mut raw_bytes)
                .map_err(|e| format!("{entry_suffix} の展開に失敗しました: {e}"))?;
            if shift_jis {
                let text = decode_shift_jis(&raw_bytes);
                std::fs::write(txt_path, text.as_bytes())
                    .map_err(|e| format!("{}: {e}", txt_path.display()))?;
            } else {
                std::fs::write(txt_path, &raw_bytes)
                    .map_err(|e| format!("{}: {e}", txt_path.display()))?;
            }
            Ok(())
        }
    }
}

fn compile_extra_preset(builder: DictBuilder, base: &Dictionary, paths: &[PathBuf]) -> Result<Dictionary, String> {
    let read = |path: &Path| -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
    };
    match builder {
        DictBuilder::MozcTsv => {
            let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
            Dictionary::from_mozc_tsv(base, &refs)
        }
        DictBuilder::MozcSingleKanji => Dictionary::from_mozc_single_kanji(base, &read(&paths[0])?),
        DictBuilder::MozcEmoji => {
            let texts: Vec<String> = paths.iter().map(|p| read(p)).collect::<Result<_, _>>()?;
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            Dictionary::from_mozc_emoji(base, &refs)
        }
        DictBuilder::MozcEmoticon => Dictionary::from_mozc_emoticon(base, &read(&paths[0])?),
        DictBuilder::MozcSymbol => Dictionary::from_mozc_symbol(base, &read(&paths[0])?),
        DictBuilder::MozcReadingCorrection => {
            Dictionary::from_mozc_reading_correction(base, &read(&paths[0])?)
        }
        DictBuilder::KampoCsv => {
            let texts: Vec<String> = paths.iter().map(|p| read(p)).collect::<Result<_, _>>()?;
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            Dictionary::from_kampo_csv(base, &refs)
        }
        DictBuilder::MedicalCsv => {
            let texts: Vec<String> = paths.iter().map(|p| read(p)).collect::<Result<_, _>>()?;
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            Dictionary::from_medical_csv(base, &refs)
        }
        DictBuilder::JmdictEnglish => {
            Dictionary::from_jmdict_english_readings(base, &read(&paths[0])?, &read(&paths[1])?)
        }
    }
}

#[tauri::command]
pub async fn conversion_install_mozc(
    app: AppHandle,
    files: State<'_, Files>,
) -> Result<ConversionPageState, String> {
    let mut installation = Installation::start(&app)?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?
        .to_path_buf();
    ensure_settings_jsonc(&settings_path)?;
    let folder = files
        .folder()
        .ok_or("設定フォルダの場所がわかりません")?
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

    let git_ref = installation.unless_interrupted(resolve_mozc_ref(&client)).await?;
    let tmp_dir_path = folder.join(format!(".mozc-oss-tmp-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir_path)
        .map_err(|e| format!("{}: {e}", tmp_dir_path.display()))?;
    let _tmp_dir_guard = TempPath::new(tmp_dir_path.clone());

    for (idx, (subdir, name)) in MOZC_FILES.iter().enumerate() {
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
            "https://raw.githubusercontent.com/google/mozc/{git_ref}/src/data/{subdir}/{name}"
        );
        let resp = installation
            .unless_interrupted(client.get(&url).timeout(Duration::from_secs(60)).send())
            .await?
            .map_err(|e| format!("{name} の取得に失敗しました: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("{name} の取得に失敗しました (HTTP {})", resp.status()));
        }
        let bytes = installation
            .unless_interrupted(resp.bytes())
            .await?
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

    let target = layout::app_path(&folder, "dictionaries/mozc.kdict");
    let dict_dir = target
        .parent()
        .ok_or("辞書フォルダの場所がわかりません")?
        .to_path_buf();
    std::fs::create_dir_all(&dict_dir).map_err(|e| format!("{}: {e}", dict_dir.display()))?;
    let tmp_kdict_path = dict_dir.join(format!(".mozc.kdict.tmp.{}", std::process::id()));
    let mut tmp_kdict_guard = TempPath::new(tmp_kdict_path.clone());
    let src_dir = tmp_dir_path.clone();
    let out_file = tmp_kdict_path.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let dictionary = Dictionary::load_mozc_oss_with_rules(&src_dir)?;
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
            message: "設定を整えています…".into(),
            current: MOZC_FILES.len() as u64,
            total: Some(MOZC_FILES.len() as u64),
        },
    );

    // Clean any legacy explicit entries pointing to old/duplicate mozc.kdict paths.
    for path in ["mozc.kdict", "dictionaries/mozc.kdict", "app/dictionaries/mozc.kdict"] {
        remove_binary_dictionary(&settings_path, path)?;
    }
    files.remember_dictionary(target)?;
    build_state(&files)
}

#[tauri::command]
pub async fn conversion_install_extra_dictionary(
    app: AppHandle,
    files: State<'_, Files>,
    id: String,
) -> Result<ConversionPageState, String> {
    let mut installation = Installation::start(&app)?;
    let preset = extra_dictionary(&id)?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?
        .to_path_buf();
    ensure_settings_jsonc(&settings_path)?;
    let folder = files
        .folder()
        .ok_or("設定フォルダの場所がわかりません")?
        .to_path_buf();
    let base_path = Some(layout::app_path(&folder, "dictionaries/mozc.kdict"))
        .filter(|p| p.is_file())
        .or_else(|| files.dictionary().filter(|p| p.is_file()))
        .ok_or("土台となる Mozc 辞書が見つかりません。先に「変換」ページの「Mozc 最新辞書」をインストールしてください。")?;

    let client = http_client()?;
    let tmp_dir_path = folder.join(format!(".extra-dict-tmp-{}-{}", preset.id, std::process::id()));
    std::fs::create_dir_all(&tmp_dir_path)
        .map_err(|e| format!("{}: {e}", tmp_dir_path.display()))?;
    let _tmp_dir_guard = TempPath::new(tmp_dir_path.clone());

    let mut source_files: Vec<(PathBuf, SourceFormat, PathBuf)> = Vec::with_capacity(preset.sources.len());
    let mut mozc_ref: Option<String> = None;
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
        let url = installation
            .unless_interrupted(resolve_source_url(&client, &mut mozc_ref, source.url))
            .await?;
        let mut resp = installation
            .unless_interrupted(client.get(&url).timeout(Duration::from_secs(300)).send())
            .await?
            .map_err(|e| format!("{} の取得に失敗しました: {e}", source.filename))?;
        if !resp.status().is_success() {
            return Err(format!(
                "{} の取得に失敗しました (HTTP {})",
                source.filename,
                resp.status()
            ));
        }
        let content_total = resp.content_length();
        let download_path = match source.format {
            SourceFormat::Plain => tmp_dir_path.join(source.filename),
            SourceFormat::Bzip2 => tmp_dir_path.join(format!("{}.bz2", source.filename)),
            SourceFormat::Gzip => tmp_dir_path.join(format!("{}.gz", source.filename)),
            SourceFormat::ZipCsv { .. } => tmp_dir_path.join(format!("{}.zip", source.filename)),
        };
        let txt_path = tmp_dir_path.join(source.filename);
        let mut out = std::fs::File::create(&download_path)
            .map_err(|e| format!("{}: {e}", download_path.display()))?;
        let mut downloaded = 0u64;
        let mut last_emitted = 0u64;
        while let Some(chunk) = installation
            .unless_interrupted(resp.chunk())
            .await?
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
        source_files.push((download_path, source.format, txt_path));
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

    let target = layout::app_path(&folder, preset.relative_path);
    let dict_dir = target
        .parent()
        .ok_or("辞書フォルダの場所がわかりません")?;
    std::fs::create_dir_all(dict_dir).map_err(|e| format!("{}: {e}", dict_dir.display()))?;
    let tmp_kdict_path = dict_dir.join(format!(".{}.kdict.tmp.{}", preset.id, std::process::id()));
    let mut tmp_kdict_guard = TempPath::new(tmp_kdict_path.clone());
    let out_file = tmp_kdict_path.clone();
    let builder = preset.builder;
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let mut extracted_paths = Vec::with_capacity(source_files.len());
        for (raw_path, format, txt_path) in source_files {
            extract_source_to_utf8(&raw_path, format, &txt_path)?;
            extracted_paths.push(txt_path);
        }
        let base = Dictionary::load_compiled(&base_path)?;
        let compiled = compile_extra_preset(builder, &base, &extracted_paths)?;
        compiled.write_compiled(&out_file)
    })
    .await
    .map_err(|e| e.to_string())??;

    std::fs::rename(&tmp_kdict_path, &target)
        .map_err(|e| format!("{}: {e}", target.display()))?;
    tmp_kdict_guard.persist();

    let legacy_path = format!("dicts/{}.kdict", preset.id);
    remove_binary_dictionary(&settings_path, &legacy_path)?;
    remove_binary_dictionary(&settings_path, preset.relative_path)?;
    remove_binary_dictionary(&settings_path, &format!("app/{}", preset.relative_path))?;
    set_dictionary_enabled(&settings_path, preset.relative_path, true)?;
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
    let legacy_path = format!("dicts/{}.kdict", preset.id);
    remove_binary_dictionary(settings_path, &legacy_path)?;
    remove_binary_dictionary(settings_path, preset.relative_path)?;
    remove_binary_dictionary(settings_path, &format!("app/{}", preset.relative_path))?;
    set_dictionary_enabled(settings_path, preset.relative_path, true)?;
    if let Some(folder) = files.folder() {
        let targets = [preset.relative_path, legacy_path.as_str()];
        for target in targets.iter().flat_map(|rel| layout::places(folder, rel)) {
            if target.exists() {
                std::fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
            }
        }
    }
    build_state(&files)
}

#[tauri::command]
pub fn conversion_set_dictionary_enabled(
    files: State<Files>,
    target: String,
    enabled: bool,
) -> Result<ConversionPageState, String> {
    let _guard = InstallGuard::acquire()?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?;
    ensure_settings_jsonc(settings_path)?;
    set_dictionary_enabled(settings_path, &target, enabled)?;
    build_state(&files)
}

fn sanitize_custom_name(raw: &str, extensions: &[&str]) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.contains(['/', '\\', '\0'])
        || trimmed == ".."
    {
        return Err(format!("不正なファイル名です: {raw:?}"));
    }
    if !Path::new(trimmed)
        .extension()
        .is_some_and(|e| extensions.iter().any(|extension| e.eq_ignore_ascii_case(extension)))
    {
        return Err(format!("{trimmed}: .tsv ファイルのみ追加できます"));
    }
    Ok(trimmed.to_owned())
}

/// A file that can be added: the page takes `.tsv` only.
fn sanitize_custom_tsv_name(raw: &str) -> Result<String, String> {
    sanitize_custom_name(raw, &["tsv"])
}

fn read_custom_tsv_input(input: &CustomTsvInput) -> Result<(String, String, usize), String> {
    let (name, text) = match (&input.path, &input.content) {
        (Some(raw_path), _) => {
            let src = Path::new(raw_path);
            let fallback_name = src
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("{raw_path}: ファイル名を取得できません"))?;
            let name = sanitize_custom_tsv_name(input.name.as_deref().unwrap_or(fallback_name))?;
            if !src.is_file() {
                return Err(format!("{}: ファイルが見つかりません", src.display()));
            }
            let bytes = std::fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| format!("{name}: UTF-8 として読み込めません"))?;
            (name, text)
        }
        (None, Some(content)) => {
            let raw_name = input
                .name
                .as_deref()
                .ok_or("ファイル名を指定してください")?;
            let name = sanitize_custom_tsv_name(raw_name)?;
            (name, content.clone())
        }
        (None, None) => return Err("ファイルの内容またはパスが必要です".into()),
    };
    let entries = Dictionary::validate_custom_tsv_str(&name, &text)?;
    Ok((name, text, entries))
}

#[tauri::command]
pub fn conversion_validate_custom_tsv(input: CustomTsvInput) -> Result<CustomTsvInfo, String> {
    let (name, _, entries) = read_custom_tsv_input(&input)?;
    Ok(CustomTsvInfo { name, entries })
}

#[tauri::command]
pub fn conversion_save_custom_dictionaries(
    files: State<Files>,
    adds: Vec<CustomTsvInput>,
    removals: Vec<String>,
) -> Result<ConversionPageState, String> {
    let _guard = InstallGuard::acquire()?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?;
    ensure_settings_jsonc(settings_path)?;
    let folder = files.folder().ok_or("設定フォルダの場所がわかりません")?;
    let custom_dir = layout::user_path(folder, "custom-dictionaries");
    std::fs::create_dir_all(&custom_dir).map_err(|e| format!("{}: {e}", custom_dir.display()))?;

    let mut validated_adds = Vec::with_capacity(adds.len());
    for item in &adds {
        let (name, text, _) = read_custom_tsv_input(item)?;
        validated_adds.push((name, text));
    }
    let mut sanitized_removals = Vec::with_capacity(removals.len());
    for name in &removals {
        sanitized_removals.push(sanitize_custom_name(name, &["tsv", "kdict"])?);
    }

    for (name, text) in validated_adds {
        let target = custom_dir.join(&name);
        let tmp = custom_dir.join(format!(".{name}.tmp.{}", std::process::id()));
        let mut tmp_guard = TempPath::new(tmp.clone());
        std::fs::write(&tmp, text.as_bytes()).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &target).map_err(|e| format!("{}: {e}", target.display()))?;
        tmp_guard.persist();
        set_dictionary_enabled(settings_path, &format!("custom-dictionaries/{name}"), true)?;
    }

    for name in sanitized_removals {
        let rel = format!("custom-dictionaries/{name}");
        set_dictionary_enabled(settings_path, &rel, true)?;
        for target in layout::places(folder, &rel) {
            if target.exists() {
                std::fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
            }
        }
    }

    build_state(&files)
}

#[tauri::command]
pub fn conversion_open_custom_dictionaries_folder(files: State<Files>) -> Result<(), String> {
    let folder = files.folder().ok_or("設定フォルダの場所がわかりません")?;
    let custom_dir = layout::user_path(folder, "custom-dictionaries");
    std::fs::create_dir_all(&custom_dir).map_err(|e| format!("{}: {e}", custom_dir.display()))?;
    open_path_in_os(&custom_dir, false)
}

#[tauri::command]
pub async fn conversion_install_zenz(
    app: AppHandle,
    files: State<'_, Files>,
    variant: String,
) -> Result<ConversionPageState, String> {
    let mut installation = Installation::start(&app)?;
    let spec = zenz_variant(&variant)?;
    let settings_path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?
        .to_path_buf();
    ensure_settings_jsonc(&settings_path)?;
    let folder = files
        .folder()
        .ok_or("設定フォルダの場所がわかりません")?
        .to_path_buf();
    let models_dir = layout::app_path(&folder, "models");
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

    let mut resp = installation
        .unless_interrupted(client.get(spec.url).send())
        .await?
        .map_err(|e| format!("zenz モデルのダウンロード開始に失敗しました: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "zenz モデルのダウンロードに失敗しました (HTTP {})",
            resp.status()
        ));
    }

    let total = resp.content_length();
    let tmp_path = models_dir.join(format!(".{}.tmp.{}", spec.filename, std::process::id()));
    let mut tmp_guard = TempPath::new(tmp_path.clone());
    let mut file =
        std::fs::File::create(&tmp_path).map_err(|e| format!("{}: {e}", tmp_path.display()))?;

    let mut downloaded: u64 = 0;
    let mut last_emitted: u64 = 0;
    let mut header = [0u8; 4];
    let mut header_len = 0usize;

    while let Some(chunk) = installation
        .unless_interrupted(resp.chunk())
        .await?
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
    current.model = layout::setting_name(&target, &folder);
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

        let dict = dir.join("dictionaries/mozc.kdict");
        std::fs::create_dir_all(dict.parent().unwrap()).unwrap();
        std::fs::write(&dict, "dummy").unwrap();
        files.remember_dictionary(dict.clone()).unwrap();
        let after_dict = build_state(&files).unwrap();
        assert_eq!(after_dict.dictionary_path.as_deref(), Some(dict.to_string_lossy().as_ref()));
        assert!(after_dict.dictionary_exists);
        assert!(after_dict.extra_dictionaries.iter().all(|d| !d.installed));

        let extra_path = dir.join("dictionaries/ut-basic.kdict");
        std::fs::write(&extra_path, "dummy-extra").unwrap();
        let with_extra = build_state(&files).unwrap();
        let ut_basic = with_extra
            .extra_dictionaries
            .iter()
            .find(|d| d.id == "ut-basic")
            .unwrap();
        assert!(ut_basic.installed);
        assert!(ut_basic.enabled);

        set_dictionary_enabled(&settings, "dictionaries/ut-basic.kdict", false).unwrap();
        let disabled_state = build_state(&files).unwrap();
        let ut_basic_disabled = disabled_state
            .extra_dictionaries
            .iter()
            .find(|d| d.id == "ut-basic")
            .unwrap();
        assert!(ut_basic_disabled.installed);
        assert!(!ut_basic_disabled.enabled);

        // Unknown .kdict files manually placed under dictionaries/ are ignored in customDictionaries.
        std::fs::write(dir.join("dictionaries/custom.kdict"), "dummy-custom").unwrap();
        let without_kdict_custom = build_state(&files).unwrap();
        assert!(without_kdict_custom.custom_dictionaries.is_empty());

        // Creating a .tsv in custom-dictionaries/ surfaces it under customDictionaries.
        let custom_dir = dir.join("custom-dictionaries");
        assert!(custom_dir.is_dir());
        std::fs::write(custom_dir.join("words.tsv"), "かすたむ\tカスタム\n").unwrap();
        let with_custom = build_state(&files).unwrap();
        assert_eq!(with_custom.custom_dictionaries.len(), 1);
        assert_eq!(with_custom.custom_dictionaries[0].name, "words.tsv");
        assert_eq!(
            with_custom.custom_dictionaries[0].relative_path,
            "custom-dictionaries/words.tsv"
        );
        assert!(with_custom.custom_dictionaries[0].enabled);

        assert_eq!(
            sanitize_custom_tsv_name("valid.tsv").unwrap(),
            "valid.tsv"
        );
        assert!(sanitize_custom_tsv_name("../evil.tsv").is_err());
        assert!(sanitize_custom_tsv_name("not-tsv.txt").is_err());

        std::fs::remove_file(&extra_path).unwrap();
        let after_remove = build_state(&files).unwrap();
        let ut_basic_removed = after_remove
            .extra_dictionaries
            .iter()
            .find(|d| d.id == "ut-basic")
            .unwrap();
        assert!(!ut_basic_removed.installed);
        assert!(!ut_basic_removed.enabled);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    // One test for all of it: the lock, the interruption and the temporary files are the process's
    #[test]
    fn an_update_stops_the_download_and_removes_its_temporary_files() {
        let dir = std::env::temp_dir().join(format!("kakiume-interrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, folder, left) = (dir.join(".model.tmp"), dir.join(".mozc.tmp"), dir.join(".compiling.tmp"));

        // A download as the installers run it, waiting for a server that does not answer
        let (started, ready) = std::sync::mpsc::channel();
        let download = {
            let (file, folder) = (file.clone(), folder.clone());
            std::thread::spawn(move || {
                let mut installation = Installation::holding(|| ()).unwrap();
                let _folder = TempPath::new(folder.clone());
                std::fs::create_dir_all(folder.join("inner")).unwrap();
                let _file = TempPath::new(file.clone());
                std::fs::write(&file, "part").unwrap();
                started.send(()).unwrap();
                tauri::async_runtime::block_on(installation.unless_interrupted(std::future::pending::<()>()))
            })
        };
        ready.recv().unwrap();
        assert!(Installation::holding(|| ()).is_err());
        // Left by a step that does not stop when asked (a dictionary being compiled)
        let _left = TempPath::new(left.clone());
        std::fs::write(&left, "part").unwrap();
        // A file that was put in place is not temporary any more
        let kept = dir.join("model.gguf");
        std::fs::write(&kept, "all").unwrap();
        TempPath::new(kept.clone()).persist();

        interrupt_installation();
        assert!(!file.exists() && !folder.exists() && !left.exists());
        assert!(kept.exists());
        assert_eq!(download.join().unwrap(), Err("中断しました".to_owned()));
        // The next one can start, and is not told to stop by the last interruption
        let mut next = Installation::holding(|| ()).unwrap();
        assert_eq!(tauri::async_runtime::block_on(next.unless_interrupted(async { 1 })), Ok(1));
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
            assert!(paths.insert(preset.relative_path));
            assert!(!preset.sources.is_empty());
            assert!(extra_dictionary(preset.id).is_ok());
        }
        assert!(extra_dictionary("unknown").is_err());
    }

    #[test]
    fn extract_source_handles_gzip_and_shift_jis_zip() {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        let dir = std::env::temp_dir().join(format!("kakiume-extract-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let gz_path = dir.join("sample.gz");
        let gz_out = dir.join("sample.xml");
        let mut encoder = GzEncoder::new(std::fs::File::create(&gz_path).unwrap(), Compression::default());
        encoder.write_all(b"<JMdict/>").unwrap();
        encoder.finish().unwrap();
        extract_source_to_utf8(&gz_path, SourceFormat::Gzip, &gz_out).unwrap();
        assert_eq!(std::fs::read_to_string(&gz_out).unwrap(), "<JMdict/>");

        let zip_path = dir.join("kampo.zip");
        let zip_out = dir.join("kampo.csv");
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode("漢方名,読み\n安中散,アンチュウサン\n");
        let mut zw = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        zw.start_file("sub/knapsack_kampo_core.csv", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(&sjis).unwrap();
        zw.finish().unwrap();
        extract_source_to_utf8(
            &zip_path,
            SourceFormat::ZipCsv {
                entry_suffix: "knapsack_kampo_core.csv",
                shift_jis: true,
            },
            &zip_out,
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&zip_out).unwrap(),
            "漢方名,読み\n安中散,アンチュウサン\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn http_client_initializes_tls_provider() {
        assert!(http_client().is_ok());
    }
}
