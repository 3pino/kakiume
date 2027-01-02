mod bindings_tsv;
mod bundled_tables;
mod candidates;
mod check;
mod composition;
mod config;
pub mod data_dir;
pub mod diag;
mod dictionary;
mod input;
mod invoked;
mod kanji;
mod keyboard;
pub mod layout;
pub mod layout_move;
mod keyscript;
pub mod learning;
mod modes;
mod neural;
mod reload;
pub mod romaji_tsv;
mod restructure;
mod search;
mod segmenter;
mod theme;
pub mod userdict;
pub use config::{
    add_binary_dictionary, check_bindings, check_key_script, check_romaji, check_settings, check_symbols, clear_setting, settings_value,
    command_names, configured_binary_dictionaries, conversion_settings, default_bindings,
    default_path, default_symbols,
    dictionary_is_disabled, disabled_dictionaries, folder_custom_dictionaries,
    folder_dictionaries, key_names, personal_files, readable_bindings,
    remove_binary_dictionary, save_conversion_settings, set_dictionary_enabled, set_setting, standard_candidate_bindings,
    set_setting_json, setting_string, upsert_binary_dictionary, ConversionSettings, KeyScriptCheck,
    PersonalFiles,
};
pub use bundled_tables::{math_is_greek_math, update_bundled_tables};
pub use check::{check_all, CheckReport};
pub use dictionary::Dictionary;
pub use invoked::{own_names, pinohub_commands, runnable};
pub use keyboard::ForwardEvent;
pub use keyscript::ScriptError;
pub use theme::{reaches as theme_reaches, KakiumeSharedColors, KakiumeSharedTheme};
pub use modes::{
    default_mode_tables, mode_name_problem, modes_config, parse_mode_table, CaseRule, ModeEntry,
    ModeOptions, ModesConfig, MODE_TABLE_DIR,
};

use composition::{ConversionSegment, LivePreview};
#[cfg(test)]
use config::{Command, KeyOutput};
use config::{Context, Settings};
use input::InputText;
use std::cell::RefCell;
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, OnceLock};

static DEFAULT_SETTINGS: OnceLock<Result<reload::Reloading, String>> = OnceLock::new();

/// The settings of the default folder, as its files say now.
fn default_settings() -> Result<Arc<Settings>, String> {
    DEFAULT_SETTINGS
        .get_or_init(|| {
            // Pinohub Sync brings Kakiume's files once an IME which takes them has run.
            data_dir::record_sync();
            config::default_path().map(reload::Reloading::new)
        })
        .as_ref()
        .map_err(Clone::clone)?
        .settings()
}
thread_local! { static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default()); }
/// Keeps `message` for `kakiume_last_error`. The diagnostic log gets only where it came from:
/// messages can quote typed text, scripts, tables, dictionaries and paths.
#[track_caller]
fn last_error(message: &str) {
    if !message.is_empty() {
        let at = std::panic::Location::caller();
        let file = at.file().rsplit(['/', '\\']).next().unwrap_or_default();
        diag::warn(&format!("core_error at={file}:{}", at.line()));
    }
    LAST_ERROR
        .with(|e| *e.borrow_mut() = CString::new(message.replace('\0', "?")).expect("sanitized"));
}

/// Appends one line to the bounded per-process diagnostic log (`~/.3pino-works/kakiume/app/logs`).
/// Callers must never pass typed text, preedit, commits, error messages, or secrets.
/// # Safety
/// `message` is null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kakiume_diag_log(level: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let text = CStr::from_ptr(message).to_string_lossy();
        if !text.is_empty() {
            diag::log(diag::Level::from_u32(level), &text);
        }
    }));
}
/// Valid until the next creation, key dispatch or poll on this thread.
#[no_mangle]
pub extern "C" fn kakiume_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ptr())
}

/// One context per focused input session. All calls must be serialized.
pub struct KakiumeContext {
    raw: Vec<config::Chord>,
    kana: InputText,
    segments: Vec<ConversionSegment>,
    focused_segment: usize,
    neural: neural::Client,
    live_preview: Option<LivePreview>,
    conversion_layout: Option<LivePreview>,
    pending_conversion: Option<InputText>,
    /// F6–F10 pressed while the conversion was still being prepared.
    pending_script: Option<(InputText, config::Command)>,
    ime_enabled: bool,
    settings: Arc<Settings>,
    keyboard: keyboard::Keyboard,
    key_runtime: Option<keyscript::Runtime>,
    // Password or private field: commit without recording history.
    sensitive: bool,
    /// A question waiting for an answer (`kakiume_notice`); it owns the next key.
    confirm: Option<composition::Confirm>,
    /// The clause (reading, surface) of the latest commit, until the next input
    /// starts or the field loses focus: `register_word` offers it.
    recent_commit: Option<(String, String)>,
    /// A word to register (`register_word`), until `kakiume_take_registration`
    /// takes it.
    registration: Option<(String, String)>,
    registration_text: Option<(CString, CString)>,
    /// The settings as loaded; `settings` differs while a conversion mode is on.
    base_settings: Arc<Settings>,
    /// The settings are those of the default folder, and are read again when they change.
    follows_default: bool,
    mode: Option<modes::Active>,
    /// The rest of a reading that was committed automatically.
    swallow: Option<modes::Swallow>,
    /// Why the last mode could not be entered, shown until the next key.
    mode_error: Option<CString>,
    /// The shared theme for the candidate window, as it was when the latest input started.
    theme: Arc<theme::Look>,
}
impl KakiumeContext {
    fn try_with_settings(settings: Arc<Settings>) -> Result<Self, String> {
        let script = settings
            .key_script
            .as_ref()
            .ok_or("missing keyevent script")?;
        let runtime = keyscript::Runtime::load(script)?;
        if runtime
            .passthrough()
            .is_some_and(|p| p != &settings.passthrough)
        {
            return Err("keyevent passthrough must be deterministic across input contexts".into());
        }
        if runtime.ignore().is_some_and(|i| i != &settings.ignore) {
            return Err("keyevent ignore must be deterministic across input contexts".into());
        }
        if runtime
            .trigger_on_press()
            .is_some_and(|t| t != settings.trigger_on_press)
        {
            return Err("keyevent trigger must be deterministic across input contexts".into());
        }
        Self::refresh_stores(&settings);
        let mut keyboard = keyboard::Keyboard::default();
        keyboard.hold_modifiers = !settings.modifiers_pass;
        Ok(Self {
            raw: Vec::new(),
            kana: InputText::default(),
            segments: Vec::new(),
            focused_segment: 0,
            neural: neural::Client::default(),
            live_preview: None,
            conversion_layout: None,
            pending_conversion: None,
            pending_script: None,
            ime_enabled: true,
            base_settings: settings.clone(),
            follows_default: false,
            settings,
            mode: None,
            swallow: None,
            mode_error: None,
            theme: theme::Look::none(),
            keyboard,
            key_runtime: Some(runtime),
            sensitive: false,
            confirm: None,
            recent_commit: None,
            registration: None,
            registration_text: None,
        })
    }
    #[cfg(test)]
    fn with_settings(settings: Arc<Settings>) -> Self {
        Self::try_with_settings(settings).unwrap()
    }
    /// Picks up what other processes have committed or registered.
    fn refresh_stores(settings: &Settings) {
        if !settings.dictionary_ready() {
            return;
        }
        if let Some(store) = &settings.learning {
            if let Err(error) = store.refresh() {
                last_error(&error);
            }
        }
        if let Some(store) = &settings.user_dictionary {
            if let Err(error) = store.refresh(settings.dictionary()) {
                last_error(&error);
            }
        }
    }
    /// Before an input starts: takes the settings and the words as they are now. Nothing is being
    /// typed or held, so nothing of the old ones is left.
    fn follow_settings(&mut self) {
        if !self.follows_default || !self.idle() {
            return;
        }
        if let Ok(settings) = default_settings() {
            self.take_settings(settings);
            Self::refresh_stores(&self.settings);
        }
        self.theme = theme::current();
    }
    fn idle(&self) -> bool {
        !self.composing()
            && self.mode.is_none()
            && self.swallow.is_none()
            && self.confirm.is_none()
            && self.pending_conversion.is_none()
            && self.pending_script.is_none()
            && self.keyboard.is_idle()
    }
    fn take_settings(&mut self, settings: Arc<Settings>) {
        if Arc::ptr_eq(&settings, &self.base_settings) {
            return;
        }
        match Self::try_with_settings(settings) {
            Ok(mut next) => {
                next.follows_default = self.follows_default;
                next.ime_enabled = self.ime_enabled;
                next.sensitive = self.sensitive;
                next.recent_commit = self.recent_commit.take();
                next.keyboard.keep_ids(&self.keyboard);
                // Another model is loaded ahead of the first conversion, as at the start.
                if next.ime_enabled {
                    next.neural.warm_up(&next.settings);
                }
                *self = next;
            }
            Err(error) => last_error(&error),
        }
    }
    fn context(&self) -> Context {
        if !self.ime_enabled {
            Context::ImeOff
        } else if self.in_conversion() || self.table_converting() {
            Context::Conversion
        } else {
            Context::Input
        }
    }
    // Text emission is shared by the default handler and the explicit TEXT API;
    // it never re-enters bindings or the Lua entry point.
    fn emit_key(&mut self, key: u32, mods: u32, commit: &mut String) -> bool {
        let Some(ch) = char::from_u32(key).filter(|c| !c.is_control()) else {
            return false;
        };
        if self.in_conversion() {
            commit.push_str(&self.finish());
            // A one-commit mode entered with Japanese input off ended with that: the key
            // is direct input.
            if !self.ime_enabled {
                commit.push(modes::key_char(key, mods).unwrap_or(ch));
                return true;
            }
        }
        let tok = config::Chord::single(config::Chord::norm_key(key));
        if ch.is_ascii_alphabetic()
            || (ch.is_ascii() && self.settings.accepts_token(&self.raw, &tok))
        {
            self.raw.push(tok);
            self.reconcile_pending_sequence();
        } else {
            self.flush_sequence();
            commit.push_str(&self.finish());
            commit.push(ch);
        }
        true
    }
    fn set_ime_enabled(&mut self, enabled: bool) -> Output {
        let mut commit = String::new();
        self.swallow = None;
        // Turning Japanese input off ends a mode, as does turning it on from a mode that
        // was entered while it was off.
        if self
            .mode
            .as_ref()
            .is_some_and(|mode| !enabled || mode.restore_off)
        {
            if self.composing() {
                commit = self.finish();
            }
            self.leave_mode();
        }
        if enabled != self.ime_enabled {
            if !enabled {
                commit.push_str(&self.finish());
            }
            self.ime_enabled = enabled;
            self.confirm = None;
            self.keyboard.discard_sequence();
        }
        if enabled {
            self.settings.preload_async();
            self.neural.warm_up(&self.settings);
        }
        self.output(true, commit)
    }
    fn output(&self, consumed: bool, commit: String) -> Output {
        let (mut focus_start, mut focus_len) = self.focused_span();
        let preedit = self.preedit();
        let (candidates, notes, selected) = match self.table_view() {
            Some((list, selected)) => {
                let (candidates, readings) = list.into_iter().unzip();
                (candidates, readings, selected)
            }
            None => {
                let candidates = self.candidates().to_vec();
                let marks = candidates
                    .iter()
                    .map(|text| candidates::width_mark(text).to_owned())
                    .collect();
                (candidates, marks, self.selected())
            }
        };
        if self.table_converting() {
            (focus_start, focus_len) = (0, preedit.len());
        }
        let keys = if candidates.is_empty() {
            Default::default()
        } else {
            self.candidate_keys()
        };
        Output {
            status: 0,
            consumed,
            preedit,
            commit,
            candidates,
            notes,
            keys,
            reading: self.focused_reading(),
            selected,
            segment: self.segment_label(),
            focus_start,
            focus_len,
        }
    }
    pub(crate) fn finish_output(&mut self, consumed: bool, commit: String) -> Output {
        let out = self.output(consumed, commit);
        if !out.commit.is_empty() && out.preedit.is_empty() {
            let move_left = self.settings.autocursor_offset(&out.commit);
            for _ in 0..move_left {
                self.keyboard.forward.push_back(ForwardEvent {
                    kind: KEY_DOWN,
                    codepoint: config::LEFT_KEY,
                    modifiers: 0,
                    physical: 0,
                    base: 0,
                });
                self.keyboard.forward.push_back(ForwardEvent {
                    kind: KEY_UP,
                    codepoint: config::LEFT_KEY,
                    modifiers: 0,
                    physical: 0,
                    base: 0,
                });
            }
        }
        out
    }
}
impl Default for KakiumeContext {
    fn default() -> Self {
        #[cfg(test)]
        let settings = config::test_settings().expect("test settings");
        #[cfg(not(test))]
        let settings = config::defaults().expect("settings");
        Self::try_with_settings(Arc::new(settings)).expect("keyevent.lua")
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KakiumeKeyEvent {
    pub kind: u32,
    pub codepoint: u32,
    pub modifiers: u32,
}
#[repr(C)]
pub struct KakiumeResult {
    pub status: u32,
    pub consumed: u8,
    pub preedit: *mut c_char,
    pub commit: *mut c_char,
    pub candidates: *mut *mut c_char,
    pub candidate_count: usize,
    pub selected: usize,
    pub segment: *mut c_char,
    pub focus_start: usize,
    pub focus_len: usize,
    pub reading: *mut c_char,
    pub notes: *mut *mut c_char,
    pub keys: *mut *mut c_char,
}
#[repr(C)]
pub struct KakiumeStyle {
    foreground: u32,
    background: u32,
    has_foreground: u8,
    has_background: u8,
    underline: u8,
}
/// # Safety
/// `context` is null or an exclusively accessed live context.
#[no_mangle]
pub unsafe extern "C" fn kakiume_get_style(
    context: *const KakiumeContext,
    converting: u8,
) -> KakiumeStyle {
    if context.is_null() {
        return KakiumeStyle {
            foreground: 0,
            background: 0,
            has_foreground: 0,
            has_background: 0,
            underline: 0,
        };
    }
    let s = &(*context).settings;
    let s = if converting != 0 {
        s.converting_style
    } else {
        s.preedit_style
    };
    KakiumeStyle {
        foreground: s.foreground.unwrap_or(0),
        background: s.background.unwrap_or(0),
        has_foreground: u8::from(s.foreground.is_some()),
        has_background: u8::from(s.background.is_some()),
        underline: s.underline as u8,
    }
}
const TEXT: u32 = 0;
const KEY_DOWN: u32 = 3;
const KEY_UP: u32 = 4;
fn typing_symbol(key: u32, mods: u32) -> bool {
    let symbol = char::from_u32(key).is_some_and(|ch| !ch.is_alphanumeric() && ch != ' ');
    let alt_gr = mods & (config::CTRL | config::ALT) == (config::CTRL | config::ALT)
        && mods & config::WIN == 0;
    symbol && (mods == config::SHIFT || alt_gr)
}
struct Output {
    status: u32,
    consumed: bool,
    preedit: String,
    commit: String,
    candidates: Vec<String>,
    /// One for each candidate: what is shown beside it.
    notes: Vec<String>,
    /// The key of each place of a page.
    keys: [String; candidates::PAGE],
    reading: String,
    selected: usize,
    segment: String,
    focus_start: usize,
    focus_len: usize,
}
// The strings as an array owned by the result; NULL when there are none.
fn ffi_strings(strings: impl Iterator<Item = String>) -> *mut *mut c_char {
    let pointers: Vec<*mut c_char> = strings
        .map(|s| CString::new(s).expect("no NUL").into_raw())
        .collect();
    if pointers.is_empty() {
        std::ptr::null_mut()
    } else {
        Box::into_raw(pointers.into_boxed_slice()) as *mut *mut c_char
    }
}
// # Safety: `array` is null or came from `ffi_strings` with `count` strings.
unsafe fn drop_ffi_strings(array: *mut *mut c_char, count: usize) {
    if array.is_null() {
        return;
    }
    let entries = Box::from_raw(std::ptr::slice_from_raw_parts_mut(array, count));
    for p in entries.iter() {
        drop(CString::from_raw(*p));
    }
}
fn ffi_result(out: Output) -> *mut KakiumeResult {
    let count = out.candidates.len();
    let keys = ffi_strings((0..count).map(|i| out.keys[i % candidates::PAGE].clone()));
    Box::into_raw(Box::new(KakiumeResult {
        status: out.status,
        consumed: u8::from(out.consumed),
        preedit: CString::new(out.preedit).expect("no NUL").into_raw(),
        commit: CString::new(out.commit).expect("no NUL").into_raw(),
        candidates: ffi_strings(out.candidates.into_iter()),
        candidate_count: count,
        selected: out.selected,
        segment: CString::new(out.segment).expect("no NUL").into_raw(),
        focus_start: out.focus_start,
        focus_len: out.focus_len,
        reading: CString::new(out.reading).expect("no NUL").into_raw(),
        notes: ffi_strings(out.notes.into_iter()),
        keys,
    }))
}
fn create(settings: Result<Arc<Settings>, String>) -> *mut KakiumeContext {
    match settings.and_then(KakiumeContext::try_with_settings) {
        Ok(ctx) => {
            last_error("");
            Box::into_raw(Box::new(ctx))
        }
        Err(error) => {
            // Files which cannot be read fail the same way at every key until they are mended:
            // the log takes it once.
            if LAST_ERROR.with(|last| last.borrow().to_bytes() != error.as_bytes()) {
                last_error(&error);
            }
            std::ptr::null_mut()
        }
    }
}
#[no_mangle]
pub extern "C" fn kakiume_context_create() -> *mut KakiumeContext {
    catch_unwind(|| {
        let context = create(default_settings());
        // SAFETY: just made, and not handed out yet.
        if let Some(context) = unsafe { context.as_mut() } {
            context.follows_default = true;
            context.theme = theme::current();
        }
        context
    })
    .unwrap_or_else(|_| {
        last_error("panic while loading settings");
        std::ptr::null_mut()
    })
}
/// # Safety
/// `path` is a valid NUL-terminated UTF-8 string, or null (an error).
#[no_mangle]
pub unsafe extern "C" fn kakiume_context_create_with_settings(
    path: *const c_char,
) -> *mut KakiumeContext {
    catch_unwind(|| {
        if path.is_null() {
            return create(Err("null settings path".into()));
        }
        let path = match CStr::from_ptr(path).to_str() {
            Ok(s) if !s.is_empty() => s,
            _ => return create(Err("settings path must be nonempty UTF-8".into())),
        };
        create(config::load(Path::new(path), false).map(Arc::new))
    })
    .unwrap_or_else(|_| {
        last_error("panic while loading settings");
        std::ptr::null_mut()
    })
}
/// # Safety
/// `context` is null or a live context returned by creation, destroyed once.
#[no_mangle]
pub unsafe extern "C" fn kakiume_context_destroy(context: *mut KakiumeContext) {
    if !context.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(context))));
    }
}
/// How often other settings took the place of those read before. When it has changed, the adapter lets its
/// other contexts follow (`kakiume_context_follow`).
#[no_mangle]
pub extern "C" fn kakiume_settings_generation() -> u64 {
    reload::generation()
}
/// Takes the settings as they are now, if nothing is being typed in `context`: else at its next input.
///
/// # Safety
/// `context` is null or valid and exclusively accessed.
#[no_mangle]
pub unsafe extern "C" fn kakiume_context_follow(context: *mut KakiumeContext) {
    if let Some(context) = context.as_mut() {
        let _ = catch_unwind(AssertUnwindSafe(|| context.follow_settings()));
    }
}
/// # Safety
/// Pointers are null or valid, with no concurrent mutation. Does not execute Lua.
#[no_mangle]
pub unsafe extern "C" fn kakiume_would_consume(
    context: *const KakiumeContext,
    event: *const KakiumeKeyEvent,
) -> u8 {
    if context.is_null() || event.is_null() {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| u8::from((*context).wants(&*event)))).unwrap_or(0)
}
/// # Safety
/// Pointers are valid and context is exclusively accessed; null returns null.
#[no_mangle]
pub unsafe extern "C" fn kakiume_handle_key(
    context: *mut KakiumeContext,
    event: *const KakiumeKeyEvent,
) -> *mut KakiumeResult {
    if context.is_null() || event.is_null() {
        return std::ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| ffi_result((*context).handle(&*event))))
        .unwrap_or(std::ptr::null_mut())
}
/// Extended input preserves adapter identity across layout/modifier changes.
/// # Safety
/// Pointers are valid and context is exclusively accessed; null returns null.
#[no_mangle]
pub unsafe extern "C" fn kakiume_handle_physical_key(
    context: *mut KakiumeContext,
    event: *const ForwardEvent,
) -> *mut KakiumeResult {
    if context.is_null() || event.is_null() {
        return std::ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        ffi_result((*context).handle_physical(*event))
    }))
    .unwrap_or(std::ptr::null_mut())
}
/// Drain only after successfully applying the result. Never re-enter IME with these events.
/// # Safety
/// Context is exclusively accessed, and `event` points to writable storage. Null returns 0.
#[no_mangle]
pub unsafe extern "C" fn kakiume_take_forward_event(
    context: *mut KakiumeContext,
    event: *mut ForwardEvent,
) -> u8 {
    if context.is_null() || event.is_null() {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| {
        if let Some(e) = (*context).keyboard.forward.pop_front() {
            *event = e;
            1
        } else {
            0
        }
    }))
    .unwrap_or(0)
}
/// Discard a physically lost release without generating a logical input.
/// # Safety
/// `context` is null or an exclusively accessed live context.
#[no_mangle]
pub unsafe extern "C" fn kakiume_cancel_physical_key(context: *mut KakiumeContext, physical: u32) {
    if !context.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| (*context).keyboard.cancel(physical)));
    }
}
/// # Safety
/// Context is null or an exclusively accessed live context. Poll never runs Lua.
#[no_mangle]
pub unsafe extern "C" fn kakiume_poll(context: *mut KakiumeContext) -> *mut KakiumeResult {
    if context.is_null() {
        return std::ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        (*context)
            .poll_neural()
            .map_or(std::ptr::null_mut(), ffi_result)
    }))
    .unwrap_or(std::ptr::null_mut())
}
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_has_pending(context: *const KakiumeContext) -> u8 {
    if context.is_null() {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| u8::from((*context).neural.pending()))).unwrap_or(0)
}
/// # Safety
/// Context is null or an exclusively accessed live context.
#[no_mangle]
pub unsafe extern "C" fn kakiume_suspend(context: *mut KakiumeContext) {
    if !context.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            (*context).keyboard.suspend();
            (*context).discard_pending_sequence();
            (*context).confirm = None;
            (*context).recent_commit = None;
            (*context).pending_conversion = None;
            (*context).neural.submit(&(*context).settings, None);
            (*context).leave_field();
        }));
    }
}
/// Marks the focused field as a password/private field (or not). While set,
/// commits do not record conversion history. Adapters set it on focus.
/// # Safety
/// Context is null or an exclusively accessed live context.
#[no_mangle]
pub unsafe extern "C" fn kakiume_set_sensitive(context: *mut KakiumeContext, sensitive: u8) {
    if !context.is_null() {
        (*context).sensitive = sensitive != 0;
    }
}
/// The host committed the composition itself (an IMM-based application takes
/// Enter before the IME sees it): records the conversion history as if Enter
/// had committed it, and discards the composition. The text is not returned,
/// the host already has it.
/// # Safety
/// Context is null or an exclusively accessed live context.
#[no_mangle]
pub unsafe extern "C" fn kakiume_learn_external_commit(context: *mut KakiumeContext) {
    if !context.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // The host wrote what was shown. Where a table mode shows the reading as typed,
            // the candidate `commit` would take was not written.
            if !(*context).table_shows_reading() {
                (*context).finish();
            }
        }));
    }
}
/// What to show beside the caret about dictionary modes: the name of the mode that
/// is on, or why one could not be entered (until the next key); empty otherwise.
/// Valid until the next call on this context.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_mode_label(context: *const KakiumeContext) -> *const c_char {
    if context.is_null() {
        return c"".as_ptr();
    }
    let context = &*context;
    if let Some(error) = &context.mode_error {
        return error.as_ptr();
    }
    context
        .mode
        .as_ref()
        // A mode typed with a held key shows only while something is being typed.
        .filter(|mode| !mode.held || context.composing())
        .map_or(c"".as_ptr(), |mode| mode.label.as_ptr())
}
/// The mode that stays on until it is left (not a one-commit or held-key mode), to
/// give to a context that replaces this one; empty when there is none.
/// Valid until the next call on this context.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_current_mode(context: *const KakiumeContext) -> *const c_char {
    if context.is_null() {
        return c"".as_ptr();
    }
    (*context)
        .mode
        .as_ref()
        .filter(|mode| !mode.once && !mode.held)
        .map_or(c"".as_ptr(), |mode| mode.label.as_ptr())
}
/// Puts an idle context in the mode `name` (from `kakiume_current_mode` of another
/// context), or out of any mode when `name` is empty. Returns 1 on success.
/// # Safety
/// Context is null or an exclusively accessed live context; `name` is null or a
/// NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kakiume_set_mode(
    context: *mut KakiumeContext,
    name: *const c_char,
) -> u8 {
    if context.is_null() || name.is_null() {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let context = &mut *context;
        let Ok(name) = CStr::from_ptr(name).to_str() else {
            return 0;
        };
        if context.composing() {
            return 0;
        }
        if name.is_empty() {
            context.leave_mode();
            return 1;
        }
        let off = !context.ime_enabled;
        let entered = context.enter_mode(name, false, &mut String::new());
        // The indicator of a new context says whether the mode was entered while off.
        if !entered && off {
            context.ime_enabled = false;
        }
        u8::from(entered)
    }))
    .unwrap_or(0)
}
/// The question waiting for an answer; empty when there is none. The next key answers it: Enter or Y accept,
/// any other key declines. Valid until the next call on this context.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_notice(context: *const KakiumeContext) -> *const c_char {
    if context.is_null() {
        return c"".as_ptr();
    }
    (*context)
        .confirm
        .as_ref()
        .map_or(c"".as_ptr(), |confirm| confirm.message.as_ptr())
}
/// The question of `kakiume_notice` without how to answer it, for a window which
/// draws the keys itself; empty when there is none. Valid until the next call.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_notice_question(context: *const KakiumeContext) -> *const c_char {
    if context.is_null() {
        return c"".as_ptr();
    }
    (*context)
        .confirm
        .as_ref()
        .map_or(c"".as_ptr(), |confirm| confirm.question.as_ptr())
}
/// The shared theme for the candidate window: what it changes, everything else as designed.
/// Valid until the next call on this context; NULL for a NULL context.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_shared_theme(context: *const KakiumeContext) -> *const KakiumeSharedTheme {
    if context.is_null() {
        return std::ptr::null();
    }
    (*context).theme.theme()
}
thread_local! {
    static THEME_NOW: RefCell<Option<Arc<theme::Look>>> = const { RefCell::new(None) };
    static THEME_REPORT: RefCell<CString> = RefCell::new(CString::default());
}
/// The shared theme as the files say now, without a context: for `kakiume-preview`, which draws the candidate
/// window. Valid until the next call on this thread.
#[no_mangle]
pub extern "C" fn kakiume_theme_now() -> *const KakiumeSharedTheme {
    catch_unwind(|| {
        let look = theme::current();
        let theme = std::ptr::from_ref(look.theme());
        THEME_NOW.with(|now| *now.borrow_mut() = Some(look));
        theme
    })
    .unwrap_or(std::ptr::null())
}
/// The themes in use and what the candidate window takes from them, as lines of text. Valid until the next call
/// on this thread.
#[no_mangle]
pub extern "C" fn kakiume_theme_report() -> *const c_char {
    let report = catch_unwind(theme::report).unwrap_or_default();
    THEME_REPORT.with(|kept| {
        *kept.borrow_mut() = CString::new(report).unwrap_or_default();
        kept.borrow().as_ptr()
    })
}
/// 1 when `3pino-works` runs Kakiume's commands here, for the names `kakiume-preview` prints. Starts a program, so
/// not for the input method's own process.
#[no_mangle]
pub extern "C" fn kakiume_pinohub_commands() -> u8 {
    u8::from(catch_unwind(pinohub_commands).unwrap_or(false))
}
/// 1 while `kakiume_mode_label` says why a mode could not be entered rather than a
/// mode's name.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_mode_failed(context: *const KakiumeContext) -> u8 {
    u8::from(!context.is_null() && (*context).mode_error.is_some())
}
/// A word the user asked to register (`register_word`): the reading and the
/// surface to fill in, either of them possibly empty. Returns 1 once per
/// request, 0 when there is none; the texts stay valid until the next call on
/// this context.
/// # Safety
/// Context is a live context without concurrent mutation; the out pointers
/// are null or writable.
#[no_mangle]
pub unsafe extern "C" fn kakiume_take_registration(
    context: *mut KakiumeContext,
    reading: *mut *const c_char,
    surface: *mut *const c_char,
) -> u8 {
    if context.is_null() || reading.is_null() || surface.is_null() {
        return 0;
    }
    let context = &mut *context;
    let Some((word_reading, word_surface)) = context.registration.take() else {
        return 0;
    };
    let text = |text: String| CString::new(text.replace('\0', "")).unwrap_or_default();
    let (word_reading, word_surface) = (text(word_reading), text(word_surface));
    *reading = word_reading.as_ptr();
    *surface = word_surface.as_ptr();
    context.registration_text = Some((word_reading, word_surface));
    1
}
/// Whether Japanese input is on.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_ime_enabled(context: *const KakiumeContext) -> u8 {
    if context.is_null() {
        return 0;
    }
    let context = &*context;
    // A mode entered while Japanese input was off leaves the indicator as it was.
    u8::from(context.ime_enabled && !context.mode.as_ref().is_some_and(|mode| mode.restore_off))
}
/// Whether learning is paused: 1 paused, 0 learning, 2 learning disabled or
/// context null.
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_learning_paused(context: *const KakiumeContext) -> u8 {
    if context.is_null() {
        return 2;
    }
    let context = &*context;
    match &context.base_settings.learning {
        Some(store) => u8::from(store.paused()),
        None => 2,
    }
}
/// Pauses or resumes learning for every process sharing the history. Returns 1
/// on success, 0 when learning is disabled or the journal cannot be written (see
/// `kakiume_last_error`).
/// # Safety
/// Context is null or a live context, without concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn kakiume_set_learning_paused(
    context: *mut KakiumeContext,
    paused: u8,
) -> u8 {
    if context.is_null() {
        return 0;
    }
    let context = &*context;
    let Some(store) = &context.base_settings.learning else {
        return 0;
    };
    match store.set_paused(paused != 0) {
        Ok(()) => 1,
        Err(error) => {
            last_error(&error);
            0
        }
    }
}
/// Turns Japanese input on or off from outside the key bindings. Turning it off
/// commits the composition, like other IMEs.
/// # Safety
/// Context is null or an exclusively accessed live context; null returns null.
#[no_mangle]
pub unsafe extern "C" fn kakiume_set_ime_enabled(
    context: *mut KakiumeContext,
    enabled: u8,
) -> *mut KakiumeResult {
    if context.is_null() {
        return std::ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        ffi_result((*context).set_ime_enabled(enabled != 0))
    }))
    .unwrap_or(std::ptr::null_mut())
}
/// # Safety
/// Result is null or a live result returned by the core, destroyed once.
#[no_mangle]
pub unsafe extern "C" fn kakiume_result_destroy(result: *mut KakiumeResult) {
    if !result.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let r = Box::from_raw(result);
            drop(CString::from_raw(r.preedit));
            drop(CString::from_raw(r.commit));
            drop(CString::from_raw(r.segment));
            drop(CString::from_raw(r.reading));
            drop_ffi_strings(r.candidates, r.candidate_count);
            drop_ffi_strings(r.notes, r.candidate_count);
            drop_ffi_strings(r.keys, r.candidate_count);
        }));
    }
}
#[cfg(test)]
fn settle_conversion(ctx: &mut KakiumeContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    ctx.sync_neural();
    while ctx.neural.pending() {
        assert!(std::time::Instant::now() < deadline, "conversion timed out");
        ctx.poll_neural();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
#[cfg(test)]
mod accuracy_probe;
#[cfg(test)]
mod chord_tests;
#[cfg(test)]
mod confirmed_text_tests;
#[cfg(test)]
mod documentation_tests;
#[cfg(test)]
mod fixed_input_tests;
#[cfg(test)]
mod kana_tests;
#[cfg(test)]
mod kanji_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod learning_tests;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod live_window_tests;
#[cfg(test)]
mod mejiro_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod mode_tests;
#[cfg(test)]
mod or_input_tests;
#[cfg(test)]
mod real_dictionary_tests;
#[cfg(test)]
mod restruct_tests;
#[cfg(test)]
mod revision_tests;
#[cfg(test)]
mod script_check_tests;
#[cfg(test)]
mod sequence_tests;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod timing_tests;
#[cfg(test)]
mod userdict_tests;
