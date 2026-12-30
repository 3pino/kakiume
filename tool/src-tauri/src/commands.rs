//! What the pages ask of the files: the learning history, the user dictionary and
//! the paths shown in the settings. The pages never touch a file themselves; they
//! read and write the same files the IME does, through kakiume_core.
use crate::options::Options;
use kakiume_core::{layout, learning, userdict, Dictionary, PersonalFiles};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::State;

pub struct Files {
    pub options: Options,
    pub settings_path: Option<PathBuf>,
    pub files: Result<PersonalFiles, String>,
    /// The history journal path and lazily-opened store (`None` when learning is disabled).
    learning_path: Option<PathBuf>,
    history: OnceLock<Option<Result<learning::Store, String>>>,
    /// The character table chosen on the page since the tool started (`settings.jsonc` has it too).
    romaji_choice: Mutex<Option<PathBuf>>,
    /// The symbols table enabled/disabled on the page since the tool started.
    symbols_choice: Mutex<Option<Option<PathBuf>>>,
    /// The key assignments file chosen or created on the page since the tool started.
    bindings_choice: Mutex<Option<PathBuf>>,
    /// The compiled dictionary configured on the conversion page since the tool started.
    dictionary_choice: Mutex<Option<PathBuf>>,
}

impl Files {
    pub fn new(options: Options) -> Self {
        let settings_path = options
            .settings
            .clone()
            .or_else(|| kakiume_core::default_path().ok());
        let files = settings_path
            .as_deref()
            .ok_or_else(|| "cannot find the home directory".to_owned())
            .and_then(kakiume_core::personal_files);
        // Defer reading learning.tsv until a history command runs, so UI starts immediately.
        let learning_path = files.as_ref().ok().and_then(|files| files.learning.clone());
        Self {
            options,
            settings_path,
            files,
            learning_path,
            history: OnceLock::new(),
            romaji_choice: Mutex::new(None),
            symbols_choice: Mutex::new(None),
            bindings_choice: Mutex::new(None),
            dictionary_choice: Mutex::new(None),
        }
    }

    /// The files the settings name (apart from the character table, which `romaji` answers).
    pub fn personal(&self) -> Option<&PersonalFiles> {
        self.files.as_ref().ok()
    }

    /// The folder of the settings file: the character tables are in it.
    pub fn folder(&self) -> Option<&Path> {
        self.settings_path.as_deref()?.parent()
    }

    /// `path` where it is now: a file of the settings folder may have moved since the tool started.
    fn now(&self, path: PathBuf) -> PathBuf {
        match self.folder() {
            Some(folder) => layout::current(&path, folder),
            None => path,
        }
    }

    /// The character table now in use: the one chosen on the page, else the one the settings name.
    pub fn romaji(&self) -> Option<PathBuf> {
        let path = match self.romaji_choice.lock().ok()?.clone() {
            Some(path) => path,
            None => self.files.as_ref().ok()?.romaji.clone()?,
        };
        Some(self.now(path))
    }

    /// Writes `settings.jsonc` to name this character table, and uses it from now on.
    pub fn choose_romaji(&self, path: PathBuf, setting: &str) -> Result<(), String> {
        let settings = self.settings_path.as_deref().ok_or("設定ファイルの場所がわかりません")?;
        kakiume_core::set_setting(settings, "romaji", setting)?;
        *self.romaji_choice.lock().map_err(|e| e.to_string())? = Some(path);
        Ok(())
    }

    /// The file of the rules of the end of the input (`final`), for the tables without `[[final]]`.
    pub fn final_rules(&self) -> Option<PathBuf> {
        Some(self.now(self.files.as_ref().ok()?.final_rules.clone()?))
    }

    /// The symbols table now in use, or `None` when disabled.
    pub fn symbols(&self) -> Option<PathBuf> {
        let path = match self.symbols_choice.lock().ok()?.clone() {
            Some(choice) => choice?,
            None => self.files.as_ref().ok()?.symbols.clone()?,
        };
        Some(self.now(path))
    }

    /// Enables symbol input in `settings.jsonc` (`"symbols": "symbols.tsv"`), creating `symbols.tsv`
    /// from the bundled standard table when it does not exist yet.
    pub fn enable_symbols(&self) -> Result<PathBuf, String> {
        let folder = self.folder().ok_or("設定フォルダの場所がわかりません")?;
        let target = layout::user_path(folder, "symbols.tsv");
        if !target.exists() {
            std::fs::write(&target, kakiume_core::default_symbols())
                .map_err(|error| format!("{}: {error}", target.display()))?;
        }
        self.choose_symbols(target.clone(), &layout::setting_name(&target, folder))?;
        Ok(target)
    }

    /// Writes `settings.jsonc` to name this symbols table, and uses it from now on.
    pub fn choose_symbols(&self, path: PathBuf, setting: &str) -> Result<(), String> {
        let settings = self.settings_path.as_deref().ok_or("設定ファイルの場所がわかりません")?;
        kakiume_core::set_setting(settings, "symbols", setting)?;
        *self.symbols_choice.lock().map_err(|e| e.to_string())? = Some(Some(path));
        Ok(())
    }

    /// The key assignments file now in use, or `None` when the settings name none (the standard ones apply).
    pub fn bindings(&self) -> Option<PathBuf> {
        let path = match self.bindings_choice.lock().ok()?.clone() {
            Some(path) => path,
            None => self.files.as_ref().ok()?.bindings.clone()?,
        };
        Some(self.now(path))
    }

    /// Starts customizing the key assignments: writes `bindings.tsv` from the standard ones when it does not
    /// exist yet, and names it in `settings.jsonc` (`"bindings": "bindings.tsv"`).
    pub fn enable_bindings(&self) -> Result<PathBuf, String> {
        let folder = self.folder().ok_or("設定フォルダの場所がわかりません")?;
        let target = layout::user_path(folder, "bindings.tsv");
        if !target.exists() {
            std::fs::write(&target, kakiume_core::default_bindings())
                .map_err(|error| format!("{}: {error}", target.display()))?;
        }
        self.choose_bindings(target.clone(), &layout::setting_name(&target, folder))?;
        Ok(target)
    }

    /// Writes `settings.jsonc` to name this key assignments file, and uses it from now on.
    pub fn choose_bindings(&self, path: PathBuf, setting: &str) -> Result<(), String> {
        let settings = self.settings_path.as_deref().ok_or("設定ファイルの場所がわかりません")?;
        kakiume_core::set_setting(settings, "bindings", setting)?;
        *self.bindings_choice.lock().map_err(|e| e.to_string())? = Some(path);
        Ok(())
    }

    /// The dictionaries directory (`dictionaries` or `app/dictionaries` in the settings folder), if known.
    pub fn dictionaries_dir(&self) -> Option<PathBuf> {
        Some(layout::app_path(self.folder()?, "dictionaries"))
    }

    /// All active compiled/configured dictionaries currently visible (prioritizing `dictionaries/*.kdict`).
    pub fn dictionaries(&self) -> Vec<PathBuf> {
        let disabled = self
            .settings_path
            .as_deref()
            .and_then(|p| kakiume_core::disabled_dictionaries(p).ok())
            .unwrap_or_default();
        let mut list = self
            .folder()
            .and_then(|dir| {
                let mut files = kakiume_core::folder_dictionaries(dir).ok()?;
                if let Ok(customs) = kakiume_core::folder_custom_dictionaries(dir) {
                    files.extend(customs);
                }
                files.retain(|p| !kakiume_core::dictionary_is_disabled(p, dir, &disabled));
                Some(files)
            })
            .unwrap_or_default();
        let mut seen: HashSet<PathBuf> = list
            .iter()
            .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()))
            .collect();
        let has_mozc = list
            .iter()
            .any(|p| p.file_name().is_some_and(|n| n == "mozc.kdict"));
        if let Ok(guard) = self.dictionary_choice.lock() {
            if let Some(choice) = guard.as_ref() {
                let is_disabled = self
                    .folder()
                    .is_some_and(|dir| kakiume_core::dictionary_is_disabled(choice, dir, &disabled));
                if !is_disabled {
                    let key = std::fs::canonicalize(choice).unwrap_or_else(|_| choice.clone());
                    if seen.insert(key) {
                        list.insert(0, choice.clone());
                    }
                }
            }
        }
        if let Ok(found) = &self.files {
            for path in &found.dictionaries {
                if self
                    .folder()
                    .is_some_and(|dir| kakiume_core::dictionary_is_disabled(path, dir, &disabled))
                {
                    continue;
                }
                if has_mozc
                    && path.file_name().is_some_and(|n| n == "mozc.kdict")
                    && !path.exists()
                {
                    continue;
                }
                let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
                if seen.insert(key) {
                    list.push(path.clone());
                }
            }
        }
        list
    }

    /// The primary compiled dictionary now available from a precomputed list (`mozc.kdict` preferred).
    fn pick_primary(dicts: &[PathBuf]) -> Option<PathBuf> {
        dicts
            .iter()
            .find(|p| p.file_name().is_some_and(|n| n == "mozc.kdict"))
            .cloned()
            .or_else(|| dicts.first().cloned())
    }

    /// The primary compiled dictionary now available, if any (`mozc.kdict` preferred).
    pub fn dictionary(&self) -> Option<PathBuf> {
        if let Some(choice) = self.dictionary_choice.lock().ok()?.clone() {
            return Some(self.now(choice));
        }
        Self::pick_primary(&self.dictionaries())
    }

    /// Remembers a newly installed dictionary path in memory for this session.
    pub fn remember_dictionary(&self, path: PathBuf) -> Result<(), String> {
        *self.dictionary_choice.lock().map_err(|e| e.to_string())? = Some(path);
        Ok(())
    }

    fn user_dictionary(&self) -> Option<PathBuf> {
        let path = self.files.as_ref().ok()?.user_dictionary.clone()?;
        Some(self.now(path))
    }
}

fn text(path: Option<&Path>) -> Option<String> {
    path.map(|path| path.display().to_string())
}

/// A `.tsv` table the tool can switch to (shared by the romaji and symbols pages).
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct TableChoice {
    /// What `settings.jsonc` says for it: the file name (next to `settings.jsonc`) or its path.
    pub name: String,
    pub current: bool,
}

/// Lists `.tsv` files in `folder` that satisfy `is_valid` (excluding `excluded` unless currently in use),
/// plus `current` at the front if it lives outside `folder`.
pub fn list_tables(
    folder: Option<&Path>,
    current: Option<&Path>,
    excluded: &[&Path],
    is_valid: impl Fn(&str, &str) -> bool,
) -> Vec<TableChoice> {
    let mut tables = Vec::new();
    if let Some(folder) = folder {
        // The user's tables are in `user/` or, as earlier versions put them, in the folder itself.
        let mut names: Vec<String> = [folder.join("user"), folder.to_owned()]
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter(|entry| entry.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv")))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        names.sort();
        names.dedup();
        for name in names {
            let path = [folder.join("user").join(&name), folder.join(&name)]
                .into_iter()
                .find(|path| current == Some(path.as_path()))
                .unwrap_or_else(|| layout::user_path(folder, &name));
            let in_use = current == Some(path.as_path());
            if !in_use && excluded.contains(&path.as_path()) {
                continue;
            }
            let reads = std::fs::read_to_string(&path).is_ok_and(|text| is_valid(&text, &name));
            if !in_use && !reads {
                continue;
            }
            tables.push(TableChoice { name, current: in_use });
        }
    }
    if let Some(path) = current.filter(|_| !tables.iter().any(|table| table.current)) {
        tables.insert(0, TableChoice { name: path.display().to_string(), current: true });
    }
    tables
}

/// The file of the table `name` of [`list_tables`], and what `settings.jsonc` says for it.
pub fn table_choice(folder: &Path, name: &str) -> (PathBuf, String) {
    if Path::new(name).is_absolute() {
        return (PathBuf::from(name), name.to_owned());
    }
    let path = layout::user_path(folder, name);
    let setting = layout::setting_name(&path, folder);
    (path, setting)
}

/// Opens a text file with the desktop's default editor.
pub fn open_text_file(path: &Path) -> Result<(), String> {
    let result = if cfg!(windows) {
        tauri_kit::session_end::spawn(std::process::Command::new("notepad.exe").arg(path))
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
    result.map(|_| ()).map_err(|error| format!("{}: {error}", path.display()))
}

// ---- start ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paths {
    settings: Option<String>,
    learning: Option<String>,
    user_dictionary: Option<String>,
    dictionary: Option<String>,
    dictionaries: Vec<String>,
    dictionaries_dir: Option<String>,
    symbols: Option<String>,
    /// Why settings.jsonc could not be read.
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Register {
    reading: String,
    surface: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    page: &'static str,
    /// Set for `--register`: the window shows only the form for one word.
    register: Option<Register>,
    paths: Paths,
    pos_labels: Vec<&'static str>,
}

#[tauri::command]
pub fn start(files: State<Files>) -> Start {
    let (learning, user_dictionary, error) = match &files.files {
        Ok(found) => (
            text(found.learning.as_deref()),
            text(found.user_dictionary.as_deref()),
            None,
        ),
        Err(error) => (None, None, Some(error.clone())),
    };
    let dictionaries = files.dictionaries();
    let dictionary = files
        .dictionary_choice
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| Files::pick_primary(&dictionaries));
    Start {
        page: files.options.page.name(),
        register: files.options.register.clone().map(|(reading, surface)| Register { reading, surface }),
        paths: Paths {
            settings: text(files.settings_path.as_deref()),
            learning,
            user_dictionary,
            dictionary: text(dictionary.as_deref()),
            dictionaries: dictionaries
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
            dictionaries_dir: text(files.dictionaries_dir().as_deref()),
            symbols: text(files.symbols().as_deref()),
            error,
        },
        pos_labels: userdict::Pos::ALL.iter().map(|pos| pos.label()).collect(),
    }
}

// ---- the learning history ----

#[derive(Serialize)]
pub struct CommitPart {
    reading: String,
    surface: String,
    manual: bool,
}

#[derive(Serialize)]
pub struct CommitEntry {
    before: Option<String>,
    reading: String,
    surface: String,
    manual: bool,
}

#[derive(Serialize)]
pub struct Commit {
    id: String,
    reading: String,
    surface: String,
    parts: Vec<CommitPart>,
    entries: Vec<CommitEntry>,
}

impl From<learning::Commit> for Commit {
    fn from(commit: learning::Commit) -> Self {
        Self {
            id: commit.id,
            reading: commit.reading,
            surface: commit.surface,
            parts: commit
                .parts
                .into_iter()
                .map(|part| CommitPart {
                    reading: part.reading,
                    surface: part.surface,
                    manual: part.manual,
                })
                .collect(),
            entries: commit
                .entries
                .into_iter()
                .map(|entry| CommitEntry {
                    before: entry.before,
                    reading: entry.reading,
                    surface: entry.surface,
                    manual: entry.manual,
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
pub struct History {
    /// The latest first.
    commits: Vec<Commit>,
    paused: bool,
}

fn history(files: &Files) -> Result<Option<&learning::Store>, String> {
    let loaded = files.history.get_or_init(|| {
        files
            .learning_path
            .clone()
            .map(|path| {
                let store = learning::Store::open(path, 0.0)?;
                Ok(match files.folder() {
                    Some(folder) => store.in_folder(folder),
                    None => store,
                })
            })
    });
    match loaded {
        None => Ok(None),
        Some(Err(error)) => Err(error.clone()),
        Some(Ok(store)) => Ok(Some(store)),
    }
}

/// The history, or `None` when learning is disabled.
#[tauri::command]
pub fn history_load(files: State<Files>) -> Result<Option<History>, String> {
    let Some(store) = history(&files)? else {
        return Ok(None);
    };
    let paused = store.paused();
    let commits = store.commits()?.into_iter().map(Commit::from).collect();
    Ok(Some(History { commits, paused }))
}

#[tauri::command]
pub fn history_forget(files: State<Files>, id: String) -> Result<(), String> {
    history(&files)?.map_or(Ok(()), |store| store.forget_commit(&id))
}

#[tauri::command]
pub fn history_clear(files: State<Files>) -> Result<(), String> {
    history(&files)?.map_or(Ok(()), |store| store.clear())
}

#[tauri::command]
pub fn history_set_paused(files: State<Files>, paused: bool) -> Result<(), String> {
    history(&files)?.map_or(Ok(()), |store| store.set_paused(paused))
}

// ---- the user dictionary ----

#[derive(Serialize, Deserialize, Clone)]
pub struct Word {
    reading: String,
    surface: String,
    /// The part of speech by its label (名詞, 名詞サ変, ...).
    pos: String,
    comment: String,
}

impl Word {
    fn entry(&self) -> Result<userdict::Entry, String> {
        Ok(userdict::Entry {
            reading: self.reading.clone(),
            surface: self.surface.clone(),
            pos: userdict::Pos::from_label(&self.pos)
                .ok_or_else(|| format!("品詞「{}」は使えません", self.pos))?,
            comment: self.comment.clone(),
        })
    }
}

impl From<userdict::Entry> for Word {
    fn from(entry: userdict::Entry) -> Self {
        Self {
            reading: entry.reading,
            surface: entry.surface,
            pos: entry.pos.label().to_owned(),
            comment: entry.comment,
        }
    }
}

#[derive(Serialize)]
pub struct Dictionary_ {
    words: Vec<Word>,
    /// Lines that could not be read (they are lost on the next save).
    skipped: usize,
    /// The file starts as Kakiume writes it: a word which is not in it was removed.
    complete: bool,
}

/// The user dictionary, or `None` when it is disabled.
#[tauri::command]
pub fn dictionary_load(files: State<Files>) -> Result<Option<Dictionary_>, String> {
    let Some(path) = files.user_dictionary() else {
        return Ok(None);
    };
    let (entries, skipped) = userdict::read(&path)?;
    Ok(Some(Dictionary_ {
        words: entries.into_iter().map(Word::from).collect(),
        skipped,
        complete: userdict::is_complete(&path),
    }))
}

/// Why each word cannot be saved (`None` when it can): its own problem, or being
/// the same reading and surface as an earlier word.
fn problems(words: &[Word]) -> Vec<Option<String>> {
    let mut seen = HashSet::new();
    words
        .iter()
        .map(|word| {
            let problem = word
                .entry()
                .map_or_else(Some, |entry| entry.problem().map(str::to_owned));
            if problem.is_some() {
                return problem;
            }
            (!seen.insert((word.reading.clone(), word.surface.clone())))
                .then(|| "同じ読みと表記が重複しています".to_owned())
        })
        .collect()
}

#[tauri::command]
pub fn dictionary_check(words: Vec<Word>) -> Vec<Option<String>> {
    problems(&words)
}

fn save(path: &Path, words: &[Word]) -> Result<(), String> {
    if let Some((at, problem)) = problems(words)
        .into_iter()
        .enumerate()
        .find_map(|(at, problem)| problem.map(|problem| (at, problem)))
    {
        return Err(format!("{} 行目: {problem}", at + 1));
    }
    let entries = words.iter().map(Word::entry).collect::<Result<Vec<_>, _>>()?;
    userdict::write(path, &entries)
}

#[tauri::command]
pub fn dictionary_save(files: State<Files>, words: Vec<Word>) -> Result<(), String> {
    let path = files
        .user_dictionary()
        .ok_or("ユーザー辞書は無効です（settings.jsonc の user_dictionary）。")?;
    save(&path, &words)
}

/// Adds one word to the file as it is now: other editors' changes stay.
fn register_into(path: Option<&Path>, word: &Word) -> Result<(), String> {
    let path = path.ok_or("ユーザー辞書は無効です（settings.jsonc の user_dictionary）。")?;
    let entry = word.entry()?;
    if let Some(problem) = entry.problem() {
        return Err(problem.to_owned());
    }
    let (mut entries, skipped) = userdict::read(path)?;
    // A broken file written anew with this word alone would take the others from every synchronised device.
    if entries.is_empty() && skipped > 0 && !userdict::is_complete(path) {
        return Err("ユーザー辞書を読み込めません。".to_owned());
    }
    if entries
        .iter()
        .any(|e| e.reading == entry.reading && e.surface == entry.surface)
    {
        return Err("同じ読みと表記がすでに登録されています。".to_owned());
    }
    entries.push(entry);
    userdict::write(path, &entries)
}

#[tauri::command]
pub fn dictionary_register(files: State<Files>, word: Word) -> Result<(), String> {
    register_into(files.user_dictionary().as_deref(), &word)
}

/// Whether the compiled dictionary can place user words: `None` without one.
/// Reads only a header, but it is a file read, so it runs off the UI thread.
#[tauri::command]
pub async fn dictionary_has_pos(files: State<'_, Files>) -> Result<Option<bool>, String> {
    let Some(path) = files.dictionary() else {
        return Ok(None);
    };
    Dictionary::compiled_has_pos(&path).map(Some)
}

// ---- the settings page ----

pub(crate) fn open_path_in_os(path: &Path, text: bool) -> Result<(), String> {
    let result = if cfg!(windows) {
        let program = if text { "notepad.exe" } else { "explorer.exe" };
        tauri_kit::session_end::spawn(std::process::Command::new(program).arg(path))
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
    result
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Opens the settings folder (`folder`) or settings.jsonc (`file`) with the desktop's default program.
#[tauri::command]
pub fn open_settings(files: State<Files>, target: String) -> Result<(), String> {
    let path = files
        .settings_path
        .as_deref()
        .ok_or("設定ファイルの場所がわかりません")?;
    let text = target == "file";
    let path = if text {
        path
    } else {
        path.parent().ok_or("設定フォルダがわかりません")?
    };
    open_path_in_os(path, text)
}

#[tauri::command]
pub fn quit(app: tauri::AppHandle) {
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(reading: &str, surface: &str, pos: &str) -> Word {
        Word {
            reading: reading.into(),
            surface: surface.into(),
            pos: pos.into(),
            comment: String::new(),
        }
    }

    fn temporary(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("user_dictionary.tsv")
    }

    #[test]
    fn a_word_is_added_to_the_file_as_it_is_now_and_not_twice() {
        let path = temporary("register");
        assert!(register_into(Some(&path), &word("かきうめ", "書埋", "名詞サ変")).is_ok());
        // Another editor added a word meanwhile: registering keeps it.
        let (mut entries, _) = userdict::read(&path).unwrap();
        entries.push(word("やま", "山", "名詞").entry().unwrap());
        userdict::write(&path, &entries).unwrap();
        assert!(register_into(Some(&path), &word("うみ", "海", "名詞")).is_ok());
        let (entries, skipped) = userdict::read(&path).unwrap();
        assert_eq!(skipped, 0);
        let words: Vec<_> = entries
            .iter()
            .map(|e| (e.reading.as_str(), e.surface.as_str()))
            .collect();
        assert_eq!(words, [("かきうめ", "書埋"), ("やま", "山"), ("うみ", "海")]);
        assert_eq!(entries[0].pos, userdict::Pos::SahenNoun);
        // The same word again, an empty form, an unknown part of speech and a disabled dictionary are refused.
        assert!(register_into(Some(&path), &word("かきうめ", "書埋", "名詞")).is_err());
        assert!(register_into(Some(&path), &word("", "海", "名詞")).is_err());
        assert!(register_into(Some(&path), &word("うみ", "海2", "動詞")).is_err());
        assert!(register_into(None, &word("うみ", "海", "名詞")).is_err());
        // A broken file is not written anew with the one word.
        std::fs::write(&path, b"\0\0\0\0").unwrap();
        assert!(register_into(Some(&path), &word("うみ", "海", "名詞")).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"\0\0\0\0");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn each_word_gets_its_own_problem_and_repeats_are_flagged() {
        let words = [
            word("あ", "亜", "名詞"),
            word("", "空", "名詞"),
            word("あ", "亜", "名詞"),
            word("い", "伊", "人名"),
        ];
        let found = problems(&words);
        assert_eq!(found[0], None);
        assert!(found[1].is_some());
        assert!(found[2].as_deref().is_some_and(|text| text.contains("重複")));
        assert_eq!(found[3], None);
    }

    #[test]
    fn saving_names_the_first_row_with_a_problem() {
        let path = temporary("save");
        let words = [word("あ", "亜", "名詞"), word("い", "", "名詞")];
        let error = save(&path, &words).unwrap_err();
        assert!(error.starts_with("2 行目:"), "{error}");
        assert!(!path.exists());
        save(&path, &words[..1]).unwrap();
        assert_eq!(userdict::read(&path).unwrap().0.len(), 1);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn files_new_defers_reading_learning_history_until_requested() {
        let dir = std::env::temp_dir().join(format!("kakiume-tool-lazy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.jsonc");
        std::fs::write(&settings, "{\"learning\": {\"enabled\": true, \"path\": \"learning.tsv\"}}")
            .unwrap();
        let opts = Options {
            page: crate::options::Page::History,
            settings: Some(settings),
            register: None,
        };
        let files = Files::new(opts);
        assert!(files.history.get().is_none());
        // Writing a record after `Files::new` proves the file is opened lazily on demand.
        let store = learning::Store::open(dir.join("learning.tsv"), 0.0).unwrap();
        store.set_paused(true).unwrap();
        let loaded = history(&files).unwrap().unwrap();
        assert!(loaded.paused());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
