mod config;
mod conversion;
mod search;
mod segmenter;
pub use conversion::Dictionary;

use config::{printable, Chord, Command, Context, RomajiRule, Settings, ALL_MODS};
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

/// The pointer is valid until the next context creation on the calling thread.
#[no_mangle]
pub extern "C" fn kakiume_last_error() -> *const c_char {
    LAST_ERROR.with(|error| error.borrow().as_ptr())
}

/// One context per focused input session. Calls to the same context must be serialized.
pub struct KakiumeContext {
    raw: String,
    kana: String,
    space_down: bool,
    space_used: bool,
    held_down: Option<(u32, u32, bool)>, // key, OS modifiers, used in a combination
    candidates: Vec<String>,
    selected: usize,
    conversion_reading: String,
    segments: Vec<ConversionSegment>,
    focused_segment: usize,
    ime_enabled: bool,
    settings: Arc<Settings>,
}

impl Default for KakiumeContext {
    fn default() -> Self {
        Self {
            raw: String::new(),
            kana: String::new(),
            space_down: false,
            space_used: false,
            held_down: None,
            candidates: Vec::new(),
            selected: 0,
            conversion_reading: String::new(),
            segments: Vec::new(),
            focused_segment: 0,
            ime_enabled: true,
            settings: Arc::new(config::defaults().expect("bundled romaji.lua must be valid")),
        }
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
const BACKSPACE: u32 = 1;
const ENTER: u32 = 2;
const KEY_DOWN: u32 = 3;
const KEY_UP: u32 = 4;

fn typing_symbol(key: u32, mods: u32) -> bool {
    let symbol = char::from_u32(key).is_some_and(|ch| !ch.is_alphanumeric() && ch != ' ');
    let alt_gr = mods & (config::CTRL | config::ALT) == (config::CTRL | config::ALT)
        && mods & config::WIN == 0;
    symbol && (mods == config::SHIFT || alt_gr)
}

fn render(raw: &str, finalize: bool, settings: &Settings) -> String {
    let mut out = String::new();
    let mut pending = raw.to_owned();
    while !pending.is_empty() {
        // Commit the shortest applicable rule first. A carry rule emits text, then
        // puts its remainder back in front of the unread input (kk + a -> っ + ka).
        let found = (1..=pending.len().min(settings.max_key_len)).find_map(|len| {
            let rule = settings.romaji.get(&pending[..len])?;
            if matches!(rule, RomajiRule::Final(_)) && (!finalize || len != pending.len()) {
                None
            } else {
                Some((len, rule))
            }
        });
        if let Some((len, rule)) = found {
            match rule {
                RomajiRule::Output(text) | RomajiRule::Final(text) => {
                    out.push_str(text);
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
            out.push(pending.remove(0));
        }
    }
    out
}

struct ConversionSegment {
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
    fn conversion_text(&self) -> String {
        self.segments
            .iter()
            .map(|segment| segment.candidates[segment.selected].as_str())
            .collect()
    }

    fn preedit(&self) -> String {
        if !self.candidates.is_empty() {
            return self.conversion_text();
        }
        let mut out = self.kana.clone();
        out.push_str(&render(&self.raw, false, &self.settings));
        out
    }

    fn clear_conversion(&mut self) {
        self.candidates.clear();
        self.selected = 0;
        self.conversion_reading.clear();
        self.segments.clear();
        self.focused_segment = 0;
    }

    fn focused_span(&self) -> (usize, usize) {
        if self.candidates.is_empty() {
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
        self.clear_conversion();
        let mut out = std::mem::take(&mut self.kana);
        out.push_str(&render(&self.raw, true, &self.settings));
        self.raw.clear();
        out
    }

    fn wants(&self, event: &KakiumeKeyEvent) -> bool {
        if matches!(event.kind, BACKSPACE | ENTER) {
            let mapped = KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: if event.kind == BACKSPACE {
                    config::BACKSPACE_KEY
                } else {
                    config::ENTER_KEY
                },
                modifiers: event.modifiers,
            };
            return self.wants(&mapped);
        }
        if !self.ime_enabled {
            return event.kind == KEY_DOWN
                && matches!(
                    self.bound_command(event.codepoint, event.modifiers),
                    Some(Command::ImeOn | Command::ImeOff)
                );
        }
        match event.kind {
            KEY_UP => {
                (event.codepoint == 0x20 && self.space_down)
                    || self.held_down.is_some_and(|h| h.0 == event.codepoint)
            }
            TEXT => {
                event.modifiers == 0
                    && char::from_u32(event.codepoint).is_some_and(|c| !c.is_control())
            }
            KEY_DOWN if event.modifiers & !ALL_MODS == 0 => {
                let key = event.codepoint;
                if self.bound_command(key, event.modifiers).is_some() {
                    return true;
                }
                if key == 0x20 && event.modifiers == 0 && self.settings.space_shift {
                    return true;
                }
                if self.held_down.is_some()
                    || self.settings.held_keys.contains(&key)
                    || self.key_output(key, event.modifiers, None).is_some()
                    || self
                        .key_output(key, event.modifiers, self.held_down.map(|h| h.0))
                        .is_some()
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
                        || (self.space_down && printable(key))
                })
            }
            _ => false,
        }
    }

    fn emit_key(&mut self, key: u32, mods: u32, commit: &mut String) -> bool {
        if let Some(text) = self.key_output(key, mods, None) {
            if !self.candidates.is_empty() {
                commit.push_str(&self.conversion_text());
                self.raw.clear();
                self.kana.clear();
                self.clear_conversion();
            }
            self.kana.push_str(&render(&self.raw, true, &self.settings));
            self.raw.clear();
            self.kana.push_str(&text);
            return true;
        }
        let Some(ch) = char::from_u32(key) else {
            return false;
        };
        let shifted_symbol = typing_symbol(key, mods);
        if mods != 0 && !shifted_symbol {
            return false;
        }
        if self.candidates.is_empty()
            && !self.settings.romaji.contains_key(&ch.to_string())
            && !ch.is_ascii_alphabetic()
            && !self.settings.accepts_symbol(&self.raw, ch)
            && !printable(key)
            && ch != ' '
        {
            return false;
        }
        if !self.candidates.is_empty() {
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
        } else if !ch.is_control() {
            commit.push_str(&self.finish());
            commit.push(ch);
        } else {
            return false;
        }
        true
    }

    fn handle(&mut self, event: &KakiumeKeyEvent) -> Output {
        if matches!(event.kind, BACKSPACE | ENTER) {
            let mapped = KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: if event.kind == BACKSPACE {
                    config::BACKSPACE_KEY
                } else {
                    config::ENTER_KEY
                },
                modifiers: event.modifiers,
            };
            return self.handle(&mapped);
        }
        let mut status = 0;
        let mut consumed = false;
        let mut commit = String::new();
        if event.kind == KEY_DOWN && self.held_down.is_some_and(|h| h.0 == event.codepoint) {
            return self.output(true, commit); // Ignore key repeat while held.
        }
        if event.kind == KEY_DOWN {
            if let Some(held) = self.held_down {
                let chord = self.chord(event.codepoint, event.modifiers, Some(held.0));
                if !self.settings.chords.contains_key(&chord)
                    && !self.settings.bindings.contains_key(&(
                        chord,
                        if self.candidates.is_empty() {
                            Context::Input
                        } else {
                            Context::Conversion
                        },
                    ))
                {
                    self.held_down = None;
                    if !held.2 {
                        self.emit_key(held.0, held.1, &mut commit);
                    }
                }
            }
        }
        let command_key = match event.kind {
            KEY_DOWN => Some(event.codepoint),
            BACKSPACE => Some(config::BACKSPACE_KEY),
            ENTER => Some(config::ENTER_KEY),
            _ => None,
        };
        if let Some(key) = command_key {
            if !(key == b' ' as u32 && event.modifiers == 0 && self.settings.space_shift) {
                if let Some(command) = self.bound_command(key, event.modifiers) {
                    if self.execute_command(command, &mut commit) {
                        if self.space_down && key != b' ' as u32 {
                            self.space_used = true;
                        }
                        if let Some(held) = self.held_down.as_mut() {
                            held.2 = true;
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
                if !self.candidates.is_empty() {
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
            KEY_DOWN
                if event.codepoint == 0x20 && event.modifiers == 0 && self.settings.space_shift =>
            {
                if !self.space_down {
                    self.space_down = true;
                    self.space_used = false;
                }
                consumed = true;
            }
            KEY_DOWN => {
                if let Some(held) = self.held_down {
                    if let Some(text) =
                        self.key_output(event.codepoint, event.modifiers, Some(held.0))
                    {
                        if !self.candidates.is_empty() {
                            commit.push_str(&self.conversion_text());
                            self.raw.clear();
                            self.kana.clear();
                            self.clear_conversion();
                        }
                        self.kana.push_str(&render(&self.raw, true, &self.settings));
                        self.raw.clear();
                        self.kana.push_str(&text);
                        if let Some(held) = self.held_down.as_mut() {
                            held.2 = true;
                        }
                        if self.space_down {
                            self.space_used = true;
                        }
                        consumed = true;
                    }
                }
                if !consumed
                    && self.held_down.is_none()
                    && self.settings.held_keys.contains(&event.codepoint)
                    && event.modifiers == 0
                {
                    self.held_down = Some((event.codepoint, event.modifiers, false));
                    consumed = true;
                }
                if !consumed {
                    if self.space_down
                        && !self.space_used
                        && self
                            .key_output(event.codepoint, event.modifiers, None)
                            .is_none()
                    {
                        commit.push_str(&self.finish());
                        commit.push(' ');
                        self.space_used = true;
                    }
                    consumed = self.emit_key(event.codepoint, event.modifiers, &mut commit);
                    if consumed && self.space_down {
                        self.space_used = true;
                    }
                    if !consumed && self.space_down && event.codepoint != b' ' as u32 {
                        self.space_used = true;
                    }
                }
            }
            KEY_UP if event.codepoint == 0x20 && self.space_down => {
                let used = self.space_used;
                self.space_down = false; // Space-alone is not a Space+... chord.
                self.space_used = false;
                if !used {
                    if let Some(command) = self.bound_command(b' ' as u32, 0) {
                        if !self.execute_command(command, &mut commit) {
                            self.emit_key(b' ' as u32, 0, &mut commit);
                        }
                    } else {
                        self.emit_key(b' ' as u32, 0, &mut commit);
                    }
                }
                consumed = true;
            }
            KEY_UP if self.held_down.is_some_and(|h| h.0 == event.codepoint) => {
                let (key, mods, used) = self.held_down.take().unwrap();
                if !used {
                    self.emit_key(key, mods, &mut commit);
                }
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
            candidates: self.candidates.clone(),
            selected: self.selected,
            segment: self.segment_label(),
            focus_start,
            focus_len,
        }
    }

    fn chord(&self, key: u32, mods: u32, held: Option<u32>) -> Chord {
        Chord {
            key,
            mods,
            space: self.space_down && held.is_none(),
            held,
        }
    }

    fn key_output(&self, key: u32, mods: u32, held: Option<u32>) -> Option<String> {
        let chord = self.chord(key, mods, held);
        self.settings
            .chords
            .get(&chord)
            .or_else(|| {
                let symbol =
                    char::from_u32(key).is_some_and(|ch| !ch.is_alphanumeric() && ch != ' ');
                if symbol && mods & config::SHIFT != 0 {
                    self.settings
                        .chords
                        .get(&self.chord(key, mods & !config::SHIFT, held))
                } else {
                    None
                }
            })
            .cloned()
    }

    fn bound_command(&self, key: u32, mods: u32) -> Option<Command> {
        let context = if self.candidates.is_empty() {
            Context::Input
        } else {
            Context::Conversion
        };
        let chord = self.chord(key, mods, self.held_down.map(|h| h.0));
        let binding = |chord: Chord| {
            if self.settings.user_chords.contains(&chord)
                && !self.settings.user_bindings.contains(&(chord, context))
            {
                return None;
            }
            if self.settings.held_keys.contains(&key)
                && !self.settings.user_bindings.contains(&(chord, context))
            {
                return None;
            }
            self.settings.bindings.get(&(chord, context)).copied()
        };
        let command = binding(chord).or_else(|| {
            let symbol = char::from_u32(key).is_some_and(|ch| !ch.is_alphanumeric() && ch != ' ');
            if symbol && mods & config::SHIFT != 0 {
                binding(self.chord(key, mods & !config::SHIFT, self.held_down.map(|h| h.0)))
            } else {
                None
            }
        });
        if !self.ime_enabled {
            return command.filter(|c| matches!(c, Command::ImeOn | Command::ImeOff));
        }
        if context == Context::Input
            && self.raw.is_empty()
            && self.kana.is_empty()
            && !self.settings.user_bindings.contains(&(chord, context))
            && !matches!(command, Some(Command::ImeOff | Command::ImeOn))
        {
            return None;
        }
        command
    }

    fn choices(&self, reading: &str) -> Vec<String> {
        self.settings
            .dictionary
            .as_ref()
            .map_or_else(|| vec![reading.to_owned()], |d| d.candidates(reading, 9))
    }

    fn refresh_segment(&mut self, index: usize) {
        let reading = self.segments[index].reading.clone();
        let mut candidates = self.choices(&reading);
        if candidates.is_empty() {
            candidates.push(reading);
        }
        self.segments[index].candidates = candidates;
        self.segments[index].selected = 0;
    }

    fn show_focused_segment(&mut self) {
        self.candidates = self.segments[self.focused_segment].candidates.clone();
        self.selected = self.segments[self.focused_segment].selected;
    }

    fn move_focus(&mut self, right: bool) {
        if right && self.focused_segment + 1 < self.segments.len() {
            self.focused_segment += 1;
        }
        if !right && self.focused_segment > 0 {
            self.focused_segment -= 1;
        }
        self.show_focused_segment();
    }

    fn resize_segment(&mut self, longer: bool) {
        let index = self.focused_segment;
        if longer {
            if index + 1 >= self.segments.len() {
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
            if index + 1 == self.segments.len() {
                self.segments.push(ConversionSegment {
                    reading: last.to_string(),
                    candidates: Vec::new(),
                    selected: 0,
                });
            } else {
                self.segments[index + 1].reading.insert(0, last);
            }
            self.refresh_segment(index + 1);
        }
        self.refresh_segment(index);
        self.show_focused_segment();
        debug_assert_eq!(
            self.segments
                .iter()
                .map(|s| s.reading.as_str())
                .collect::<String>(),
            self.conversion_reading
        );
    }

    fn execute_command(&mut self, command: Command, commit: &mut String) -> bool {
        match command {
            Command::Convert if self.candidates.is_empty() => {
                let mut reading = self.kana.clone();
                reading.push_str(&render(&self.raw, true, &self.settings));
                if reading.is_empty() {
                    return false;
                }
                self.conversion_reading = reading.clone();
                self.segments = vec![ConversionSegment {
                    reading,
                    candidates: Vec::new(),
                    selected: 0,
                }];
                self.focused_segment = 0;
                self.refresh_segment(0);
                self.show_focused_segment();
            }
            Command::NextCandidate if !self.candidates.is_empty() => {
                self.selected = (self.selected + 1) % self.candidates.len();
                self.segments[self.focused_segment].selected = self.selected;
            }
            Command::PrevCandidate if !self.candidates.is_empty() => {
                self.selected = (self.selected + self.candidates.len() - 1) % self.candidates.len();
                self.segments[self.focused_segment].selected = self.selected;
            }
            Command::SegmentShorter if !self.candidates.is_empty() => self.resize_segment(false),
            Command::SegmentLonger if !self.candidates.is_empty() => self.resize_segment(true),
            Command::FocusPrevious if !self.candidates.is_empty() => self.move_focus(false),
            Command::FocusNext if !self.candidates.is_empty() => self.move_focus(true),
            Command::DeleteChar if self.candidates.is_empty() => {
                let mut visible = self.preedit();
                if visible.pop().is_none() {
                    return false;
                }
                self.kana = visible;
                self.raw.clear();
            }
            Command::DeleteAll if self.candidates.is_empty() => {
                if self.raw.is_empty() && self.kana.is_empty() {
                    return false;
                }
                self.raw.clear();
                self.kana.clear();
            }
            Command::ImeOff if self.candidates.is_empty() => {
                *commit = self.finish();
                self.ime_enabled = false;
                self.space_down = false;
                self.space_used = false;
                self.held_down = None;
            }
            Command::ImeOn if self.candidates.is_empty() => self.ime_enabled = true,
            Command::Katakana if !self.candidates.is_empty() => {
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
                if let Some(index) = self.candidates.iter().position(|s| s == &katakana) {
                    self.selected = index;
                } else {
                    self.candidates.insert(0, katakana);
                    if self.candidates.len() > 9 {
                        let last_non_kana = self.candidates.len() - 2;
                        self.candidates.remove(last_non_kana);
                    }
                    self.selected = 0;
                }
                self.segments[self.focused_segment].candidates = self.candidates.clone();
                self.segments[self.focused_segment].selected = self.selected;
            }
            Command::Commit => {
                if !self.candidates.is_empty() {
                    *commit = self.conversion_text();
                    self.raw.clear();
                    self.kana.clear();
                    self.clear_conversion();
                } else if !self.raw.is_empty() || !self.kana.is_empty() {
                    *commit = self.finish();
                } else {
                    return false;
                }
            }
            Command::Cancel if !self.candidates.is_empty() => self.clear_conversion(),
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
            Box::into_raw(Box::new(KakiumeContext {
                raw: String::new(),
                kana: String::new(),
                space_down: false,
                space_used: false,
                held_down: None,
                candidates: Vec::new(),
                selected: 0,
                conversion_reading: String::new(),
                segments: Vec::new(),
                focused_segment: 0,
                ime_enabled: true,
                settings,
            }))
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
mod tests {
    use super::*;

    fn key(ctx: &mut KakiumeContext, text: &str) -> Output {
        let mut out = ctx.handle(&KakiumeKeyEvent {
            kind: ENTER,
            codepoint: 0,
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
                kind: ENTER,
                codepoint: 0,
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
            "return {romaji = {l = 'ー', kk = {'促', 'k'}, nk = {'継', 'k'}, nn = 'N', n = {final = '終'}, [\"k'\"] = '印'}}",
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
        settings.space_shift = true;
        settings.chords.insert(
            Chord {
                key: b'E' as u32,
                mods: 0,
                space: true,
                held: None,
            },
            "き".into(),
        );
        ctx.settings = Arc::new(settings);
        assert_eq!(key(&mut ctx, "ka").preedit, "か");
        ctx.handle(&space);
        assert!(ctx.candidates.is_empty()); // Wait for Space release, in case a chord follows.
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
    fn arbitrary_held_key_symbols_and_shared_key_names() {
        let dir = std::env::temp_dir().join(format!("kakiume-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua', bindings={{keyname='a',context='input',command='delete_all'}, {keyname='l+b',context='input',command='delete_all'}}}").unwrap();
        std::fs::write(dir.join("romaji.lua"), "return {romaji={['l+a']='ゃ', Henkan='ひ', Backspace='戻', Space='空', ['?']='？', ['2']='②', ['@']='＠', Plus='＋', ['￥']='円'}}").unwrap();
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
        assert_eq!(ctx.handle(&down(b'A' as u32, 0)).preedit, "あ"); // No input: command cannot delete.
        assert_eq!(ctx.handle(&down(b'A' as u32, 0)).preedit, ""); // binding keyname=a is accepted.
        assert_eq!(ctx.handle(&down(config::BACKSPACE_KEY, 0)).preedit, "戻"); // Explicit romaji overrides default delete_char.
        ctx.finish();
        assert_eq!(ctx.handle(&down(b' ' as u32, 0)).preedit, "空"); // Space may also output text.
        ctx.finish();
        assert_eq!(ctx.handle(&down('￥' as u32, 0)).preedit, "円");
        ctx.finish();
        assert_eq!(ctx.handle(&down(b'A' as u32, 0)).preedit, "あ");
        ctx.handle(&down(b'L' as u32, 0));
        assert_eq!(ctx.handle(&down(b'B' as u32, 0)).preedit, ""); // Held-key binding.
        assert_eq!(ctx.handle(&up(b'L' as u32)).preedit, "");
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
            "1@"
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
        let mut ctx = KakiumeContext::default();
        ctx.segments = vec![
            ConversionSegment {
                reading: "き".into(),
                candidates: vec!["𠮷".into()],
                selected: 0,
            },
            ConversionSegment {
                reading: "あ".into(),
                candidates: vec!["あ".into()],
                selected: 0,
            },
        ];
        ctx.focused_segment = 1;
        ctx.show_focused_segment();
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
                kind: BACKSPACE,
                codepoint: 0,
                modifiers: 0
            })
            .preedit,
            ""
        );
        assert_eq!(key(&mut a, "ata").preedit, "あた");
        let deleted = a.handle(&KakiumeKeyEvent {
            kind: BACKSPACE,
            codepoint: 0,
            modifiers: 0,
        });
        assert_eq!(deleted.preedit, "あ");
        assert_eq!(deleted.commit, "");
        assert_eq!(
            b.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .commit,
            "み"
        );
        assert_eq!(
            a.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .commit,
            "あ"
        );
    }

    #[test]
    fn chord_and_space_shift() {
        let mut settings = config::defaults().unwrap();
        settings.space_shift = true;
        settings.chords.insert(
            Chord {
                key: b'E' as u32,
                mods: 0,
                space: true,
                held: None,
            },
            "き".into(),
        );
        settings.chords.insert(
            Chord {
                key: b'J' as u32,
                mods: config::CTRL,
                space: false,
                held: None,
            },
            "じ".into(),
        );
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
                kind: BACKSPACE,
                codepoint: 0,
                modifiers: 0
            })
            .preedit,
            "き"
        );
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .commit,
            "き"
        );
        assert_eq!(ctx.handle(&down(0x20, 0)).commit, "");
        assert_eq!(ctx.handle(&up_space).commit, " ");
        ctx.handle(&down(0x20, 0));
        let unmatched = ctx.handle(&down(b'A' as u32, 0));
        assert_eq!(unmatched.commit, " ");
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
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .consumed,
            false
        );
    }
}
