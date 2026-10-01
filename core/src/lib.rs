mod config;
mod conversion;
mod macros;
mod search;
mod segmenter;
pub use conversion::Dictionary;

use config::{
    printable, Chord, Command, Context, KeyOutput, RomajiRule, Settings, TextOutput, ALL_MODS,
};
use std::cell::RefCell;
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, OnceLock};

static DEFAULT_SETTINGS: OnceLock<Result<Arc<Settings>, String>> = OnceLock::new();
thread_local! { static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default()); }

fn last_error(message: &str) {
    LAST_ERROR.with(|error| {
        *error.borrow_mut() = CString::new(message.replace('\0', "?")).expect("sanitized");
    });
}

/// The pointer is valid until the next context creation or macro call on this thread.
#[no_mangle]
pub extern "C" fn kakiume_last_error() -> *const c_char {
    LAST_ERROR.with(|error| error.borrow().as_ptr())
}

/// One context per focused input session. Calls to the same context must be serialized.
pub struct KakiumeContext {
    raw: String,
    kana: InputText,
    held_down: Vec<HeldKey>, // Press order; unmatched keys are deferred until release.
    segments: Vec<ConversionSegment>,
    focused_segment: usize,
    ime_enabled: bool,
    settings: Arc<Settings>,
    macro_runtime: macros::Runtime,
    history: Vec<macros::HistoryEntry>,
}

impl KakiumeContext {
    fn with_settings(settings: Arc<Settings>) -> Self {
        Self {
            raw: String::new(),
            kana: InputText::default(),
            held_down: Vec::new(),
            segments: Vec::new(),
            focused_segment: 0,
            ime_enabled: true,
            settings,
            macro_runtime: macros::Runtime::default(),
            history: Vec::new(),
        }
    }
}

impl Default for KakiumeContext {
    fn default() -> Self {
        Self::with_settings(Arc::new(
            config::defaults().expect("bundled romaji.lua must be valid"),
        ))
    }
}

#[repr(C)]
pub struct KakiumeKeyEvent {
    pub kind: u32,
    pub codepoint: u32,
    pub modifiers: u32,
}

#[repr(C)]
pub struct KakiumeResult {
    pub status: u32, // 0: success, 1: invalid event
    pub consumed: u8,
    pub preedit: *mut c_char,
    pub commit: *mut c_char,
    pub candidates: *mut *mut c_char, // Owned by this result; NULL if count == 0.
    pub candidate_count: usize,
    pub selected: usize,
    pub segment: *mut c_char,
    pub focus_start: usize, // UTF-8 byte offset into preedit; 0 if not converting.
    pub focus_len: usize,   // UTF-8 byte length of the focused segment.
}

#[repr(C)]
pub struct KakiumeStyle {
    foreground: u32,
    background: u32,
    has_foreground: u8,
    has_background: u8,
}

/// # Safety
/// `context` must be null or a live context pointer, not concurrently mutated.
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
        };
    }
    let settings = &(*context).settings;
    let style = if converting != 0 {
        settings.converting_style
    } else {
        settings.preedit_style
    };
    KakiumeStyle {
        foreground: style.foreground.unwrap_or(0),
        background: style.background.unwrap_or(0),
        has_foreground: u8::from(style.foreground.is_some()),
        has_background: u8::from(style.background.is_some()),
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

// Keep provenance, not just the rendered string: identical surfaces can have
// different conversion policies, and fixed spans must survive cancellation.
#[derive(Clone, Default, Debug)]
struct InputText(Vec<InputRun>);

#[derive(Clone, Debug)]
struct InputRun {
    text: String,
    fixed: bool,
    reading: Option<String>,
    alternatives: Vec<String>,
}

impl InputText {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn clear(&mut self) {
        self.0.clear();
    }
    fn text(&self) -> String {
        self.0.iter().map(|run| run.text.as_str()).collect()
    }
    fn append(&mut self, run: InputRun) {
        if run.text.is_empty() {
            return;
        }
        if !run.fixed && run.alternatives.is_empty() {
            if let Some(last) = self
                .0
                .last_mut()
                .filter(|last| !last.fixed && last.alternatives.is_empty())
            {
                last.text.push_str(&run.text);
                return;
            }
        }
        self.0.push(run);
    }
    fn push_str(&mut self, text: &str) {
        self.append(InputRun {
            text: text.to_owned(),
            fixed: false,
            reading: None,
            alternatives: Vec::new(),
        });
    }
    fn push_output(&mut self, output: &TextOutput) {
        self.append(InputRun {
            text: output.text.clone(),
            fixed: !output.convert,
            reading: output.reading.clone(),
            alternatives: output.alternatives.clone(),
        });
    }
    fn push_key_output(&mut self, output: &KeyOutput) {
        match output {
            KeyOutput::Text(text) => self.push_output(text),
            KeyOutput::Parts(parts) => {
                for part in parts {
                    self.push_output(part);
                }
            }
            KeyOutput::Macro(_) => unreachable!(),
        }
    }
    fn extend(&mut self, other: Self) {
        for run in other.0 {
            self.append(run);
        }
    }
    fn pop(&mut self) -> Option<char> {
        let last = self.0.last_mut()?;
        if !last.alternatives.is_empty() {
            let ch = last.text.chars().last();
            self.0.pop();
            return ch;
        }
        let ch = last.text.pop()?;
        last.reading = None; // A shortened surface has no reliable reading.
        if last.text.is_empty() {
            self.0.pop();
        }
        Some(ch)
    }
}

fn render(raw: &str, finalize: bool, settings: &Settings) -> String {
    render_input(raw, finalize, settings).text()
}

fn render_input(raw: &str, finalize: bool, settings: &Settings) -> InputText {
    render_with_pending(raw, finalize, settings).0
}

fn render_with_pending(raw: &str, finalize: bool, settings: &Settings) -> (InputText, String) {
    let mut out = InputText::default();
    let mut tail = String::new();
    let mut pending = raw.to_owned();
    while !pending.is_empty() {
        // Commit the shortest applicable rule first. A carry rule emits text, then
        // puts its remainder back in front of the unread input (kk + a -> っ + ka).
        // A paired bracket can render as a unit. Other sequences, including
        // !? and ..., render their individual symbols until conversion.
        let compound_symbol = settings
            .romaji
            .iter()
            .filter(|(key, rule)| {
                key.len() > 1
                    && pending.starts_with(*key)
                    && key.bytes().all(|b| b.is_ascii_punctuation())
                    && matches!(rule, RomajiRule::Pairs(_))
            })
            .max_by_key(|(key, _)| key.len())
            .map(|(key, rule)| (key.len(), rule));
        let find_rule = |custom_only: bool| {
            (1..=pending.len().min(settings.max_key_len)).find_map(|len| {
                let key = &pending[..len];
                if custom_only && !settings.user_romaji.contains(key) {
                    return None;
                }
                let rule = settings.romaji.get(key)?;
                if (matches!(rule, RomajiRule::Final(_)) && (!finalize || len != pending.len()))
                    || (len > 1
                        && key.bytes().all(|b| b.is_ascii_punctuation())
                        && matches!(rule, RomajiRule::Candidates(_)))
                {
                    None
                } else {
                    Some((len, rule))
                }
            })
        };
        // Custom sequences can extend a bundled symbol rule (CommaA), while
        // shortest matching still applies within the user and default layers.
        let found = compound_symbol
            .or_else(|| find_rule(true))
            .or_else(|| find_rule(false));
        if let Some((len, rule)) = found {
            tail.clear();
            match rule {
                RomajiRule::Macro(_) => unreachable!("macros are not sequential romaji rules"),
                RomajiRule::Text(output) => {
                    out.push_output(output);
                    pending.drain(..len);
                }
                RomajiRule::Parts(parts) => {
                    for part in parts {
                        out.push_output(part);
                    }
                    pending.drain(..len);
                }
                RomajiRule::Output(text) | RomajiRule::Final(text) => {
                    out.push_str(text);
                    pending.drain(..len);
                }
                RomajiRule::Candidates(choices) => {
                    out.push_str(&choices[0]);
                    pending.drain(..len);
                }
                RomajiRule::Pairs(pairs) => {
                    out.push_str(&pairs[0].0);
                    out.push_str(&pairs[0].1);
                    pending.drain(..len);
                }
                RomajiRule::Carry {
                    output,
                    pending: carry,
                } => {
                    out.push_str(output);
                    pending.replace_range(..len, carry);
                }
            }
        } else {
            // Keep incomplete/unknown sequences visible and lossless.
            let ch = pending.remove(0);
            tail.push(ch);
            out.push_str(&ch.to_string());
        }
    }
    (out, tail)
}

struct HeldKey {
    key: u32,
    mods: u32,
    used: bool,
}

struct ConversionSegment {
    fixed: bool,
    // Fixed surface stays in `reading` for labels; this separate lookup reading
    // must never be used as the displayed or committed text.
    fixed_reading: Option<String>,
    alternatives: Vec<String>,
    reading: String,
    candidates: Vec<String>,
    selected: usize,
}

struct Output {
    status: u32,
    consumed: bool,
    preedit: String,
    commit: String,
    candidates: Vec<String>,
    selected: usize,
    segment: String,
    focus_start: usize,
    focus_len: usize,
}

impl KakiumeContext {
    fn in_conversion(&self) -> bool {
        !self.segments.is_empty()
    }

    fn candidates(&self) -> &[String] {
        self.segments
            .get(self.focused_segment)
            .filter(|segment| !segment.fixed)
            .map_or(&[], |segment| segment.candidates.as_slice())
    }

    fn selected(&self) -> usize {
        self.segments
            .get(self.focused_segment)
            .map_or(0, |segment| segment.selected)
    }

    fn conversion_text(&self) -> String {
        self.segments
            .iter()
            .map(|segment| segment.candidates[segment.selected].as_str())
            .collect()
    }

    fn preedit(&self) -> String {
        if self.in_conversion() {
            return self.conversion_text();
        }
        let mut out = self.kana.text();
        out.push_str(&render(&self.raw, false, &self.settings));
        out
    }

    fn clear_conversion(&mut self) {
        self.segments.clear();
        self.focused_segment = 0;
    }

    fn focused_span(&self) -> (usize, usize) {
        if !self.in_conversion() {
            return (0, 0);
        }
        let start = self.segments[..self.focused_segment]
            .iter()
            .map(|segment| segment.candidates[segment.selected].len())
            .sum();
        let len = self.segments[self.focused_segment].candidates
            [self.segments[self.focused_segment].selected]
            .len();
        (start, len)
    }

    fn segment_label(&self) -> String {
        if self.segments.len() < 2 {
            return String::new();
        }
        self.segments
            .iter()
            .enumerate()
            .map(|(index, segment)| {
                if index == self.focused_segment {
                    format!("【{}】", segment.reading)
                } else {
                    segment.reading.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("｜")
    }

    fn finish(&mut self) -> String {
        self.history.clear();
        self.clear_conversion();
        let mut out = std::mem::take(&mut self.kana).text();
        out.push_str(&render(&self.raw, true, &self.settings));
        self.raw.clear();
        out
    }

    fn wants(&self, event: &KakiumeKeyEvent) -> bool {
        if !self.ime_enabled {
            return event.kind == KEY_DOWN
                && matches!(
                    self.bound_command(event.codepoint, event.modifiers),
                    Some(Command::ImeOn | Command::ImeOff)
                );
        }
        match event.kind {
            KEY_UP => self.held_down.iter().any(|h| h.key == event.codepoint),
            TEXT => {
                event.modifiers == 0
                    && char::from_u32(event.codepoint).is_some_and(|c| !c.is_control())
            }
            KEY_DOWN if event.modifiers & !ALL_MODS == 0 => {
                let key = event.codepoint;
                if self.bound_command(key, event.modifiers).is_some() {
                    return true;
                }
                if !self.held_down.is_empty()
                    || self.can_extend_held(key, event.modifiers)
                    || self.key_output(key, event.modifiers).is_some()
                    || self.bare_output(key, event.modifiers).is_some()
                {
                    return true;
                }
                let shifted_symbol = typing_symbol(key, event.modifiers);
                if event.modifiers != 0 && !shifted_symbol {
                    return false;
                }
                char::from_u32(key).is_some_and(|ch| {
                    let normalized = ch.to_ascii_lowercase();
                    ch.is_ascii_alphabetic()
                        || self.settings.accepts_symbol(&self.raw, normalized)
                        || (ch.is_ascii_digit() && (!self.raw.is_empty() || !self.kana.is_empty()))
                })
            }
            _ => false,
        }
    }

    fn emit_key(&mut self, key: u32, mods: u32, commit: &mut String) -> bool {
        if let Some(output) = self.bare_output(key, mods) {
            let output = match output {
                KeyOutput::Macro(name) => {
                    self.run_macro(&name, &[key]);
                    return true;
                }
                output => output,
            };
            if self.in_conversion() {
                self.history.clear();
                commit.push_str(&self.conversion_text());
                self.raw.clear();
                self.kana.clear();
                self.clear_conversion();
            }
            self.kana
                .extend(render_input(&self.raw, true, &self.settings));
            self.raw.clear();
            self.kana.push_key_output(&output);
            self.record_input(&[key], false);
            return true;
        }
        let Some(ch) = char::from_u32(key) else {
            return false;
        };
        let shifted_symbol = typing_symbol(key, mods);
        if mods != 0 && !shifted_symbol {
            return false;
        }
        if !self.in_conversion()
            && !self.settings.romaji.contains_key(&ch.to_string())
            && !ch.is_ascii_alphabetic()
            && !self.settings.accepts_symbol(&self.raw, ch)
            && !printable(key)
            && ch != ' '
        {
            return false;
        }
        if self.in_conversion() {
            self.history.clear();
            commit.push_str(&self.conversion_text());
            self.raw.clear();
            self.kana.clear();
            self.clear_conversion();
        }
        let plain = ch.to_ascii_lowercase();
        if ch.is_ascii_alphabetic()
            || (ch.is_ascii() && self.settings.accepts_symbol(&self.raw, plain))
        {
            self.raw.push(plain);
            self.record_input(&[key], false);
        } else if !ch.is_control() {
            commit.push_str(&self.finish());
            commit.push(ch);
        } else {
            return false;
        }
        true
    }

    fn handle(&mut self, event: &KakiumeKeyEvent) -> Output {
        let mut status = 0;
        let mut consumed = false;
        let mut commit = String::new();
        if event.kind == KEY_DOWN && self.held_down.iter().any(|h| h.key == event.codepoint) {
            return self.output(true, commit); // Ignore key repeat while held.
        }
        if event.kind == KEY_DOWN
            && !self.held_down.is_empty()
            && !self.can_extend_held(event.codepoint, event.modifiers)
            && self.key_output(event.codepoint, event.modifiers).is_none()
            && self
                .binding_chord(event.codepoint, event.modifiers)
                .is_none_or(|chord| chord.groups.iter().map(Vec::len).sum::<usize>() <= 1)
            // A bare command belongs to its release, not to an unrelated key's press.
            && !(self.held_down.len() == 1 && self.has_bare_binding(self.held_down[0].key))
        {
            self.settle_held_match(&mut commit);
        }
        let command_key = (event.kind == KEY_DOWN).then_some(event.codepoint);
        if let Some(key) = command_key {
            let complete = self
                .binding_chord(key, event.modifiers)
                .is_some_and(|chord| chord.groups.iter().map(Vec::len).sum::<usize>() > 1);
            // Any key may be the beginning of a longer rule. A fully matched
            // text chord takes precedence over an unrelated bare command.
            let defer = self.should_hold(key, event.modifiers)
                || (self.key_output(key, event.modifiers).is_some() && !complete);
            if !defer {
                if let Some(command) = self.bound_command(key, event.modifiers) {
                    if self.execute_command(command, &mut commit) {
                        // Bare commands (e.g. Backspace) do not consume held text keys.
                        if complete {
                            for held in &mut self.held_down {
                                held.used = true;
                            }
                        } else {
                            self.discard_held_bindings();
                        }
                        return self.output(true, commit);
                    }
                }
            }
        }
        if !self.ime_enabled {
            return self.output(false, String::new());
        }
        match event.kind {
            TEXT if event.modifiers == 0 => {
                if self.in_conversion() {
                    self.history.clear();
                    commit = self.conversion_text();
                    self.raw.clear();
                    self.kana.clear();
                    self.clear_conversion();
                }
                if let Some(ch) = char::from_u32(event.codepoint) {
                    if ch.is_ascii_lowercase()
                        || ch == '-'
                        || ch == '\''
                        || (ch.is_ascii()
                            && printable(ch as u32)
                            && self.settings.accepts_symbol(&self.raw, ch))
                    {
                        self.raw.push(ch);
                        self.record_input(&[ch.to_ascii_uppercase() as u32], false);
                        consumed = true;
                    } else if !ch.is_control() {
                        commit.push_str(&self.finish());
                        commit.push(ch);
                        consumed = true;
                    } else {
                        status = 1;
                    }
                } else {
                    status = 1;
                }
            }
            TEXT => {} // Modified keys belong to the host application.
            KEY_DOWN | KEY_UP if event.modifiers & !ALL_MODS != 0 => status = 1,
            KEY_DOWN => {
                if !self.held_down.is_empty()
                    && self.key_output(event.codepoint, event.modifiers).is_none()
                    && !self.can_extend_held(event.codepoint, event.modifiers)
                {
                    self.discard_held_bindings();
                    self.flush_held(&mut commit);
                }
                if self.should_hold(event.codepoint, event.modifiers) {
                    self.held_down.push(HeldKey {
                        key: event.codepoint,
                        mods: event.modifiers,
                        used: false,
                    });
                    consumed = true;
                }
                if !consumed {
                    if let Some(text) = self.key_output(event.codepoint, event.modifiers) {
                        let keys = self
                            .best_chord(
                                self.settings.chords.keys(),
                                event.codepoint,
                                event.modifiers,
                                true,
                            )
                            .map(|chord| {
                                self.pressed_keys(Some(event.codepoint))
                                    .into_iter()
                                    .filter(|key| chord.groups.iter().flatten().any(|k| k == key))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        self.append_chord_output(&text, &mut commit, &keys);
                        consumed = true;
                    }
                }
                if !consumed {
                    consumed = self.emit_key(event.codepoint, event.modifiers, &mut commit);
                }
            }
            KEY_UP if self.held_down.iter().any(|h| h.key == event.codepoint) => {
                self.settle_held_match(&mut commit);
                let index = self
                    .held_down
                    .iter()
                    .position(|h| h.key == event.codepoint)
                    .unwrap();
                // If a later held key is released first, flush earlier pending keys
                // before it so ordinary sequential input keeps its press order.
                for prior in 0..=index {
                    if !self.held_down[prior].used {
                        let (key, mods) = (self.held_down[prior].key, self.held_down[prior].mods);
                        self.held_down[prior].used = true;
                        if !self
                            .bound_command(key, mods)
                            .is_some_and(|command| self.execute_command(command, &mut commit))
                        {
                            self.emit_key(key, mods, &mut commit);
                        }
                    }
                }
                self.held_down.remove(index);
                consumed = true;
            }
            KEY_UP => (),
            _ => status = 1,
        }
        let mut out = self.output(consumed, commit);
        out.status = status;
        out
    }

    fn output(&self, consumed: bool, commit: String) -> Output {
        let (focus_start, focus_len) = self.focused_span();
        Output {
            status: 0,
            consumed,
            preedit: self.preedit(),
            commit,
            candidates: self.candidates().to_vec(),
            selected: self.selected(),
            segment: self.segment_label(),
            focus_start,
            focus_len,
        }
    }

    fn record_input(&mut self, keys: &[u32], chord: bool) {
        self.history.insert(
            0,
            macros::HistoryEntry {
                keys: keys.iter().map(|key| macros::key_name(*key)).collect(),
                chord,
            },
        );
        self.history.truncate(10);
    }

    fn run_macro(&mut self, name: &str, keys: &[u32]) {
        let Some(definition) = self.settings.macros.get(name).cloned() else {
            last_error(&format!("undefined macro {name:?}"));
            return;
        };
        let mut held = self.pressed_keys(None);
        for key in keys {
            if !held.contains(key) {
                held.push(*key);
            }
        }
        let snapshot = macros::Snapshot {
            preedit_text: self.preedit(),
            raw_text: self.raw.clone(),
            pending_text: render_with_pending(&self.raw, false, &self.settings).1,
            context: if self.in_conversion() {
                "conversion"
            } else {
                "input"
            },
            history: self.history.clone(),
            held_keys: held.iter().map(|key| macros::key_name(*key)).collect(),
        };
        let result = self
            .macro_runtime
            .call(name, &definition, snapshot)
            .and_then(|actions| {
                if self.in_conversion() && !actions.is_empty() {
                    return Err("macro editing is only supported in input context".into());
                }
                // Validate and apply on a private copy. A bad return value, exception,
                // or excessive deletion never partially edits the live preedit.
                let mut kana = self.kana.clone();
                let mut raw = self.raw.clone();
                for action in actions {
                    if action.delete > 0 {
                        kana.extend(render_input(&raw, false, &self.settings));
                        raw.clear();
                        for _ in 0..action.delete {
                            if kana.pop().is_none() {
                                return Err("macro deletion exceeds preedit length".into());
                            }
                        }
                    }
                    match action.insertion {
                        Some(macros::Insertion::Romaji(text)) => raw.push_str(&text),
                        Some(macros::Insertion::Text(output)) => {
                            kana.extend(render_input(&raw, true, &self.settings));
                            raw.clear();
                            kana.push_output(&output);
                        }
                        Some(macros::Insertion::Parts(parts)) => {
                            kana.extend(render_input(&raw, true, &self.settings));
                            raw.clear();
                            for part in parts {
                                kana.push_output(&part);
                            }
                        }
                        None => (),
                    }
                }
                self.kana = kana;
                self.raw = raw;
                Ok(())
            });
        match result {
            Ok(()) => {
                last_error("");
                self.record_input(keys, true);
            }
            Err(error) => last_error(&format!("macro {name:?}: {error}")),
        }
    }

    fn pressed_keys(&self, key: Option<u32>) -> Vec<u32> {
        let mut keys: Vec<_> = self.held_down.iter().map(|held| held.key).collect();
        if let Some(key) = key {
            keys.push(key);
        }
        keys
    }

    fn has_bare_binding(&self, key: u32) -> bool {
        self.settings.bindings.keys().any(|(chord, context)| {
            *context == self.context() && chord.mods == 0 && chord.groups == vec![vec![key]]
        })
    }

    fn discard_held_bindings(&mut self) {
        let bindings: Vec<_> = self
            .held_down
            .iter()
            .map(|held| self.has_bare_binding(held.key))
            .collect();
        for (held, discard) in self.held_down.iter_mut().zip(bindings) {
            if discard {
                held.used = true;
            }
        }
    }

    fn pattern_matches(&self, chord: &Chord, pressed: &[u32], mods: u32, exact: bool) -> bool {
        let Some(&last) = pressed.last() else {
            return false;
        };
        if chord.mods != mods && !(typing_symbol(last, mods) && chord.mods == mods & !config::SHIFT)
        {
            return false;
        }
        let keys: Vec<_> = pressed
            .iter()
            .copied()
            .filter(|key| {
                chord.groups.iter().flatten().any(|k| k == key) || !self.has_bare_binding(*key)
            })
            .collect();
        let total: usize = chord.groups.iter().map(Vec::len).sum();
        if keys.is_empty()
            || keys.len() > total
            || (exact && keys.len() != total)
            || (!exact && keys.len() == total)
        {
            return false;
        }
        let mut prev = 0;
        let mut seen = Vec::new();
        for key in keys {
            let Some(stage) = chord.groups.iter().position(|g| g.contains(&key)) else {
                return false;
            };
            if seen.contains(&key)
                || stage < prev
                || chord.groups[..stage]
                    .iter()
                    .flatten()
                    .any(|k| !seen.contains(k))
            {
                return false;
            }
            seen.push(key);
            prev = stage;
        }
        true
    }

    fn context(&self) -> Context {
        if !self.in_conversion() {
            Context::Input
        } else {
            Context::Conversion
        }
    }

    fn best_pressed<'a>(
        &self,
        keys: impl Iterator<Item = &'a Chord>,
        pressed: &[u32],
        mods: u32,
        exact: bool,
    ) -> Option<&'a Chord> {
        keys.filter(|c| self.pattern_matches(c, pressed, mods, exact))
            .max_by_key(|c| {
                (
                    c.groups.iter().map(Vec::len).sum::<usize>(),
                    c.groups.len(),
                    c.mods == mods,
                    c.groups.clone(),
                )
            })
    }

    fn best_chord<'a>(
        &self,
        keys: impl Iterator<Item = &'a Chord>,
        key: u32,
        mods: u32,
        exact: bool,
    ) -> Option<&'a Chord> {
        self.best_pressed(
            keys.filter(|chord| chord.groups.iter().flatten().any(|k| *k == key)),
            &self.pressed_keys(Some(key)),
            mods,
            exact,
        )
    }

    // A completed short rule is held back only while a longer rule can follow.
    fn settle_held_match(&mut self, commit: &mut String) -> bool {
        if self.held_down.iter().all(|h| h.used) {
            return false;
        }
        let pressed = self.pressed_keys(None);
        let mods = self.held_down.last().map_or(0, |h| h.mods);
        let context = self.context();
        let binding = self
            .best_pressed(
                self.settings
                    .bindings
                    .keys()
                    .filter(|(_, c)| *c == context)
                    .map(|(c, _)| c),
                &pressed,
                mods,
                true,
            )
            .and_then(|chord| {
                let id = (chord.clone(), context);
                if self.settings.user_chords.contains(chord)
                    && !self.settings.user_bindings.contains(&id)
                {
                    return None;
                }
                if context == Context::Input
                    && self.raw.is_empty()
                    && self.kana.is_empty()
                    && !self.settings.user_bindings.contains(&id)
                {
                    return None;
                }
                self.settings.bindings.get(&id).copied()
            });
        let output = self
            .best_pressed(self.settings.chords.keys(), &pressed, mods, true)
            .and_then(|chord| {
                self.settings.chords.get(chord).cloned().map(|output| {
                    let keys = pressed
                        .iter()
                        .copied()
                        .filter(|key| chord.groups.iter().flatten().any(|k| k == key))
                        .collect::<Vec<_>>();
                    (output, keys)
                })
            });
        let binding = binding.or_else(|| {
            (self.held_down.len() == 1)
                .then(|| self.bound_command(self.held_down[0].key, self.held_down[0].mods))
                .flatten()
        });
        let applied = if let Some(command) = binding {
            self.execute_command(command, commit)
        } else {
            false
        };
        if !applied {
            let Some((text, keys)) = output else {
                return false;
            };
            self.append_chord_output(&text, commit, &keys);
            return true;
        }
        for held in &mut self.held_down {
            held.used = true;
        }
        true
    }

    fn append_chord_output(&mut self, output: &KeyOutput, commit: &mut String, keys: &[u32]) {
        if let KeyOutput::Macro(name) = output {
            self.run_macro(name, keys);
            for held in &mut self.held_down {
                held.used = true;
            }
            return;
        }
        if self.in_conversion() {
            self.history.clear();
            commit.push_str(&self.conversion_text());
            self.raw.clear();
            self.kana.clear();
            self.clear_conversion();
        }
        self.kana
            .extend(render_input(&self.raw, true, &self.settings));
        self.raw.clear();
        self.kana.push_key_output(output);
        self.record_input(keys, true);
        for held in &mut self.held_down {
            held.used = true;
        }
    }

    fn should_hold(&self, key: u32, mods: u32) -> bool {
        if self.can_extend_held(key, mods) {
            return true;
        }
        let explicit_modified_binding = self.binding_chord(key, mods).is_some_and(|chord| {
            chord.mods != 0
                && self
                    .settings
                    .user_bindings
                    .contains(&(chord.clone(), self.context()))
        });
        mods != 0
            && !explicit_modified_binding
            && self.has_bare_binding(key)
            && self.can_extend_held(key, 0)
    }

    fn can_extend_held(&self, key: u32, mods: u32) -> bool {
        if !self.settings.held_keys.contains(&key) {
            return false;
        }
        let completed = self
            .best_chord(self.settings.chords.keys(), key, mods, true)
            .or_else(|| self.binding_chord(key, mods));
        let pressed = self.pressed_keys(Some(key));
        self.settings
            .chords
            .keys()
            .chain(
                self.settings
                    .bindings
                    .keys()
                    .filter(|(_, ctx)| *ctx == self.context())
                    .map(|(chord, _)| chord),
            )
            .any(|chord| {
                chord
                    .groups
                    .iter()
                    .flatten()
                    .any(|candidate| *candidate == key)
                    && self.pattern_matches(chord, &pressed, mods, false)
                    && completed.is_none_or(|full| {
                        full.groups.iter().flatten().all(|required| {
                            chord
                                .groups
                                .iter()
                                .flatten()
                                .any(|candidate| candidate == required)
                        })
                    })
            })
    }

    fn flush_held(&mut self, commit: &mut String) {
        let pending = std::mem::take(&mut self.held_down);
        for held in pending {
            if !held.used {
                self.emit_key(held.key, held.mods, commit);
            }
        }
    }

    fn key_output(&self, key: u32, mods: u32) -> Option<KeyOutput> {
        let chord = self.best_chord(self.settings.chords.keys(), key, mods, true)?;
        self.settings.chords.get(chord).cloned()
    }

    fn bare_output(&self, key: u32, mods: u32) -> Option<KeyOutput> {
        self.settings
            .chords
            .iter()
            .filter(|(c, _)| {
                c.groups == vec![vec![key]]
                    && (c.mods == mods
                        || (typing_symbol(key, mods) && c.mods == mods & !config::SHIFT))
            })
            .max_by_key(|(c, _)| c.mods == mods)
            .map(|(_, text)| text.clone())
    }

    fn binding_chord(&self, key: u32, mods: u32) -> Option<&Chord> {
        self.best_chord(
            self.settings
                .bindings
                .keys()
                .filter(|(_, ctx)| *ctx == self.context())
                .map(|(chord, _)| chord),
            key,
            mods,
            true,
        )
    }

    fn bound_command(&self, key: u32, mods: u32) -> Option<Command> {
        let context = self.context();
        let matched = self.binding_chord(key, mods);
        // A bare binding remains active regardless of held keys or OS modifiers,
        // unless an explicitly modified binding matched first.
        let bare = self
            .settings
            .bindings
            .keys()
            .map(|(c, ctx)| (c, ctx))
            .filter(|(c, ctx)| {
                **ctx == context
                    && c.groups == vec![vec![key]]
                    && (c.mods == mods
                        || (typing_symbol(key, mods) && c.mods == mods & !config::SHIFT)
                        || c.mods == 0)
            })
            .max_by_key(|(c, _)| c.mods == mods)
            .map(|(c, _)| c);
        let chord = matched.or(bare)?;
        let id = (chord.clone(), context);
        if self.settings.user_chords.contains(chord) && !self.settings.user_bindings.contains(&id) {
            return None;
        }
        let command = self.settings.bindings.get(&id).copied();
        if !self.ime_enabled {
            return command.filter(|c| matches!(c, Command::ImeOn | Command::ImeOff));
        }
        if context == Context::Input
            && self.raw.is_empty()
            && self.kana.is_empty()
            && !self.settings.user_bindings.contains(&id)
            && !matches!(command, Some(Command::ImeOff | Command::ImeOn))
        {
            return None;
        }
        command
    }

    fn choices(&self, reading: &str, protect_pair: bool, index: usize) -> Vec<String> {
        let mut candidates = Vec::new();
        let pairs: Vec<_> = self
            .settings
            .romaji
            .values()
            .filter_map(|rule| {
                if let RomajiRule::Pairs(pairs) = rule {
                    Some(pairs)
                } else {
                    None
                }
            })
            .collect();
        let matched_pair = pairs
            .iter()
            .filter_map(|pairs| {
                let (open, close) = &pairs[0];
                let before_close = reading.strip_suffix(close)?;
                let start = before_close.rfind(open)?;
                let inside = &before_close[start + open.len()..];
                // Do not wrap an unmatched or nested bracket in mismatched alternatives.
                if inside.contains(open) || inside.contains(close) {
                    return None;
                }
                Some((start, inside, *pairs))
            })
            .max_by_key(|(start, _, _)| *start);
        if let Some((start, inside, pairs)) = matched_pair {
            let prefix = &reading[..start];
            candidates.extend(
                pairs
                    .iter()
                    .map(|(open, close)| format!("{prefix}{open}{inside}{close}")),
            );
        } else {
            // If a closing symbol follows an opener, replacing only the closing
            // half could produce invalid combinations such as 【」.
            let unmatched_pair = pairs.iter().any(|group| {
                let close = &group[0].1;
                reading.strip_suffix(close).is_some_and(|before| {
                    pairs
                        .iter()
                        .any(|other| other.iter().any(|(open, _)| before.contains(open)))
                })
            });
            if !unmatched_pair && !protect_pair {
                // A multi-symbol rule describes conversion alternatives, not a
                // replacement during input: !? reads ！？ and offers ⁉.
                let compound = self
                    .settings
                    .romaji
                    .iter()
                    .filter_map(|(key, rule)| {
                        let RomajiRule::Candidates(choices) = rule else {
                            return None;
                        };
                        if key.len() <= 1 || !key.bytes().all(|b| b.is_ascii_punctuation()) {
                            return None;
                        }
                        let visible = render(key, false, &self.settings);
                        reading.ends_with(&visible).then_some((visible, choices))
                    })
                    .max_by_key(|(visible, _)| visible.len());
                if let Some((visible, choices)) = compound {
                    let prefix = &reading[..reading.len() - visible.len()];
                    candidates.push(reading.to_owned());
                    for choice in choices {
                        let alternative = format!("{prefix}{choice}");
                        if candidates.len() < 9 && !candidates.contains(&alternative) {
                            candidates.push(alternative);
                        }
                    }
                } else if let Some(choices) = self
                    .settings
                    .romaji
                    .values()
                    .filter_map(|rule| {
                        if let RomajiRule::Candidates(choices) = rule {
                            Some(choices)
                        } else {
                            None
                        }
                    })
                    .filter(|choices| reading.ends_with(&choices[0]))
                    .max_by_key(|choices| choices[0].len())
                {
                    let prefix = &reading[..reading.len() - choices[0].len()];
                    candidates.extend(choices.iter().map(|choice| format!("{prefix}{choice}")));
                }
            }
        }
        let dictionary = self.settings.dictionary.as_ref().map_or_else(
            || vec![reading.to_owned()],
            |dict| {
                let parts: Vec<_> = self
                    .segments
                    .iter()
                    .enumerate()
                    .map(|(part_index, segment)| search::ContextPart {
                        reading: if segment.fixed {
                            segment.fixed_reading.as_deref().unwrap_or("")
                        } else if part_index == index {
                            reading
                        } else {
                            &segment.reading
                        },
                        fixed_surface: segment.fixed.then_some(segment.reading.as_str()),
                    })
                    .collect();
                search::contextual_candidates(dict, &parts, index, 9)
                    .unwrap_or_else(|| dict.candidates(reading, 9))
            },
        );
        for choice in dictionary {
            if !candidates.contains(&choice) && candidates.len() < 9 {
                candidates.push(choice);
            }
        }
        candidates
    }

    fn refresh_segment(&mut self, index: usize) {
        if self.segments[index].fixed {
            return;
        }
        let reading = self.segments[index].reading.clone();
        // A bracket pair split by a fixed span (or manual segmentation) cannot
        // be replaced at just one end. Leave those endpoints unchanged.
        let before: String = self.segments[..index]
            .iter()
            .map(|s| s.reading.as_str())
            .collect();
        let after: String = self.segments[index + 1..]
            .iter()
            .map(|s| s.reading.as_str())
            .collect();
        let protect_pair = self.settings.romaji.values().any(|rule| {
            let RomajiRule::Pairs(pairs) = rule else {
                return false;
            };
            pairs.iter().any(|(open, close)| {
                (reading.ends_with(close) && before.contains(open))
                    || (reading.ends_with(open) && after.contains(close))
            })
        });
        let alternatives = &self.segments[index].alternatives;
        let mut candidates = if alternatives.is_empty() {
            self.choices(&reading, protect_pair, index)
        } else {
            let branches: Vec<_> = alternatives
                .iter()
                .map(|reading| self.choices(reading, protect_pair, index))
                .collect();
            let mut choices = Vec::new();
            // Interleave ranks, so later readings are not crowded out by nine
            // candidates from the first reading. Configuration order breaks ties.
            for rank in 0..9 {
                for branch in &branches {
                    if let Some(choice) = branch.get(rank) {
                        if choices.len() < 9 && !choices.contains(choice) {
                            choices.push(choice.clone());
                        }
                    }
                }
            }
            choices
        };
        if candidates.is_empty() {
            candidates.push(reading);
        }
        self.segments[index].candidates = candidates;
        self.segments[index].selected = 0;
    }

    fn move_focus(&mut self, right: bool) {
        let index = if right {
            (self.focused_segment + 1..self.segments.len()).find(|i| !self.segments[*i].fixed)
        } else {
            (0..self.focused_segment)
                .rev()
                .find(|i| !self.segments[*i].fixed)
        };
        if let Some(index) = index {
            self.focused_segment = index;
        }
    }

    fn resize_segment(&mut self, longer: bool) {
        if self.segments[self.focused_segment].fixed
            || !self.segments[self.focused_segment].alternatives.is_empty()
        {
            return;
        }
        #[cfg(debug_assertions)]
        let original: String = self
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();
        let index = self.focused_segment;
        if longer {
            if index + 1 >= self.segments.len()
                || self.segments[index + 1].fixed
                || !self.segments[index + 1].alternatives.is_empty()
            {
                return;
            }
            let first = self.segments[index + 1].reading.chars().next().unwrap();
            self.segments[index].reading.push(first);
            self.segments[index + 1].reading.drain(..first.len_utf8());
            if self.segments[index + 1].reading.is_empty() {
                self.segments.remove(index + 1);
            } else {
                self.refresh_segment(index + 1);
            }
        } else {
            if self.segments[index].reading.chars().count() <= 1 {
                return;
            }
            let last = self.segments[index].reading.pop().unwrap();
            if index + 1 == self.segments.len()
                || self.segments[index + 1].fixed
                || !self.segments[index + 1].alternatives.is_empty()
            {
                self.segments.insert(
                    index + 1,
                    ConversionSegment {
                        fixed: false,
                        fixed_reading: None,
                        alternatives: Vec::new(),
                        reading: last.to_string(),
                        candidates: Vec::new(),
                        selected: 0,
                    },
                );
            } else {
                self.segments[index + 1].reading.insert(0, last);
            }
            self.refresh_segment(index + 1);
        }
        self.refresh_segment(index);
        #[cfg(debug_assertions)]
        debug_assert_eq!(
            self.segments
                .iter()
                .map(|s| s.reading.as_str())
                .collect::<String>(),
            original
        );
    }

    fn execute_command(&mut self, command: Command, commit: &mut String) -> bool {
        match command {
            Command::Convert if !self.in_conversion() => {
                let mut input = self.kana.clone();
                input.extend(render_input(&self.raw, true, &self.settings));
                if input.is_empty() {
                    return false;
                }
                // Fixed-only input stays editable without a conversion UI.
                if input.0.iter().all(|run| run.fixed) {
                    return true;
                }
                self.segments = input
                    .0
                    .into_iter()
                    .map(|run| ConversionSegment {
                        fixed: run.fixed,
                        fixed_reading: if run.fixed {
                            run.reading.or_else(|| {
                                run.text
                                    .chars()
                                    .all(|ch| {
                                        ('ぁ'..='ゖ').contains(&ch)
                                            || matches!(ch, 'ゝ' | 'ゞ' | 'ー')
                                    })
                                    .then(|| run.text.clone())
                            })
                        } else {
                            None
                        },
                        candidates: if run.fixed {
                            vec![run.text.clone()]
                        } else {
                            Vec::new()
                        },
                        reading: run.text,
                        alternatives: run.alternatives,
                        selected: 0,
                    })
                    .collect();
                self.focused_segment = self.segments.iter().position(|s| !s.fixed).unwrap();
                for index in 0..self.segments.len() {
                    self.refresh_segment(index);
                }
            }
            Command::NextCandidate
                if self.in_conversion() && !self.segments[self.focused_segment].fixed =>
            {
                let segment = &mut self.segments[self.focused_segment];
                segment.selected = (segment.selected + 1) % segment.candidates.len();
            }
            Command::PrevCandidate
                if self.in_conversion() && !self.segments[self.focused_segment].fixed =>
            {
                let segment = &mut self.segments[self.focused_segment];
                segment.selected =
                    (segment.selected + segment.candidates.len() - 1) % segment.candidates.len();
            }
            Command::SegmentShorter if self.in_conversion() => self.resize_segment(false),
            Command::SegmentLonger if self.in_conversion() => self.resize_segment(true),
            Command::FocusPrevious if self.in_conversion() => self.move_focus(false),
            Command::FocusNext if self.in_conversion() => self.move_focus(true),
            Command::DeleteChar if !self.in_conversion() => {
                let mut input = self.kana.clone();
                input.extend(render_input(&self.raw, false, &self.settings));
                if input.pop().is_none() {
                    return false;
                }
                self.kana = input;
                self.raw.clear();
            }
            Command::DeleteAll if !self.in_conversion() => {
                if self.raw.is_empty() && self.kana.is_empty() {
                    return false;
                }
                self.raw.clear();
                self.kana.clear();
                self.history.clear();
            }
            Command::ImeOff if !self.in_conversion() => {
                *commit = self.finish();
                self.ime_enabled = false;
                self.held_down.clear();
            }
            Command::ImeOn if !self.in_conversion() => self.ime_enabled = true,
            Command::Katakana
                if self.in_conversion() && !self.segments[self.focused_segment].fixed =>
            {
                let katakana: String = self.segments[self.focused_segment]
                    .reading
                    .chars()
                    .map(|ch| {
                        if ('ぁ'..='ゖ').contains(&ch) || ('ゝ'..='ゞ').contains(&ch) {
                            char::from_u32(ch as u32 + 0x60).unwrap()
                        } else {
                            ch
                        }
                    })
                    .collect();
                let segment = &mut self.segments[self.focused_segment];
                if let Some(index) = segment.candidates.iter().position(|s| s == &katakana) {
                    segment.selected = index;
                } else {
                    segment.candidates.insert(0, katakana);
                    if segment.candidates.len() > 9 {
                        let last_non_kana = segment.candidates.len() - 2;
                        segment.candidates.remove(last_non_kana);
                    }
                    segment.selected = 0;
                }
            }
            Command::Commit => {
                if self.in_conversion() {
                    *commit = self.conversion_text();
                    self.history.clear();
                    self.raw.clear();
                    self.kana.clear();
                    self.clear_conversion();
                } else if !self.raw.is_empty() || !self.kana.is_empty() {
                    *commit = self.finish();
                } else {
                    return false;
                }
            }
            Command::Cancel if self.in_conversion() => self.clear_conversion(),
            _ => return false,
        }
        true
    }
}

fn ffi_result(out: Output) -> *mut KakiumeResult {
    let candidates: Vec<*mut c_char> = out
        .candidates
        .into_iter()
        .map(|s| CString::new(s).expect("no NUL in candidate").into_raw())
        .collect();
    let candidate_count = candidates.len();
    let candidate_ptr = if candidate_count == 0 {
        std::ptr::null_mut()
    } else {
        Box::into_raw(candidates.into_boxed_slice()) as *mut *mut c_char
    };
    let preedit = CString::new(out.preedit)
        .expect("no NUL in preedit")
        .into_raw();
    let commit = CString::new(out.commit)
        .expect("no NUL in commit")
        .into_raw();
    let segment = CString::new(out.segment)
        .expect("no NUL in segment label")
        .into_raw();
    Box::into_raw(Box::new(KakiumeResult {
        status: out.status,
        consumed: u8::from(out.consumed),
        preedit,
        commit,
        candidates: candidate_ptr,
        candidate_count,
        selected: out.selected,
        segment,
        focus_start: out.focus_start,
        focus_len: out.focus_len,
    }))
}

fn create(settings: Result<Arc<Settings>, String>) -> *mut KakiumeContext {
    match settings {
        Ok(settings) => {
            last_error("");
            Box::into_raw(Box::new(KakiumeContext::with_settings(settings)))
        }
        Err(error) => {
            last_error(&error);
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn kakiume_context_create() -> *mut KakiumeContext {
    catch_unwind(|| {
        let settings = DEFAULT_SETTINGS.get_or_init(|| {
            config::default_path()
                .and_then(|path| config::load(&path, true))
                .map(Arc::new)
        });
        create(settings.as_ref().map(Arc::clone).map_err(Clone::clone))
    })
    .unwrap_or_else(|_| {
        last_error("panic while loading settings");
        std::ptr::null_mut()
    })
}

/// # Safety
/// `path` must be a valid NUL-terminated UTF-8 string for an explicit settings.lua path.
/// Unlike the default path, a missing explicit file is an error.
#[no_mangle]
pub unsafe extern "C" fn kakiume_context_create_with_settings(
    path: *const c_char,
) -> *mut KakiumeContext {
    catch_unwind(|| {
        if path.is_null() {
            return create(Err("null settings path".into()));
        }
        let path = match CStr::from_ptr(path).to_str() {
            Ok(path) if !path.is_empty() => path,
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
/// `context` must be null or a live pointer returned by kakiume_context_create, used once.
#[no_mangle]
pub unsafe extern "C" fn kakiume_context_destroy(context: *mut KakiumeContext) {
    if !context.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(context))));
    }
}

/// # Safety
/// `context` and `event` must be valid live pointers; no concurrent mutation of context.
/// Predicts consumption without changing the input state.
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
/// `context` must point to a live context, exclusively accessed during this call;
/// `event` must point to a valid event. Returns null only on panic/allocation failure.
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

/// # Safety
/// `result` must be null or a live pointer returned by kakiume_handle_key, used once.
#[no_mangle]
pub unsafe extern "C" fn kakiume_result_destroy(result: *mut KakiumeResult) {
    if !result.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let result = Box::from_raw(result);
            drop(CString::from_raw(result.preedit));
            drop(CString::from_raw(result.commit));
            drop(CString::from_raw(result.segment));
            if result.candidate_count > 0 {
                let entries = Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                    result.candidates,
                    result.candidate_count,
                ));
                for entry in entries.iter() {
                    drop(CString::from_raw(*entry));
                }
            }
        }));
    }
}

#[cfg(test)]
mod fixed_input_tests;
#[cfg(test)]
mod macro_tests;
#[cfg(test)]
mod or_input_tests;
#[cfg(test)]
mod real_dictionary_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn key(ctx: &mut KakiumeContext, text: &str) -> Output {
        let mut out = ctx.handle(&KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: config::ENTER_KEY,
            modifiers: 0,
        });
        for ch in text.chars() {
            out = ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        out
    }

    #[test]
    fn any_bound_key_can_be_a_held_modifier() {
        let dir =
            std::env::temp_dir().join(format!("kakiume-bound-modifier-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua', bindings={{keyname=\"Q\",context='input',command='convert'}, {keyname=\"Shift+Q\",context='input',command='delete_all'}}}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji={Q='く', [\"Q>D\"]='ぐ', [\"D>Q\"]='ぎ'}}",
        )
        .unwrap();
        let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
        let down = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        let mut ctx = KakiumeContext {
            settings: settings.clone(),
            ..Default::default()
        };
        key(&mut ctx, "ka");
        assert_eq!(ctx.handle(&down(b'Q' as u32)).preedit, "か");
        assert!(ctx.candidates().is_empty());
        assert_eq!(ctx.handle(&up(b'Q' as u32)).candidates, vec!["か"]);
        let mut ctx = KakiumeContext {
            settings: settings.clone(),
            ..Default::default()
        };
        key(&mut ctx, "ka");
        ctx.handle(&down(b'Q' as u32));
        assert_eq!(ctx.handle(&down(b'D' as u32)).preedit, "かぐ");
        assert_eq!(ctx.handle(&up(b'Q' as u32)).preedit, "かぐ");
        let mut ctx = KakiumeContext {
            settings: settings.clone(),
            ..Default::default()
        };
        ctx.handle(&down(b'D' as u32));
        assert_eq!(ctx.handle(&down(b'Q' as u32)).preedit, "ぎ");
        assert_eq!(ctx.handle(&up(b'D' as u32)).preedit, "ぎ");
        let mut ctx = KakiumeContext {
            settings,
            ..Default::default()
        };
        key(&mut ctx, "ka");
        ctx.handle(&down(b'Q' as u32));
        assert_eq!(ctx.handle(&down(config::BACKSPACE_KEY)).preedit, "");
        assert_eq!(ctx.handle(&up(b'Q' as u32)).commit, "");
        let mut ctx = KakiumeContext {
            settings: ctx.settings.clone(),
            ..Default::default()
        };
        key(&mut ctx, "ka");
        let shifted = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: b'Q' as u32,
            modifiers: config::SHIFT,
        };
        assert_eq!(ctx.handle(&shifted).preedit, ""); // Explicit modified binding runs on key-down.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn enter_and_backspace_can_be_modifiers() {
        let dir =
            std::env::temp_dir().join(format!("kakiume-named-modifiers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji={[\"Backspace+E\"]='戻', [\"Enter+E\"]='進'}}",
        )
        .unwrap();
        let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
        for (code, expected) in [(config::BACKSPACE_KEY, "戻"), (config::ENTER_KEY, "進")] {
            let down = |key| KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: key,
                modifiers: 0,
            };
            let up = KakiumeKeyEvent {
                kind: KEY_UP,
                codepoint: code,
                modifiers: 0,
            };
            let mut ctx = KakiumeContext {
                settings: settings.clone(),
                ..Default::default()
            };
            for ch in "ka".chars() {
                ctx.handle(&KakiumeKeyEvent {
                    kind: TEXT,
                    codepoint: ch as u32,
                    modifiers: 0,
                });
            }
            let held = ctx.handle(&down(code));
            assert_eq!(held.preedit, "か");
            assert_eq!(held.commit, "");
            assert_eq!(ctx.key_output(b'E' as u32, 0), Some(expected.into()));
            assert_eq!(
                ctx.handle(&down(b'E' as u32)).preedit,
                format!("か{expected}")
            );
            assert_eq!(ctx.handle(&up).commit, "");
            let mut ctx = KakiumeContext {
                settings: settings.clone(),
                ..Default::default()
            };
            for ch in "ka".chars() {
                ctx.handle(&KakiumeKeyEvent {
                    kind: TEXT,
                    codepoint: ch as u32,
                    modifiers: 0,
                });
            }
            assert_eq!(ctx.handle(&down(code)).preedit, "か");
            let released = ctx.handle(&up);
            if code == config::ENTER_KEY {
                assert_eq!(released.commit, "か");
            } else {
                assert_eq!(released.preedit, "");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn enter_and_backspace_have_no_implicit_commands() {
        let mut settings = config::defaults().unwrap();
        settings.bindings.clear();
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        key(&mut ctx, "ka");
        for old_kind in [1, 2] {
            let invalid = ctx.handle(&KakiumeKeyEvent {
                kind: old_kind,
                codepoint: 0,
                modifiers: 0,
            });
            assert_eq!(invalid.status, 1);
            assert_eq!(ctx.preedit(), "か");
        }
        for keycode in [config::ENTER_KEY, config::BACKSPACE_KEY] {
            let event = KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: keycode,
                modifiers: 0,
            };
            assert!(!ctx.wants(&event));
            assert!(!ctx.handle(&event).consumed);
            assert_eq!(ctx.preedit(), "か");
        }
        let mut settings = config::defaults().unwrap();
        settings.bindings.insert(
            (config::parse_chord("Enter").unwrap(), Context::Input),
            Command::DeleteChar,
        );
        settings.bindings.insert(
            (config::parse_chord("Backspace").unwrap(), Context::Input),
            Command::Commit,
        );
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        key(&mut ctx, "ka");
        let backspace = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: config::BACKSPACE_KEY,
            modifiers: 0,
        };
        let enter = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: config::ENTER_KEY,
            modifiers: 0,
        };
        assert_eq!(ctx.handle(&backspace).commit, "か");
        key(&mut ctx, "ka");
        assert_eq!(ctx.handle(&enter).preedit, "");
    }

    #[test]
    fn romanization() {
        let mut ctx = KakiumeContext::default();
        assert_eq!(key(&mut ctx, "konnnichiha").preedit, "こんにちは");
        assert_eq!(key(&mut ctx, "gakkou").preedit, "がっこう");
        assert_eq!(key(&mut ctx, "sha").preedit, "しゃ");
        assert_eq!(key(&mut ctx, "kan'i").preedit, "かんい");
        assert_eq!(key(&mut ctx, "na").preedit, "な");
        assert_eq!(key(&mut ctx, "nya").preedit, "にゃ");
        assert_eq!(key(&mut ctx, "nk").preedit, "んk");
        assert_eq!(key(&mut ctx, "nka").preedit, "んか");
        assert_eq!(key(&mut ctx, "nn").preedit, "ん");
        assert_eq!(key(&mut ctx, "nna").preedit, "んあ");
        assert_eq!(key(&mut ctx, "nnni").preedit, "んに");
        assert_eq!(key(&mut ctx, "nnya").preedit, "んや");
        assert_eq!(key(&mut ctx, "nnnya").preedit, "んにゃ");
        assert_eq!(key(&mut ctx, "kk").preedit, "っk");
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: 'a' as u32,
                modifiers: 0
            })
            .preedit,
            "っか"
        );
        assert_eq!(key(&mut ctx, "-").preedit, "ー");
        let minus = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: '-' as u32,
            modifiers: 0,
        };
        assert!(ctx.wants(&minus));
        assert_eq!(ctx.handle(&minus).preedit, "ーー");
        assert_eq!(key(&mut ctx, "n").preedit, "n");
        let quote = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: '\'' as u32,
            modifiers: 0,
        };
        assert!(ctx.wants(&quote));
        assert_eq!(ctx.handle(&quote).preedit, "ん");
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: 'i' as u32,
                modifiers: 0
            })
            .preedit,
            "んい"
        );
        assert_eq!(key(&mut ctx, "n").preedit, "n");
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::ENTER_KEY,
                modifiers: 0
            })
            .commit,
            "ん"
        );
    }

    #[test]
    fn configurable_pending_rules() {
        let dir = std::env::temp_dir().join(format!("kakiume-carry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji = 'romaji.lua'}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji = {L = 'ー', KK = {'促', 'k'}, NK = {'継', 'k'}, NN = 'N', N = {final = '終'}, [\"KQuote\"] = '印'}}",
        )
        .unwrap();
        let settings = config::load(&dir.join("settings.lua"), false).unwrap();
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        assert_eq!(key(&mut ctx, "l").preedit, "ー");
        assert_eq!(key(&mut ctx, "la").preedit, "ーあ");
        assert_eq!(key(&mut ctx, "lya").preedit, "ーや");
        assert_eq!(key(&mut ctx, "kk").preedit, "促k");
        assert_eq!(key(&mut ctx, "kka").preedit, "促か");
        assert_eq!(key(&mut ctx, "nk").preedit, "継k");
        assert_eq!(key(&mut ctx, "nka").preedit, "継か");
        assert_eq!(key(&mut ctx, "nn").preedit, "N");
        assert_eq!(key(&mut ctx, "n").preedit, "n");
        assert_eq!(ctx.finish(), "終");
        assert_eq!(key(&mut ctx, "k").preedit, "k");
        let quote = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: '\'' as u32,
            modifiers: 0,
        };
        assert!(ctx.wants(&quote));
        assert_eq!(ctx.handle(&quote).preedit, "印"); // Not tied to n'.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn conversion_commands() {
        let mut ctx = KakiumeContext::default();
        let down = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        let space = down(b' ' as u32);
        let enter = down(config::ENTER_KEY);
        let escape = down(config::ESCAPE_KEY);
        assert!(!ctx.wants(&space)); // Idle Space belongs to the application.
        assert_eq!(key(&mut ctx, "ka").preedit, "か");
        assert!(ctx.wants(&space));
        let converted = ctx.handle(&space);
        assert_eq!(converted.candidates, vec!["か"]); // No dictionary: kana fallback.
        assert_eq!(converted.preedit, "か");
        assert_eq!(ctx.handle(&space).selected, 0);
        let cancelled = ctx.handle(&escape);
        assert!(cancelled.candidates.is_empty());
        assert_eq!(cancelled.preedit, "か");
        ctx.handle(&space);
        let committed = ctx.handle(&enter);
        assert_eq!(committed.commit, "か");
        assert!(committed.candidates.is_empty());
        assert_eq!(committed.preedit, "");
        let mut settings = config::defaults().unwrap();
        settings.held_keys.insert(b' ' as u32);
        settings
            .chords
            .insert(config::parse_chord("Space+E").unwrap(), "き".into());
        ctx.settings = Arc::new(settings);
        assert_eq!(key(&mut ctx, "ka").preedit, "か");
        ctx.handle(&space);
        assert!(ctx.candidates().is_empty()); // Wait for Space release, in case a chord follows.
        let up = KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: b' ' as u32,
            modifiers: 0,
        };
        assert_eq!(ctx.handle(&up).candidates, vec!["か"]);
        ctx.handle(&escape);
        ctx.handle(&space);
        assert_eq!(ctx.handle(&down(b'E' as u32)).preedit, "かき");
        assert!(ctx.handle(&up).candidates.is_empty()); // Chord suppresses Space-alone convert.
    }

    #[test]
    fn multiple_held_keys_and_prefix_fallback() {
        let dir = std::env::temp_dir().join(format!("kakiume-multichord-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua', bindings={{keyname=\"H+J+K\",context='input',command='delete_all'}}}").unwrap();
        std::fs::write(dir.join("romaji.lua"), "return {romaji={[\"S+N+D\"]='座', [\"J+K+L+F\"]='よ', [\"Space+W\"]='わ', [\"Space+S+N+G\"]='が', [\"Ctrl+S+N+D\"]='字', [\"S+N+Question\"]='？'}}").unwrap();
        let settings = config::load(&dir.join("settings.lua"), false).unwrap();
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        let down = |key: char| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key.to_ascii_uppercase() as u32,
            modifiers: 0,
        };
        let up = |key: char| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key.to_ascii_uppercase() as u32,
            modifiers: 0,
        };
        assert!(ctx.wants(&down('s')));
        assert_eq!(ctx.handle(&down('s')).preedit, "");
        assert_eq!(ctx.handle(&down('n')).preedit, "");
        assert_eq!(ctx.handle(&down('n')).preedit, ""); // Auto-repeat must not insert n.
        assert_eq!(ctx.handle(&down('d')).preedit, "座");
        assert_eq!(ctx.handle(&up('n')).preedit, "座");
        assert_eq!(ctx.handle(&up('s')).preedit, "座");
        ctx.finish();
        ctx.handle(&down('n'));
        ctx.handle(&down('s'));
        assert_eq!(ctx.handle(&down('d')).preedit, "座"); // Held-key order is irrelevant.
        ctx.handle(&up('s'));
        ctx.handle(&up('n'));
        ctx.finish();
        for key in ['j', 'k', 'l'] {
            assert_eq!(ctx.handle(&down(key)).preedit, "");
        }
        assert_eq!(ctx.handle(&down('f')).preedit, "よ");
        for key in ['l', 'k', 'j'] {
            ctx.handle(&up(key));
        }
        ctx.finish();
        ctx.handle(&down('s'));
        ctx.handle(&down('n'));
        let fallback = ctx.handle(&down('a'));
        let mut sequential = KakiumeContext::default();
        assert_eq!(fallback.preedit, key(&mut sequential, "sna").preedit); // No input was lost.
        assert_eq!(ctx.handle(&up('n')).preedit, fallback.preedit);
        ctx.handle(&up('s'));
        ctx.finish();
        ctx.handle(&down('j'));
        ctx.handle(&down('k'));
        ctx.handle(&down('l'));
        let released = ctx.handle(&up('k')); // Releasing out of order flushes earlier keys first.
        let mut sequential = KakiumeContext::default();
        assert_eq!(released.preedit, key(&mut sequential, "jk").preedit);
        ctx.handle(&up('j'));
        assert_eq!(
            ctx.handle(&up('l')).preedit,
            key(&mut sequential, "jkl").preedit
        );
        ctx.finish();
        ctx.handle(&down(' '));
        assert_eq!(ctx.handle(&down('w')).preedit, "わ");
        ctx.handle(&up(' '));
        ctx.finish();
        ctx.handle(&down(' '));
        ctx.handle(&down('s'));
        ctx.handle(&down('n'));
        assert_eq!(ctx.handle(&down('g')).preedit, "が");
        for key in ['s', 'n', ' '] {
            ctx.handle(&up(key));
        }
        ctx.finish();
        ctx.handle(&down(' '));
        ctx.handle(&down('s'));
        ctx.handle(&down('n'));
        assert_eq!(ctx.handle(&down('d')).preedit, "座"); // A non-Space chord remains usable while Space is held.
        for key in ['s', 'n', ' '] {
            ctx.handle(&up(key));
        }
        assert_eq!(ctx.preedit(), "座");
        ctx.finish();
        ctx.handle(&down('s'));
        ctx.handle(&down('n'));
        ctx.handle(&down(' ')); // Space can also be pressed after the other held keys.
        assert_eq!(ctx.handle(&down('g')).preedit, "が");
        for key in ['s', 'n', ' '] {
            ctx.handle(&up(key));
        }
        ctx.finish();
        let ctrl = |key: char| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key.to_ascii_uppercase() as u32,
            modifiers: config::CTRL,
        };
        ctx.handle(&ctrl('s'));
        ctx.handle(&ctrl('n'));
        assert_eq!(ctx.handle(&ctrl('d')).preedit, "字");
        for key in ['s', 'n'] {
            ctx.handle(&up(key));
        }
        ctx.finish();
        ctx.handle(&down('s'));
        ctx.handle(&down('n'));
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: '?' as u32,
                modifiers: config::SHIFT
            })
            .preedit,
            "？"
        );
        for key in ['s', 'n'] {
            ctx.handle(&up(key));
        }
        ctx.finish();
        assert_eq!(key(&mut ctx, "a").preedit, "あ");
        ctx.handle(&down('h'));
        ctx.handle(&down('j'));
        assert_eq!(ctx.handle(&down('k')).preedit, ""); // Three-key binding, not text.
        for key in ['h', 'j'] {
            ctx.handle(&up(key));
        }
        assert_eq!(key(&mut ctx, "a").preedit, "あ");
        ctx.handle(&down('k'));
        ctx.handle(&down('h'));
        assert_eq!(ctx.handle(&down('j')).preedit, ""); // Bindings also use unordered +.
        for key in ['k', 'h'] {
            ctx.handle(&up(key));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overlapping_ordered_chords_wait_for_longer_match() {
        let dir = std::env::temp_dir().join(format!("kakiume-chord-prefix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(dir.join("romaji.lua"), "return {romaji={S='し', N='な', C='か', A='あ', [\"S>N\"]='じ', [\"S>N>C\"]='じゃ', [\"S>N>C>A\"]='ジャ'}}").unwrap();
        let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
        let down = |key: u8| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key as u32,
            modifiers: 0,
        };
        let up = |key: u8| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key as u32,
            modifiers: 0,
        };
        let mut ctx = KakiumeContext {
            settings: settings.clone(),
            ..Default::default()
        };
        assert_eq!(ctx.handle(&down(b'S')).preedit, "");
        assert_eq!(ctx.handle(&down(b'N')).preedit, ""); // Still possibly s>n>c.
        assert_eq!(ctx.handle(&down(b'N')).preedit, ""); // Repeat must not resolve.
        assert_eq!(ctx.handle(&down(b'C')).preedit, ""); // Still possibly s>n>c>a.
        assert_eq!(ctx.handle(&down(b'A')).preedit, "ジャ");
        for key in [b'A', b'C', b'N', b'S'] {
            ctx.handle(&up(key));
        }
        assert_eq!(ctx.preedit(), "ジャ");
        for (suffix, expected) in [(None, "じ"), (Some(b'C'), "じゃ")] {
            let mut ctx = KakiumeContext {
                settings: settings.clone(),
                ..Default::default()
            };
            ctx.handle(&down(b'S'));
            assert_eq!(ctx.handle(&down(b'N')).preedit, "");
            if let Some(key) = suffix {
                assert_eq!(ctx.handle(&down(key)).preedit, "");
            }
            let last = suffix.unwrap_or(b'N');
            let result = ctx.handle(&up(last));
            assert_eq!(result.preedit, expected);
            assert_eq!(result.commit, "");
            for key in [b'S', b'N', b'C'] {
                ctx.handle(&up(key));
            }
            assert_eq!(ctx.preedit(), expected);
        }
        let mut ctx = KakiumeContext {
            settings: settings.clone(),
            ..Default::default()
        };
        ctx.handle(&down(b'S'));
        ctx.handle(&down(b'N'));
        assert_eq!(ctx.handle(&up(b'S')).preedit, "じ");
        assert_eq!(ctx.handle(&up(b'N')).preedit, "じ");
        let mut ctx = KakiumeContext {
            settings,
            ..Default::default()
        };
        ctx.handle(&down(b'S'));
        ctx.handle(&down(b'N'));
        assert_eq!(ctx.handle(&down(b'X')).preedit, "じx"); // Resolve on mismatch before x.
        assert_eq!(ctx.handle(&up(b'S')).preedit, "じx");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overlapping_command_bindings_are_deferred_too() {
        let dir =
            std::env::temp_dir().join(format!("kakiume-binding-prefix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {bindings={{keyname=\"H>J\",context='input',command='delete_all'}, {keyname=\"H>J>K\",context='input',command='convert'}}}").unwrap();
        let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
        let down = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        let mut ctx = KakiumeContext {
            settings: settings.clone(),
            ..Default::default()
        };
        key(&mut ctx, "ka");
        ctx.handle(&down(b'H' as u32));
        assert_eq!(ctx.handle(&down(b'J' as u32)).preedit, "か");
        let converted = ctx.handle(&down(b'K' as u32));
        assert_eq!(converted.candidates, vec!["か"]);
        assert_eq!(ctx.handle(&up(b'H' as u32)).candidates, vec!["か"]);
        assert_eq!(ctx.handle(&up(b'J' as u32)).preedit, "か");
        let mut ctx = KakiumeContext {
            settings,
            ..Default::default()
        };
        key(&mut ctx, "ka");
        ctx.handle(&down(b'H' as u32));
        assert_eq!(ctx.handle(&down(b'J' as u32)).preedit, "か");
        assert_eq!(ctx.handle(&up(b'J' as u32)).preedit, "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overlapping_space_chords_wait_on_both_press_orders() {
        let dir = std::env::temp_dir().join(format!("kakiume-space-prefix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji={[\"Space+D\"]='よ', [\"Space+D+N\"]='ゆ'}}",
        )
        .unwrap();
        let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
        let down = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        for first in [b' ' as u32, b'D' as u32] {
            let mut ctx = KakiumeContext {
                settings: settings.clone(),
                ..Default::default()
            };
            let second = if first == b' ' as u32 {
                b'D' as u32
            } else {
                b' ' as u32
            };
            assert_eq!(ctx.handle(&down(first)).preedit, "");
            assert_eq!(ctx.handle(&down(second)).preedit, "");
            assert_eq!(ctx.handle(&down(b'N' as u32)).preedit, "ゆ");
            ctx.handle(&up(first));
            ctx.handle(&up(second));
            assert_eq!(ctx.preedit(), "ゆ");
            let mut ctx = KakiumeContext {
                settings: settings.clone(),
                ..Default::default()
            };
            ctx.handle(&down(first));
            ctx.handle(&down(second));
            assert_eq!(ctx.handle(&up(second)).preedit, "よ");
            ctx.handle(&up(first));
            assert_eq!(ctx.preedit(), "よ");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ordered_ordinary_key_waits_for_chord_or_release() {
        let dir = std::env::temp_dir().join(format!("kakiume-ordered-w-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji={W='す', X='く', [\"W>N\"]='ず', [\"S>N>D\"]='じょ', [\"Gt\"]='〉'}}",
        )
        .unwrap();
        let settings = config::load(&dir.join("settings.lua"), false).unwrap();
        assert!(settings.held_keys.contains(&(b'W' as u32)));
        assert!(settings
            .chords
            .contains_key(&config::parse_chord("W>N").unwrap()));
        assert!(!settings.romaji.contains_key("w>n"));
        assert!(!settings.romaji.contains_key("s>n>d"));
        assert_eq!(settings.romaji[">"], RomajiRule::Output("〉".into()));
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        let down = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        assert!(ctx.wants(&down(b'W' as u32)));
        for _ in 0..3 {
            let waiting = ctx.handle(&down(b'W' as u32));
            assert_eq!(waiting.preedit, "");
            assert_eq!(waiting.commit, "");
        }
        assert_eq!(ctx.handle(&up(b'W' as u32)).preedit, "す");
        ctx.finish();
        ctx.handle(&down(b'W' as u32));
        assert_eq!(ctx.handle(&down(b'N' as u32)).preedit, "ず");
        assert_eq!(ctx.handle(&up(b'W' as u32)).preedit, "ず");
        ctx.finish();
        ctx.handle(&down(b'W' as u32));
        assert_eq!(ctx.handle(&down(b'X' as u32)).preedit, "すく");
        assert_eq!(ctx.handle(&up(b'W' as u32)).preedit, "すく");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ordered_space_rule_defers_conversion_until_release() {
        let dir = std::env::temp_dir().join(format!("kakiume-space-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji={D='こ', [\"Space>D\"]='よ'}}",
        )
        .unwrap();
        let settings = config::load(&dir.join("settings.lua"), false).unwrap();
        assert!(settings.held_keys.contains(&(b' ' as u32)));
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        assert_eq!(key(&mut ctx, "d").preedit, "こ");
        let space = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: b' ' as u32,
            modifiers: 0,
        };
        let up = KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: b' ' as u32,
            modifiers: 0,
        };
        assert!(ctx.wants(&space));
        for _ in 0..3 {
            // Autorepeat must not convert either.
            let result = ctx.handle(&space);
            assert_eq!(result.preedit, "こ");
            assert!(result.candidates.is_empty());
            assert_eq!(result.commit, "");
        }
        let converted = ctx.handle(&up);
        assert_eq!(converted.candidates, vec!["こ"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn space_modifier_does_not_override_bindings_or_commit() {
        let mut settings = config::defaults().unwrap();
        settings.held_keys.insert(b' ' as u32);
        settings.held_keys.insert(b'D' as u32);
        settings
            .chords
            .insert(config::parse_chord("Space+D").unwrap(), "よ".into());
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        let down = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        assert_eq!(key(&mut ctx, "ka").preedit, "か");
        for mods in [config::SHIFT, config::CTRL, config::ALT] {
            let press = KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: b' ' as u32,
                modifiers: mods,
            };
            let release = KakiumeKeyEvent {
                kind: KEY_UP,
                codepoint: b' ' as u32,
                modifiers: mods,
            };
            let held = ctx.handle(&press);
            assert!(held.consumed);
            assert_eq!(held.preedit, "か");
            assert!(
                held.candidates.is_empty(),
                "Space with OS modifier must wait for release"
            );
            ctx.handle(&release);
            assert_eq!(ctx.handle(&down(config::ESCAPE_KEY)).preedit, "か"); // Cancel conversion.
        }
        ctx.handle(&down(b' ' as u32));
        assert!(ctx.candidates().is_empty());
        let deleted = ctx.handle(&down(config::BACKSPACE_KEY));
        assert_eq!(
            (deleted.preedit.as_str(), deleted.commit.as_str()),
            ("", "")
        );
        assert_eq!(ctx.handle(&up(b' ' as u32)).commit, "");
        assert_eq!(key(&mut ctx, "ka").preedit, "か");
        ctx.handle(&down(b' ' as u32));
        assert_eq!(ctx.handle(&down(b'D' as u32)).preedit, "かよ");
        assert_eq!(ctx.handle(&up(b' ' as u32)).commit, "");
        ctx.finish();
        // + is unordered, including when Space is pressed last.
        assert_eq!(ctx.handle(&down(b'D' as u32)).preedit, "");
        assert_eq!(ctx.handle(&down(b' ' as u32)).preedit, "よ");
        ctx.handle(&up(b'D' as u32));
        assert_eq!(ctx.handle(&up(b' ' as u32)).preedit, "よ");
        ctx.finish();
        assert_eq!(key(&mut ctx, "ka").preedit, "か");
        ctx.handle(&down(b' ' as u32));
        ctx.handle(&up(b' ' as u32)); // Start conversion.
        assert!(!ctx.candidates().is_empty());
        ctx.handle(&down(b' ' as u32));
        let canceled = ctx.handle(&KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: config::BACKSPACE_KEY,
            modifiers: config::SHIFT,
        });
        assert_eq!(
            (canceled.preedit.as_str(), canceled.commit.as_str()),
            ("か", "")
        );
        assert!(canceled.candidates.is_empty());
        assert_eq!(ctx.handle(&up(b' ' as u32)).commit, "");
    }

    #[test]
    fn unordered_and_ordered_chord_stages() {
        let dir = std::env::temp_dir().join(format!("kakiume-chord-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        let permutations = ["snd", "sdn", "nsd", "nds", "dsn", "dns"];
        for (pattern, valid) in [
            ("S+N+D", &["snd", "sdn", "nsd", "nds", "dsn", "dns"][..]),
            ("S>N+D", &["snd", "sdn"][..]),
            ("S+N>D", &["snd", "nsd"][..]),
        ] {
            std::fs::write(
                dir.join("romaji.lua"),
                format!("return {{romaji={{['{pattern}']='★'}}}}"),
            )
            .unwrap();
            let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
            for keys in permutations {
                let mut ctx = KakiumeContext {
                    settings: settings.clone(),
                    ..Default::default()
                };
                let mut out = String::new();
                for ch in keys.chars() {
                    let event = KakiumeKeyEvent {
                        kind: KEY_DOWN,
                        codepoint: ch.to_ascii_uppercase() as u32,
                        modifiers: 0,
                    };
                    out = ctx.handle(&event).preedit;
                }
                assert_eq!(
                    out == "★",
                    valid.contains(&keys),
                    "{pattern} with {keys}: {out}"
                );
                for ch in keys.chars() {
                    let event = KakiumeKeyEvent {
                        kind: KEY_UP,
                        codepoint: ch.to_ascii_uppercase() as u32,
                        modifiers: 0,
                    };
                    ctx.handle(&event);
                }
                if valid.contains(&keys) {
                    assert_eq!(ctx.preedit(), "★");
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn arbitrary_held_key_symbols_and_shared_key_names() {
        let dir = std::env::temp_dir().join(format!("kakiume-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua', bindings={{keyname=\"A\",context='input',command='delete_all'}, {keyname=\"L+B\",context='input',command='delete_all'}}}").unwrap();
        std::fs::write(dir.join("romaji.lua"), "return {romaji={[\"L+A\"]='ゃ', Henkan='ひ', Backspace='戻', Space='空', [\"Question\"]='？', [\"2\"]='②', [\"At\"]='＠', Plus='＋', [\"Backslash\"]='円'}}").unwrap();
        let settings = config::load(&dir.join("settings.lua"), false).unwrap();
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        let down = |key, modifiers| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        assert!(ctx.wants(&down(b'L' as u32, 0)));
        assert_eq!(ctx.handle(&down(b'L' as u32, 0)).preedit, ""); // Delay l while held.
        assert_eq!(ctx.handle(&up(b'L' as u32)).preedit, "l"); // Standalone l on release.
        ctx.finish();
        ctx.handle(&down(b'L' as u32, 0));
        assert_eq!(ctx.handle(&down(b'A' as u32, 0)).preedit, "ゃ");
        assert_eq!(ctx.handle(&up(b'L' as u32)).preedit, "ゃ");
        ctx.finish();
        assert_eq!(ctx.handle(&down(config::HENKAN_KEY, 0)).preedit, "ひ"); // User romaji overrides default ime_on binding.
        ctx.finish();
        assert_eq!(ctx.handle(&down(b'?' as u32, config::SHIFT)).preedit, "？");
        ctx.finish();
        assert_eq!(ctx.handle(&down(b'2' as u32, 0)).preedit, "②");
        ctx.finish();
        assert_eq!(ctx.handle(&down(b'@' as u32, config::SHIFT)).preedit, "＠");
        ctx.finish();
        assert_eq!(ctx.handle(&down(b'+' as u32, config::SHIFT)).preedit, "＋");
        ctx.finish();
        assert_eq!(ctx.handle(&down(b'A' as u32, 0)).preedit, ""); // An unordered chord can start with a.
        assert_eq!(ctx.handle(&up(b'A' as u32)).preedit, "あ"); // No input: command cannot delete.
        assert_eq!(ctx.handle(&down(b'A' as u32, 0)).preedit, "あ"); // Bare command waits while a may start l+a.
        assert_eq!(ctx.handle(&up(b'A' as u32)).preedit, ""); // Then delete_all runs on release.
        assert_eq!(ctx.handle(&down(config::BACKSPACE_KEY, 0)).preedit, "戻"); // Explicit romaji overrides default delete_char.
        ctx.finish();
        assert_eq!(ctx.handle(&down(b' ' as u32, 0)).preedit, "空"); // Space may also output text.
        ctx.finish();
        assert_eq!(ctx.handle(&down(b'\\' as u32, 0)).preedit, "円");
        ctx.finish();
        ctx.handle(&down(b'A' as u32, 0));
        assert_eq!(ctx.handle(&up(b'A' as u32)).preedit, "あ");
        ctx.handle(&down(b'L' as u32, 0));
        assert_eq!(ctx.handle(&down(b'B' as u32, 0)).preedit, ""); // Held-key binding.
        assert_eq!(ctx.handle(&up(b'L' as u32)).preedit, "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn symbol_readings_and_conversion_candidates() {
        let symbols: &[(&str, &[&str])] = &[
            ("!", &["！", "‼", "❗"]),
            ("?", &["？", "⁇", "❓"]),
            ("!?", &["！？", "⁉"]),
            ("?!", &["？！", "⁈"]),
            ("\"", &["”", "“", "〟", "〝"]),
            ("#", &["＃"]),
            ("$", &["＄"]),
            ("%", &["％"]),
            ("&", &["＆"]),
            ("'", &["’", "‘"]),
            ("(", &["（", "｟", "〘", "〖"]),
            (")", &["）", "｠", "〙", "〗"]),
            ("-", &["ー", "－"]),
            ("=", &["＝", "≠", "≒", "≡", "〓"]),
            ("^", &["＾"]),
            ("~", &["～"]),
            ("\\", &["￥", "＼"]),
            ("|", &["｜"]),
            ("@", &["＠"]),
            ("`", &["｀"]),
            ("[", &["「", "｢", "『", "［", "【", "〔", "〘", "〖"]),
            ("]", &["」", "｣", "』", "］", "】", "〕", "〙", "〗"]),
            (
                "[]",
                &["「」", "｢｣", "『』", "［］", "【】", "〔〕", "〘〙", "〖〗"],
            ),
            ("()", &["（）", "｟｠", "〘〙", "〖〗"]),
            ("{", &["｛"]),
            ("}", &["｝"]),
            (":", &["："]),
            ("*", &["＊", "×", "※"]),
            ("_", &["＿"]),
            (";", &["；"]),
            ("+", &["＋", "±"]),
            ("+-", &["＋ー", "±"]),
            ("/", &["／", "・", "÷"]),
            (".", &["。", "｡", "…", "．"]),
            ("...", &["。。。", "…"]),
            (",", &["、", "､", "，"]),
        ];
        let mut ctx = KakiumeContext::default();
        for &(input, expected) in symbols {
            assert_eq!(key(&mut ctx, input).preedit, expected[0], "{input}");
            let converted = ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: b' ' as u32,
                modifiers: 0,
            });
            assert_eq!(converted.candidates, expected, "{input}");
            ctx.finish();
        }
        assert_eq!(key(&mut ctx, "ka!?").preedit, "か！？");
        let convert = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: b' ' as u32,
            modifiers: 0,
        };
        assert_eq!(ctx.handle(&convert).candidates, ["か！？", "か⁉"]);
        assert_eq!(key(&mut ctx, "ka!").preedit, "か！");
        let converted = ctx.handle(&KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: b' ' as u32,
            modifiers: 0,
        });
        assert_eq!(converted.candidates, ["か！", "か‼", "か❗"]);
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: b' ' as u32,
                modifiers: 0
            })
            .preedit,
            "か‼"
        );
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::ENTER_KEY,
                modifiers: 0
            })
            .commit,
            "か‼"
        );
        assert_eq!(key(&mut ctx, "....").preedit, "。。。。");
        assert_eq!(key(&mut ctx, "ka+-").preedit, "か＋ー");
        assert_eq!(key(&mut ctx, "[ka]").preedit, "「か」");
        let convert = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: b' ' as u32,
            modifiers: 0,
        };
        assert_eq!(
            ctx.handle(&convert).candidates,
            [
                "「か」",
                "｢か｣",
                "『か』",
                "［か］",
                "【か】",
                "〔か〕",
                "〘か〙",
                "〖か〗"
            ]
        );
        assert_eq!(key(&mut ctx, "ka[ka]").preedit, "か「か」");
        assert_eq!(ctx.handle(&convert).candidates[4], "か【か】");
        assert_eq!(key(&mut ctx, "[ka)").preedit, "「か）");
        assert_eq!(ctx.handle(&convert).candidates, ["「か）"]); // No 【」 or 「｠.
        assert_eq!(key(&mut ctx, "[ka]").preedit, "「か」");
        assert!(!ctx
            .handle(&convert)
            .candidates
            .iter()
            .any(|candidate| candidate.contains("【」")));
    }

    #[test]
    fn recovered_key_release_does_not_extend_an_old_chord() {
        let mut settings = config::defaults().unwrap();
        settings
            .chords
            .insert(config::parse_chord("Space+A").unwrap(), "え".into());
        settings.held_keys.insert(b' ' as u32);
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        let down = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        assert_eq!(ctx.handle(&down(b' ' as u32)).preedit, "");
        // The TSF adapter synthesizes this if Windows did not deliver OnKeyUp.
        assert_eq!(ctx.handle(&up(b' ' as u32)).preedit, "");
        assert_eq!(ctx.handle(&down(b'A' as u32)).preedit, "あ");
        assert_eq!(ctx.handle(&down(b' ' as u32)).preedit, "あ");
        assert_eq!(ctx.handle(&down(b'A' as u32)).preedit, "あえ");
    }

    #[test]
    fn physical_symbol_sequences_with_held_space_show_candidates() {
        let dir =
            std::env::temp_dir().join(format!("kakiume-physical-symbols-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji={[\"Space>W\"]='わ'}}",
        )
        .unwrap();
        let settings = config::load(&dir.join("settings.lua"), false).unwrap();
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        let down = |key, modifiers| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers,
        };
        let up = |key| KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key,
            modifiers: 0,
        };
        for (input, reading, alternative) in [
            ("!?", "！？", "⁉"),
            ("?!", "？！", "⁈"),
            ("+-", "＋ー", "±"),
            ("...", "。。。", "…"),
            ("[]", "「」", "【】"),
            ("()", "（）", "｟｠"),
        ] {
            for ch in input.chars() {
                let mods = if "!?+()".contains(ch) {
                    config::SHIFT
                } else {
                    0
                };
                assert!(ctx.wants(&down(ch as u32, mods)), "{input}: {ch}");
                ctx.handle(&down(ch as u32, mods));
                ctx.handle(&up(ch as u32));
            }
            assert_eq!(ctx.preedit(), reading, "{input}");
            let space_mods = if input == "!?" { config::SHIFT } else { 0 };
            assert_eq!(ctx.handle(&down(b' ' as u32, space_mods)).preedit, reading);
            let converted = ctx.handle(&KakiumeKeyEvent {
                kind: KEY_UP,
                codepoint: b' ' as u32,
                modifiers: space_mods,
            });
            assert_eq!(converted.candidates[0], reading, "{input}");
            assert!(
                converted.candidates.contains(&alternative.into()),
                "{input}"
            );
            ctx.finish();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn user_symbol_override_replaces_default_candidates() {
        let dir = std::env::temp_dir().join(format!("kakiume-symbols-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(
            dir.join("romaji.lua"),
            "return {romaji={[\"Exclam\"]='!', [\"Question\"]={candidates={'?', '¿'}}, [\"LbracketRbracket\"]={pairs={{'〈', '〉'}, {'《', '》'}}}}}",
        )
        .unwrap();
        let settings = config::load(&dir.join("settings.lua"), false).unwrap();
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        assert_eq!(key(&mut ctx, "!").preedit, "!");
        let convert = KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: b' ' as u32,
            modifiers: 0,
        };
        assert_eq!(ctx.handle(&convert).candidates, ["!"]);
        assert_eq!(key(&mut ctx, "?").preedit, "?");
        assert_eq!(ctx.handle(&convert).candidates, ["?", "¿"]);
        assert_eq!(key(&mut ctx, "[").preedit, "〈");
        assert_eq!(key(&mut ctx, "[ka]").preedit, "〈か〉");
        assert_eq!(ctx.handle(&convert).candidates, ["〈か〉", "《か》"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn punctuation_final_n_and_input_deletion() {
        let mut ctx = KakiumeContext::default();
        let press = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        for (key, expected) in [
            (b',' as u32, "、"),
            (b'.' as u32, "、。"),
            (b'[' as u32, "、。「"),
            (b']' as u32, "、。「」"),
        ] {
            let out = ctx.handle(&press(key));
            assert_eq!(out.preedit, expected);
            assert_eq!(out.commit, "");
        }
        assert_eq!(ctx.handle(&press(config::ESCAPE_KEY)).preedit, "");
        assert_eq!(ctx.handle(&press(b'1' as u32)).preedit, "1");
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: '@' as u32,
                modifiers: config::SHIFT
            })
            .preedit,
            "1＠"
        );
        assert_eq!(ctx.handle(&press(config::ESCAPE_KEY)).preedit, "");
        assert_eq!(key(&mut ctx, "an").preedit, "あn");
        let converted = ctx.handle(&press(b' ' as u32));
        assert_eq!(converted.preedit, "あん");
        assert_eq!(converted.candidates, vec!["あん"]);
        assert_eq!(converted.commit, "");
        assert_eq!(ctx.handle(&press(config::ESCAPE_KEY)).preedit, "あn");
        assert_eq!(ctx.handle(&press(config::BACKSPACE_KEY)).preedit, "あ");
        assert_eq!(ctx.handle(&press(config::ESCAPE_KEY)).preedit, "");
    }

    #[test]
    fn ime_off_and_katakana() {
        let mut ctx = KakiumeContext::default();
        let press = |key| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: 0,
        };
        assert!(ctx.wants(&press(config::MUHENKAN_KEY))); // Works while idle.
        assert_eq!(ctx.handle(&press(config::MUHENKAN_KEY)).commit, "");
        assert!(!ctx.wants(&press(b'A' as u32)));
        assert!(!ctx.handle(&press(b'A' as u32)).consumed);
        assert!(ctx.wants(&press(config::HENKAN_KEY)));
        assert!(ctx.handle(&press(config::HENKAN_KEY)).consumed);
        assert_eq!(key(&mut ctx, "an").preedit, "あn");
        assert_eq!(ctx.handle(&press(config::MUHENKAN_KEY)).commit, "あん");
        assert!(!ctx.wants(&press(b'A' as u32)));
        ctx.handle(&press(config::HENKAN_KEY));
        assert_eq!(key(&mut ctx, "kana").preedit, "かな");
        ctx.handle(&press(b' ' as u32));
        let converted = ctx.handle(&press(config::HENKAN_KEY));
        assert_eq!(converted.preedit, "カナ");
        assert_eq!(converted.candidates, vec!["カナ", "かな"]);
        assert_eq!(ctx.handle(&press(config::ENTER_KEY)).commit, "カナ");
    }

    #[test]
    fn segment_boundary_commands() {
        use crate::conversion::Word;
        let mut dict = Dictionary::default();
        dict.left_count = 2;
        dict.matrix = vec![0; 4];
        dict.max_reading = 6;
        for (reading, surface, cost) in [
            ("あ", "亜", 1),
            ("あ", "阿", 2),
            ("あい", "愛", 1),
            ("い", "胃", 1),
            ("いう", "言う", 1),
            ("う", "宇", 1),
        ] {
            dict.words.entry(reading.into()).or_default().push(Word {
                surface: surface.into(),
                left: 1,
                right: 1,
                cost,
            });
        }
        let mut settings = config::defaults().unwrap();
        settings.dictionary = Some(dict);
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        assert_eq!(key(&mut ctx, "aiu").preedit, "あいう");
        let event = |codepoint, modifiers| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint,
            modifiers,
        };
        ctx.handle(&event(b' ' as u32, 0));
        let shrink = event(config::LEFT_KEY, config::SHIFT);
        let expand = event(config::RIGHT_KEY, config::SHIFT);
        let left = event(config::LEFT_KEY, 0);
        let right = event(config::RIGHT_KEY, 0);
        assert!(ctx.wants(&shrink));
        let out = ctx.handle(&shrink);
        assert_eq!(out.segment, "【あい】｜う");
        assert_eq!(out.preedit, "愛宇");
        assert_eq!(out.candidates[0], "愛"); // Only focused segment candidates.
        assert_eq!(ctx.handle(&shrink).segment, "【あ】｜いう");
        assert_eq!(ctx.handle(&right).segment, "あ｜【いう】");
        let later = ctx.handle(&event(b' ' as u32, 0));
        assert_eq!(later.selected, 1);
        assert_eq!(ctx.handle(&left).segment, "【あ】｜いう");
        assert_eq!(
            ctx.handle(&event(b' ' as u32, 0)).preedit.chars().next(),
            Some('阿')
        );
        assert_eq!(ctx.handle(&right).selected, 1); // Selection on the other segment survives focus changes.
        let katakana = ctx.handle(&event(config::HENKAN_KEY, 0));
        assert_eq!(katakana.preedit, "阿イウ"); // Only the focused segment becomes katakana.
        assert_eq!(
            (katakana.focus_start, katakana.focus_len),
            ("阿".len(), "イウ".len())
        );
        assert_eq!(ctx.handle(&left).preedit, "阿イウ");
        assert_eq!(ctx.handle(&right).preedit, "阿イウ");
        let out = ctx.handle(&shrink); // Split the last segment into two.
        assert_eq!(out.segment, "あ｜【い】｜う");
        assert_eq!(out.preedit, "阿胃宇");
        assert_eq!(ctx.handle(&expand).segment, "あ｜【いう】"); // Merge the one-char next segment.
        assert_eq!(ctx.handle(&shrink).preedit, "阿胃宇");
        let pointer = ffi_result(ctx.handle(&right));
        unsafe {
            assert_eq!(
                ((*pointer).focus_start, (*pointer).focus_len),
                ("阿胃".len(), "宇".len())
            );
            assert_eq!(
                CStr::from_ptr((*pointer).segment).to_str().unwrap(),
                "あ｜い｜【う】"
            );
            kakiume_result_destroy(pointer);
        }
        assert_eq!(ctx.handle(&event(config::ENTER_KEY, 0)).commit, "阿胃宇");
        assert!(ctx.segments.is_empty());
        assert_eq!(key(&mut ctx, "aiu").preedit, "あいう");
        ctx.handle(&event(b' ' as u32, 0));
        ctx.handle(&shrink);
        let canceled = ctx.handle(&event(config::ESCAPE_KEY, 0));
        assert_eq!(canceled.preedit, "あいう");
        assert_eq!(canceled.commit, "");
    }

    #[test]
    fn focused_span_uses_utf8_bytes() {
        let ctx = KakiumeContext {
            segments: vec![
                ConversionSegment {
                    fixed: false,
                    fixed_reading: None,
                    alternatives: Vec::new(),
                    reading: "き".into(),
                    candidates: vec!["𠮷".into()],
                    selected: 0,
                },
                ConversionSegment {
                    fixed: false,
                    fixed_reading: None,
                    alternatives: Vec::new(),
                    reading: "あ".into(),
                    candidates: vec!["あ".into()],
                    selected: 0,
                },
            ],
            focused_segment: 1,
            ..Default::default()
        };
        let out = ctx.output(false, String::new());
        assert_eq!(out.preedit, "𠮷あ");
        assert_eq!((out.focus_start, out.focus_len), ("𠮷".len(), "あ".len()));
    }

    #[test]
    fn edit_and_separate_contexts() {
        let mut a = KakiumeContext::default();
        let mut b = KakiumeContext::default();
        assert_eq!(key(&mut a, "ka").preedit, "か");
        assert_eq!(key(&mut b, "mi").preedit, "み");
        assert_eq!(
            a.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::BACKSPACE_KEY,
                modifiers: 0
            })
            .preedit,
            ""
        );
        assert_eq!(key(&mut a, "ata").preedit, "あた");
        let deleted = a.handle(&KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: config::BACKSPACE_KEY,
            modifiers: 0,
        });
        assert_eq!(deleted.preedit, "あ");
        assert_eq!(deleted.commit, "");
        assert_eq!(
            b.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::ENTER_KEY,
                modifiers: 0
            })
            .commit,
            "み"
        );
        assert_eq!(
            a.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::ENTER_KEY,
                modifiers: 0
            })
            .commit,
            "あ"
        );
    }

    #[test]
    fn chord_and_bare_binding() {
        let mut settings = config::defaults().unwrap();
        settings.held_keys.insert(b' ' as u32);
        settings
            .chords
            .insert(config::parse_chord("Space+E").unwrap(), "き".into());
        settings
            .chords
            .insert(config::parse_chord("Ctrl+J").unwrap(), "じ".into());
        let mut ctx = KakiumeContext {
            settings: Arc::new(settings),
            ..Default::default()
        };
        let down = |key, mods| KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: key,
            modifiers: mods,
        };
        let up_space = KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: 0x20,
            modifiers: 0,
        };
        assert!(ctx.wants(&down(0x20, 0)));
        assert_eq!(ctx.handle(&down(0x20, 0)).commit, "");
        assert!(ctx.wants(&down(b'E' as u32, 0)));
        assert_eq!(ctx.handle(&down(b'E' as u32, 0)).preedit, "き");
        assert_eq!(ctx.handle(&up_space).commit, "");
        assert_eq!(ctx.handle(&down(b'J' as u32, config::CTRL)).preedit, "きじ");
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::BACKSPACE_KEY,
                modifiers: 0
            })
            .preedit,
            "き"
        );
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::ENTER_KEY,
                modifiers: 0
            })
            .commit,
            "き"
        );
        assert_eq!(ctx.handle(&down(0x20, 0)).commit, "");
        assert_eq!(ctx.handle(&up_space).commit, " ");
        ctx.handle(&down(0x20, 0));
        let unmatched = ctx.handle(&down(b'A' as u32, 0));
        assert_eq!(unmatched.commit, ""); // Holding Space never forces a commit.
        assert_eq!(unmatched.preedit, "あ");
        assert_eq!(ctx.handle(&up_space).commit, "");
        assert!(!ctx.wants(&down(b'J' as u32, config::SHIFT)));
    }

    #[test]
    fn passthrough_and_invalid() {
        let mut ctx = KakiumeContext::default();
        let modified = ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: 'a' as u32,
            modifiers: 1,
        });
        assert!(!modified.consumed);
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: 0x110000,
                modifiers: 0
            })
            .status,
            1
        );
        assert!(
            !ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: config::ENTER_KEY,
                modifiers: 0
            })
            .consumed
        );
    }
}
