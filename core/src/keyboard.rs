//! Release-order recognition and delivery ownership. No Lua is run by preflight.
use crate::config::{self, Chord, Command, Context, KeyOutput, ShiftMode};
use crate::keyscript::{Operation, Runtime, Script, ScriptKind, Snapshot};
use crate::{last_error, KakiumeContext, KakiumeKeyEvent, Output, KEY_DOWN, KEY_UP, TEXT};
use std::collections::VecDeque;
use std::ffi::CString;

mod sequence;

pub(crate) fn base(key: u32) -> u32 {
    match key {
        config::LSHIFT_KEY | config::RSHIFT_KEY => config::SHIFT_KEY,
        config::LCTRL_KEY | config::RCTRL_KEY => config::CTRL_KEY,
        config::LALT_KEY | config::RALT_KEY => config::ALT_KEY,
        config::LWIN_KEY | config::RWIN_KEY => config::WIN_KEY,
        k => k,
    }
}
pub(crate) fn modifier(key: u32) -> u32 {
    match base(key) {
        config::SHIFT_KEY => config::SHIFT,
        config::CTRL_KEY => config::CTRL,
        config::ALT_KEY => config::ALT,
        config::WIN_KEY => config::WIN,
        _ => 0,
    }
}
pub(crate) fn valid(key: u32) -> bool {
    char::from_u32(key).is_some_and(|c| !c.is_control())
        || config::KEY_NAMES.iter().any(|(_, k)| *k == key)
        || (config::F1_KEY..config::F1_KEY + 24).contains(&key)
}

// What a key typed with Shift is, under the `shiftMode` of the table.
enum Shifted {
    Same,
    As(Stroke),
    Swallow,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ForwardEvent {
    pub kind: u32,
    pub codepoint: u32,
    pub modifiers: u32,
    /// Opaque adapter identity (Windows VK/scan/extended). Zero for TEXT/legacy callers.
    pub physical: u32,
    /// The key without Shift (`3` for the key that types `#`); zero when the adapter does not know.
    pub base: u32,
}
#[derive(Clone, Debug)]
struct Press {
    id: u64,
    event: ForwardEvent,
    used: bool,
    claimed: bool,
    delivered: bool, // Host has an outstanding down (original or queued).
    passed: bool,    // This physical press was delivered originally, not replayed.
    repeat: Option<(Context, Command)>,
    stopped: bool,
    // Already ran when pressed (`trigger = "press"`): the release does nothing, and
    // later strokes do not count it as a held key.
    fired: bool,
    // Set by `ignore_keyevent_pressed()`: the release does nothing until a new key
    // is pressed. Such a key is also `used`; a new press undoes both.
    ignored: bool,
}
#[derive(Clone, Debug)]
struct Stroke {
    keys: Vec<Press>, // Original press order; main key is last.
    mask: u32,
    repeat: bool,
    text: Option<char>,
}
impl Stroke {
    fn main(&self) -> &Press {
        self.keys.last().unwrap()
    }
    fn matches(&self, chord: &Chord) -> bool {
        let mut mask = self.mask;
        for key in chord.groups.iter().flatten() {
            mask &= !modifier(*key);
        }
        if mask != 0
            && !(crate::typing_symbol(self.main().event.codepoint, mask)
                && mask & !config::SHIFT == 0)
        {
            return false;
        }
        let mut keys: Vec<u32> = self
            .keys
            .iter()
            .filter(|p| {
                modifier(p.event.codepoint) == 0
                    || chord
                        .groups
                        .iter()
                        .flatten()
                        .any(|key| *key == p.event.codepoint || *key == base(p.event.codepoint))
                    || p.id == self.main().id
            })
            .map(|p| p.event.codepoint)
            .collect();
        let mut generic_seen = Vec::new();
        keys.retain(|key| {
            let generic = base(*key);
            if modifier(*key) != 0
                && chord
                    .groups
                    .iter()
                    .flatten()
                    .any(|wanted| *wanted == generic)
            {
                if generic_seen.contains(&generic) {
                    return false;
                }
                generic_seen.push(generic);
            }
            true
        });
        // A mask-only caller has no physical modifier presses to order. Supply
        // generic modifiers before the main key; physical callers retain order.
        let mut implicit = Vec::new();
        for key in chord.groups.iter().flatten() {
            let bit = modifier(*key);
            if matches!(
                *key,
                config::SHIFT_KEY | config::CTRL_KEY | config::ALT_KEY | config::WIN_KEY
            ) && self.mask & bit != 0
                && !keys.iter().any(|k| modifier(*k) == bit)
            {
                implicit.push(*key);
            }
        }
        implicit.extend(keys);
        keys = implicit;
        if keys.len() != chord.groups.iter().map(Vec::len).sum::<usize>() {
            return false;
        }
        let mut stage = 0;
        let mut seen = Vec::new();
        for key in keys {
            let Some((i, expected)) = chord.groups.iter().enumerate().find_map(|(i, group)| {
                group
                    .iter()
                    .find(|k| **k == key || **k == base(key))
                    .map(|k| (i, *k))
            }) else {
                return false;
            };
            if i < stage
                || seen.contains(&expected)
                || chord.groups[..i]
                    .iter()
                    .flatten()
                    .any(|k| !seen.contains(k))
            {
                return false;
            }
            stage = i;
            seen.push(expected);
        }
        true
    }
}

#[derive(Clone)]
pub(crate) struct Keyboard {
    pressed: Vec<Press>,
    next_id: u64,
    pub hold_modifiers: bool,
    pub forward: VecDeque<ForwardEvent>,
    sequence: Vec<Press>,
    /// A key string of several strokes that has been started.
    pending: Option<Box<sequence::Pending>>,
}
impl Default for Keyboard {
    fn default() -> Self {
        Self {
            pressed: Vec::new(),
            next_id: 0,
            hold_modifiers: true,
            forward: VecDeque::new(),
            sequence: Vec::new(),
            pending: None,
        }
    }
}
impl Keyboard {
    /// No key is held, and nothing waits to be delivered or completed.
    pub(super) fn is_idle(&self) -> bool {
        self.pressed.is_empty()
            && self.forward.is_empty()
            && self.sequence.is_empty()
            && self.pending.is_none()
    }
    /// Goes on numbering the presses where `old` was.
    pub(super) fn keep_ids(&mut self, old: &Self) {
        self.next_id = old.next_id;
    }
    fn index(&self, event: &ForwardEvent) -> Option<usize> {
        self.pressed.iter().position(|p| {
            if event.physical != 0 {
                p.event.physical == event.physical
            } else {
                p.event.codepoint == event.codepoint
            }
        })
    }
    fn press(&self, id: u64) -> Option<&Press> {
        self.pressed.iter().find(|p| p.id == id)
    }
    fn press_mut(&mut self, id: u64) -> Option<&mut Press> {
        self.pressed.iter_mut().find(|p| p.id == id)
    }
    fn stroke(&self, index: usize, current_mods: u32, repeat: bool) -> Stroke {
        let main = self.pressed[index].clone();
        let mut keys: Vec<_> = self
            .pressed
            .iter()
            .filter(|p| p.id < main.id && p.repeat.is_none() && !p.stopped && !p.fired)
            .cloned()
            .collect();
        let mask = keys
            .iter()
            .fold(main.event.modifiers & current_mods, |m, p| {
                m | modifier(p.event.codepoint)
            })
            & !modifier(main.event.codepoint);
        keys.push(main);
        Stroke {
            keys,
            mask,
            repeat,
            text: None,
        }
    }
    fn mark_claimed(&mut self, stroke: &Stroke) {
        for p in &stroke.keys {
            if let Some(p) = self.press_mut(p.id) {
                p.claimed = true;
            }
        }
    }
    // Retain delivery obligations, but never finish an interrupted chord on refocus.
    pub fn cancel(&mut self, physical: u32) {
        self.pressed.retain(|p| p.event.physical != physical);
    }
    #[cfg(test)]
    pub(crate) fn pressed_count(&self) -> usize {
        self.pressed.len()
    }
    // A new key press makes keys that were ignored count again, so they join the next chord.
    fn restore_ignored(&mut self) {
        for p in self.pressed.iter_mut().filter(|p| p.ignored) {
            p.ignored = false;
            p.used = false;
        }
    }
    pub fn discard_sequence(&mut self) {
        self.sequence.clear();
        self.pending = None;
    }
    pub fn suspend(&mut self) {
        self.forward.clear();
        self.sequence.clear();
        self.pending = None;
        self.pressed.retain(|p| p.delivered);
        for p in &mut self.pressed {
            p.used = true;
            p.claimed = true;
            p.repeat = None;
            p.stopped = true;
        }
    }
}

// Only editor data is rolled back. Lua locals deliberately persist, as with Lua exceptions.
#[derive(Clone)]
struct Editor {
    mode: Option<crate::modes::Active>,
    swallow: Option<crate::modes::Swallow>,
    settings: std::sync::Arc<crate::config::Settings>,
    raw: Vec<config::Chord>,
    kana: crate::input::InputText,
    segments: Vec<crate::composition::ConversionSegment>,
    focused: usize,
    preview: Option<crate::composition::LivePreview>,
    layout: Option<crate::composition::LivePreview>,
    pending_conversion: Option<crate::input::InputText>,
    enabled: bool,
}
impl Editor {
    fn take(c: &KakiumeContext) -> Self {
        Self {
            mode: c.mode.clone(),
            swallow: c.swallow.clone(),
            settings: c.settings.clone(),
            raw: c.raw.clone(),
            kana: c.kana.clone(),
            segments: c.segments.clone(),
            focused: c.focused_segment,
            preview: c.live_preview.clone(),
            layout: c.conversion_layout.clone(),
            pending_conversion: c.pending_conversion.clone(),
            enabled: c.ime_enabled,
        }
    }
    fn restore(self, c: &mut KakiumeContext) {
        c.mode = self.mode;
        c.swallow = self.swallow;
        c.settings = self.settings;
        c.raw = self.raw;
        c.kana = self.kana;
        c.segments = self.segments;
        c.focused_segment = self.focused;
        c.live_preview = self.preview;
        c.conversion_layout = self.layout;
        c.pending_conversion = self.pending_conversion;
        c.ime_enabled = self.enabled;
    }
}

struct EditorBackup {
    editor: Editor,
    keyboard: Keyboard,
}
impl EditorBackup {
    fn take(c: &KakiumeContext) -> Self {
        Self {
            editor: Editor::take(c),
            keyboard: c.keyboard.clone(),
        }
    }
    fn restore(self, c: &mut KakiumeContext) {
        self.editor.restore(c);
        c.keyboard = self.keyboard;
    }
}

impl KakiumeContext {
    fn binding_in(&self, s: &Stroke, context: Context) -> Option<Command> {
        self.settings
            .bindings
            .iter()
            .filter(|((chord, ctx), _)| *ctx == context && s.matches(chord))
            .max_by_key(|((chord, _), _)| (chord.groups.len(), chord.groups.clone()))
            .map(|(_, c)| *c)
    }
    fn binding(&self, s: &Stroke) -> Option<Command> {
        self.binding_in(s, self.context())
            .or_else(|| self.listed_binding(s))
    }
    // While a dictionary mode lists candidates for what is being typed, a key that types no
    // character and has no `input` binding moves through them as it does in the list
    // (`conversion`), ahead of `passthrough`.
    fn listed_binding(&self, s: &Stroke) -> Option<Command> {
        if self.context() != Context::Input
            || !self.table_composing()
            || crate::modes::key_char(s.main().event.codepoint, s.mask).is_some()
        {
            return None;
        }
        self.binding_in(s, Context::Conversion)
            .filter(|c| {
                matches!(c, Command::CandidateNext | Command::CandidatePrev | Command::Candidate(_))
            })
            .filter(|_| self.table_listing())
    }
    // The context a key held since `pressed` repeats in: moving through the candidates of a
    // typed reading opens their list, and the same hold goes on through it.
    fn repeat_context(&self, pressed: Context) -> Context {
        if pressed == Context::Input && self.table_converting() {
            Context::Conversion
        } else {
            pressed
        }
    }
    fn binding_uses_prefix(&self, key: u32) -> bool {
        let generic = base(key);
        let is_mod = modifier(key) != 0;
        let single = self.settings.bindings.keys().map(|(c, ctx)| (c, ctx));
        let strokes = self
            .settings
            .binding_sequences
            .keys()
            .flat_map(|(keys, ctx)| keys.iter().map(move |c| (c, ctx)));
        single.chain(strokes).any(|(c, ctx)| {
            // With Japanese input off only the assignments of that state can run, so only
            // they keep a key back.
            (self.ime_enabled || *ctx == Context::ImeOff)
                && c.groups.iter().enumerate().any(|(i, group)| {
                    (group.contains(&key) || (is_mod && group.contains(&generic)))
                        && (i + 1 < c.groups.len() || group.len() > 1)
                })
        })
    }
    fn modifier_candidate(&self, key: u32) -> bool {
        if modifier(key) == config::WIN {
            return self.binding_uses_prefix(key);
        }
        if modifier(key) != 0 {
            return true;
        }
        self.binding_uses_prefix(key)
    }
    // A key the application has not seen, whose own action waits for its release.
    fn holding_back(&self) -> bool {
        self.keyboard.pressed.iter().any(|p| {
            !p.delivered
                && !p.used
                && !p.claimed
                && !p.stopped
                && !p.fired
                && p.repeat.is_none()
                && modifier(p.event.codepoint) == 0
        })
    }
    fn held_bound_win(&self) -> bool {
        self.keyboard
            .pressed
            .iter()
            .any(|p| modifier(p.event.codepoint) == config::WIN && !p.passed)
    }
    fn held_passed_win(&self) -> bool {
        self.keyboard
            .pressed
            .iter()
            .any(|p| modifier(p.event.codepoint) == config::WIN && p.passed)
    }
    pub(super) fn wants(&self, event: &KakiumeKeyEvent) -> bool {
        if !valid(event.codepoint)
            || event.modifiers & !config::ALL_MODS != 0
            || !matches!(event.kind, TEXT | KEY_DOWN | KEY_UP)
        {
            return false;
        }
        if event.kind == TEXT {
            return event.modifiers == 0
                && (self.ime_enabled || self.swallows(char::from_u32(event.codepoint)));
        }
        self.capture(ForwardEvent {
            kind: event.kind,
            codepoint: event.codepoint,
            modifiers: event.modifiers,
            physical: 0,
            base: 0,
        })
    }
    // The stroke this press would make if it were pressed now.
    fn probe_stroke(&self, event: ForwardEvent) -> Stroke {
        let mut board = self.keyboard.clone();
        board.next_id += 1;
        board.pressed.push(Press {
            id: board.next_id,
            event,
            used: false,
            claimed: false,
            delivered: false,
            passed: false,
            repeat: None,
            stopped: false,
            fired: false,
            ignored: false,
        });
        board.stroke(board.pressed.len() - 1, event.modifiers, false)
    }
    // Input-context keys named by `passthrough`, with any modifiers, unless a
    // binding claims the stroke. Like the off state: no Lua hook runs.
    fn passthrough_stroke(&self, s: &Stroke) -> bool {
        let key = s.main().event.codepoint;
        self.context() == Context::Input
            && self.confirm.is_none()
            && self.settings.passthrough.contains(&key)
            && !self.modifier_candidate(key)
            && self.binding(s).is_none()
            && !self.sequence_takes(s)
    }
    // Modifiers captured by the hold policy that the application has not seen yet.
    fn held_modifiers(&self, s: &Stroke) -> Vec<Press> {
        s.keys[..s.keys.len() - 1]
            .iter()
            .filter(|p| modifier(p.event.codepoint) != 0)
            .filter_map(|p| self.keyboard.press(p.id))
            .filter(|p| !p.delivered)
            .cloned()
            .collect()
    }
    // Delivering the key itself would overtake these, so it is replayed behind them.
    fn passthrough_needs_replay(&self, s: &Stroke) -> bool {
        !self.keyboard.sequence.is_empty() || !self.held_modifiers(s).is_empty()
    }
    fn capture(&self, event: ForwardEvent) -> bool {
        if let Some(i) = self.keyboard.index(&event) {
            return !self.keyboard.pressed[i].passed;
        }
        if event.kind == KEY_UP {
            return false;
        }
        // The rest of an auto-committed reading is taken even with Japanese input off.
        if self.swallows(crate::modes::key_char(event.codepoint, event.modifiers)) {
            return true;
        }
        if self.ime_enabled && self.settings.ignore.contains(&event.codepoint) {
            return true;
        }
        // The answer to a question is never the application's.
        if self.confirm.is_some() && modifier(event.codepoint) == 0 {
            return true;
        }
        let prefix = self.modifier_candidate(event.codepoint);
        let stroke = self.probe_stroke(event);
        if self.sequence_takes(&stroke) {
            return true;
        }
        // Leave unbound Win keys (and modifiers pressed behind a passed Win key) alone:
        // Windows shell hotkeys (Win+V, Win+Shift+S, ...) consume the companion key
        // before WH_GETMESSAGE sees it, so replaying Win on release opens the Start menu.
        if modifier(event.codepoint) == config::WIN
            && !prefix
            && self.binding(&stroke).is_none()
        {
            return false;
        }
        if modifier(event.codepoint) != 0
            && stroke.mask & config::WIN != 0
            && self.held_passed_win()
            && !self.held_bound_win()
            && self.binding(&stroke).is_none()
        {
            return false;
        }
        if self.ime_enabled && !prefix {
            let unbound_win_shortcut = stroke.mask & config::WIN != 0 && !self.held_bound_win();
            // `modifiers_policy = "pass"`: the modifiers already went to the application, so an OS
            // shortcut with them (Ctrl+W) goes there as it is. Capturing it and replaying it later
            // loses the modifier in some hosts (fcitx5 on Wayland: a bare W is typed).
            if (!self.keyboard.hold_modifiers || unbound_win_shortcut)
                && self.binding(&stroke).is_none()
                && self.confirm.is_none()
                && !self.passthrough_needs_replay(&stroke)
                && stroke.mask & (config::CTRL | config::ALT | config::WIN) != 0
                && !crate::typing_symbol(event.codepoint, stroke.mask)
            {
                return false;
            }
            // A passthrough key reaches the application as it is, unless held
            // modifiers or a key sequence must be delivered in front of it.
            return !self.passthrough_stroke(&stroke) || self.passthrough_needs_replay(&stroke);
        }
        // Even a possible prefix is captured when it is now the main key of
        // a complete combination; pass/hold selects the prefix's delivery.
        if self.binding(&stroke).is_some() && (!prefix || stroke.keys.len() > 1 || stroke.mask != 0)
        {
            return true;
        }
        // A possible prefix typed while an OS modifier is held and no binding takes the
        // stroke (Alt+Enter where Enter is half of Enter>Space) goes to the host as it is.
        // Holding it back and replaying it behind the modifier loses the modifier in
        // some hosts (fcitx5 on Wayland), so only Enter would arrive.
        let shortcut = modifier(event.codepoint) == 0 && stroke.mask != 0;
        if prefix && self.keyboard.hold_modifiers && !shortcut {
            return true;
        }
        // With Japanese input off, a key typed before a held back one is delivered would
        // overtake it ("fo" typed quickly would arrive as "of"): it is queued behind.
        !self.ime_enabled && modifier(event.codepoint) == 0 && self.holding_back()
    }
    pub(super) fn handle(&mut self, event: &KakiumeKeyEvent) -> Output {
        self.handle_physical(ForwardEvent {
            kind: event.kind,
            codepoint: event.codepoint,
            modifiers: event.modifiers,
            physical: 0,
            base: 0,
        })
    }
    pub(super) fn handle_physical(&mut self, mut event: ForwardEvent) -> Output {
        if event.kind != KEY_UP {
            self.follow_settings();
        }
        if self.ime_enabled {
            self.settings.preload_async();
        }
        if event.kind == KEY_UP {
            if let Some(index) = self.keyboard.index(&event) {
                event.codepoint = self.keyboard.pressed[index].event.codepoint;
            }
        }
        let mut commit = String::new();
        if event.modifiers & !config::ALL_MODS != 0
            || !valid(event.codepoint)
            || !matches!(event.kind, TEXT | KEY_DOWN | KEY_UP)
        {
            let mut out = self.output(false, commit);
            out.status = 1;
            return out;
        }
        if event.kind == TEXT {
            self.mode_error = None;
            if event.modifiers == 0
                && char::from_u32(event.codepoint).is_some_and(|ch| self.swallow_char(ch))
            {
                return self.output(true, commit);
            }
            if event.modifiers != 0 || !self.ime_enabled {
                return self.output(false, commit);
            }
            let Some(ch) = char::from_u32(event.codepoint) else {
                let mut o = self.output(false, commit);
                o.status = 1;
                return o;
            };
            self.keyboard.next_id += 1;
            let press = Press {
                id: self.keyboard.next_id,
                event,
                used: false,
                claimed: false,
                delivered: false,
                passed: false,
                repeat: None,
                stopped: false,
                fired: false,
                ignored: false,
            };
            let s = Stroke {
                keys: vec![press],
                mask: 0,
                repeat: false,
                text: Some(ch),
            };
            self.dispatch(&s, None, &mut commit);
            self.sync_neural();
            return self.finish_output(true, commit);
        }
        if event.kind == KEY_DOWN {
            if let Some(index) = self.keyboard.index(&event) {
                let p = &self.keyboard.pressed[index];
                let captured = !p.passed;
                if captured && p.delivered {
                    let mut e = p.event;
                    e.kind = KEY_DOWN;
                    if p.repeat.is_some() && self.composing() {
                        e.kind = KEY_UP;
                        self.keyboard.pressed[index].delivered = false;
                    }
                    self.keyboard.forward.push_back(e);
                } else if captured {
                    self.repeat_key(index, event.modifiers, &mut commit);
                }
                self.sync_neural();
                return self.finish_output(captured, commit);
            }
            if modifier(event.codepoint) == 0 {
                self.mode_error = None;
                if self.swallow.is_some() {
                    let ch = crate::modes::key_char(event.codepoint, event.modifiers);
                    if ch.is_some_and(|ch| self.swallow_char(ch)) {
                        // Taken: neither this press nor its release does anything.
                        self.keyboard.next_id += 1;
                        self.keyboard.pressed.push(Press {
                            id: self.keyboard.next_id,
                            event,
                            used: true,
                            claimed: true,
                            delivered: false,
                            passed: false,
                            repeat: None,
                            stopped: true,
                            fired: false,
                            ignored: false,
                        });
                        return self.finish_output(true, commit);
                    }
                    self.swallow = None;
                }
            }
            let captured = self.capture(event);
            let ignore = self.ime_enabled && self.settings.ignore.contains(&event.codepoint);
            if !ignore {
                self.keyboard.restore_ignored();
            }
            self.keyboard.next_id += 1;
            self.keyboard.pressed.push(Press {
                id: self.keyboard.next_id,
                event,
                used: false,
                claimed: false,
                delivered: !captured,
                passed: !captured,
                repeat: None,
                stopped: false,
                fired: false,
                ignored: false,
            });
            if ignore {
                // Swallowed: invisible to every other stroke and without a release action.
                if let Some(p) = self.keyboard.pressed.last_mut() {
                    p.used = true;
                    p.claimed = true;
                    p.stopped = true;
                }
                return self.finish_output(captured, commit);
            }
            if self.ime_enabled {
                let index = self.keyboard.pressed.len() - 1;
                let stroke = self.keyboard.stroke(index, event.modifiers, false);
                if self.passthrough_stroke(&stroke) {
                    self.pass_through(&stroke);
                } else if captured && self.fires_on_press(index) {
                    self.fire_on_press(index, event.modifiers, &mut commit);
                }
            }
            return self.finish_output(captured, commit);
        }
        let Some(index) = self.keyboard.index(&event) else {
            return self.finish_output(false, commit);
        };
        let press = &self.keyboard.pressed[index];
        let captured = !press.passed;
        if !press.used && press.repeat.is_none() && !press.stopped && !press.fired {
            let passed = press.passed;
            let s = self.keyboard.stroke(index, event.modifiers, false);
            let binding = self.binding(&s);
            // Do not dispatch a passed key with no matching binding: it was already
            // delivered to the host (e.g. Win+V releasing Win before V, or Shift+Win+S
            // releasing Win before Shift), so dispatching it could emit stray text,
            // run Lua hooks, or flush an earlier held modifier.
            if !(passed && binding.is_none() && !self.in_sequence(&s)) {
                for p in &s.keys[..s.keys.len() - 1] {
                    if let Some(p) = self.keyboard.press_mut(p.id) {
                        p.used = true;
                    }
                }
                self.dispatch(&s, binding, &mut commit);
            } else {
                // The application has this key already: a key string ends here.
                self.break_off(&mut commit);
            }
        }
        // Replayed downs own their releases too: an original up must not
        // overtake the queued injected down in the host's message stream.
        if let Some(i) = self.keyboard.index(&event) {
            let p = self.keyboard.pressed.remove(i);
            if p.delivered && !p.passed {
                self.keyboard.forward.push_back(ForwardEvent {
                    kind: KEY_UP,
                    ..p.event
                });
            }
        }
        self.sync_neural();
        self.finish_output(captured, commit)
    }
    // `trigger = "press"`: a plain key does not need to wait for its release. Only
    // keys that can never be part of a combination qualify: no binding names them as
    // a modifier or one of several keys, and no earlier held key is still undecided
    // (it could be the other half of a chord: Space↓ E↓ Space↑ E↑ is two taps).
    fn fires_on_press(&self, index: usize) -> bool {
        let main = &self.keyboard.pressed[index];
        self.settings.trigger_on_press
            && modifier(main.event.codepoint) == 0
            && !self.modifier_candidate(main.event.codepoint)
            && !self.in_character_chord(main.event.codepoint)
            && !self.keyboard.pressed[..index].iter().any(|p| {
                modifier(p.event.codepoint) == 0
                    && !p.used
                    && !p.fired
                    && !p.passed
                    && !p.stopped
                    && p.repeat.is_none()
            })
    }
    // Keys of the `romaji` table's simultaneous-press rules (`A+B`, `Shift>B`).
    fn in_character_chord(&self, key: u32) -> bool {
        let strings = self.settings.romaji.keys();
        strings.chain(self.settings.romaji_sequences.keys()).flatten().any(|c| {
            c.groups.iter().enumerate().any(|(i, group)| {
                group.contains(&key) && (i + 1 < c.groups.len() || group.len() > 1)
            })
        })
    }
    fn fire_on_press(&mut self, index: usize, mods: u32, commit: &mut String) {
        let s = self.keyboard.stroke(index, mods, false);
        let binding = self.binding(&s);
        // A key held down repeats its command. Where the command cannot apply (Backspace
        // with nothing to delete) the key stays undecided, so that its OS repeats and its
        // release are delegated to the application as before.
        let repeating = binding.filter(|c| c.repeatable());
        if let Some(command) = repeating {
            let backup = EditorBackup::take(self);
            let applies = self.execute_command(command, &mut String::new());
            backup.restore(self);
            if !applies {
                return;
            }
        }
        for p in &s.keys[..s.keys.len() - 1] {
            if let Some(p) = self.keyboard.press_mut(p.id) {
                p.used = true;
            }
        }
        let context = self.context();
        self.dispatch(&s, binding, commit);
        let context = self.repeat_context(context);
        if let Some(p) = self.keyboard.press_mut(s.main().id) {
            p.fired = true;
            p.repeat = repeating.map(|command| (context, command));
        }
    }
    // Deliver a passthrough press at its key-down. A captured one is replayed
    // behind the held modifiers; its OS repeats and release then follow it.
    fn pass_through(&mut self, s: &Stroke) {
        // A key that starts over: what was typed of a key string is already done.
        self.keyboard.pending = None;
        self.flush_sequence();
        for press in self.held_modifiers(s) {
            self.forward_one(&press, false);
        }
        let main = s.main().clone();
        if !self.keyboard.press(main.id).is_some_and(|p| p.delivered) {
            self.forward_one(&main, false);
        }
        // The chord is complete: nothing is left for the release to decide.
        for p in &s.keys {
            if modifier(p.event.codepoint) == 0 && p.id != main.id {
                continue;
            }
            if let Some(p) = self.keyboard.press_mut(p.id) {
                p.used = true;
                p.claimed = true;
            }
        }
        if let Some(p) = self.keyboard.press_mut(main.id) {
            p.stopped = true;
        }
    }
    fn repeat_key(&mut self, index: usize, mods: u32, commit: &mut String) {
        let p = &self.keyboard.pressed[index];
        // A key that already ran when pressed repeats only a command it registered
        // then: after a cancel, the same hold must not start deleting.
        if p.used || p.stopped || (p.fired && p.repeat.is_none()) {
            return;
        }
        let s = self.keyboard.stroke(index, mods, true);
        let now = self.binding(&s);
        let binding = if let Some((ctx, command)) = p.repeat {
            if self.context() != ctx || now != Some(command) {
                self.keyboard.pressed[index].stopped = true;
                return;
            }
            command
        } else {
            let Some(command) = now.filter(|c| c.repeatable()) else {
                return;
            };
            self.keyboard.pressed[index].repeat = Some((self.context(), command));
            command
        };
        for p in &s.keys[..s.keys.len() - 1] {
            if let Some(p) = self.keyboard.press_mut(p.id) {
                p.used = true;
            }
        }
        // An exhausted command stops; never replay a held Backspace into the host.
        if !self.dispatch(&s, Some(binding), commit) {
            self.keyboard.pressed[index].stopped = true;
        }
        let repeat = self.keyboard.pressed[index]
            .repeat
            .map(|(context, command)| (self.repeat_context(context), command));
        self.keyboard.pressed[index].repeat = repeat;
    }
    // Captured, non-modifier keys still held other than `except`, including keys
    // pressed after it.
    fn held_chord_keys(&self, except: u64) -> impl Iterator<Item = &Press> {
        self.keyboard.pressed.iter().filter(move |p| {
            p.id != except
                && !p.passed
                && !p.stopped
                && !p.fired
                && p.repeat.is_none()
                && modifier(p.event.codepoint) == 0
        })
    }
    fn ignore_pressed(&mut self, except: u64) {
        let ids: Vec<u64> = self.held_chord_keys(except).map(|p| p.id).collect();
        for id in ids {
            if let Some(p) = self.keyboard.press_mut(id) {
                p.used = true;
                p.ignored = true;
            }
        }
    }
    // `press(key)`: the key is delivered as `default()` would, minus bindings and hooks.
    fn press_key(&mut self, key: u32, commit: &mut String) {
        self.keyboard.next_id += 1;
        let stroke = Stroke {
            keys: vec![Press {
                id: self.keyboard.next_id,
                event: ForwardEvent {
                    kind: KEY_DOWN,
                    codepoint: key,
                    modifiers: 0,
                    physical: 0,
                    base: 0,
                },
                used: false,
                claimed: false,
                delivered: false,
                passed: false,
                repeat: None,
                stopped: false,
                fired: false,
                ignored: false,
            }],
            mask: 0,
            repeat: false,
            text: None,
        };
        self.default_stroke(&stroke, commit);
    }
    fn snapshot(&self, s: &Stroke, binding: Option<Command>, executed: bool) -> Snapshot {
        let mut modifiers = Vec::new();
        let mut lr = Vec::new();
        for p in &s.keys[..s.keys.len() - 1] {
            let name = config::key_name(base(p.event.codepoint));
            if !modifiers.contains(&name) {
                modifiers.push(name);
            }
            lr.push(config::key_name(p.event.codepoint));
        }
        for (bit, name) in [
            (config::SHIFT, "Shift"),
            (config::CTRL, "Ctrl"),
            (config::ALT, "Alt"),
            (config::WIN, "Win"),
        ] {
            if s.mask & bit != 0 && !modifiers.iter().any(|n| n == name) {
                modifiers.push(name.into());
                lr.push(name.into());
            }
        }
        let pressed = self
            .held_chord_keys(s.main().id)
            .map(|p| config::key_name(p.event.codepoint))
            .collect();
        Snapshot {
            key: config::key_name(base(s.main().event.codepoint)),
            modifiers,
            modifiers_lr: lr,
            pressed,
            binding: binding.map(Command::name),
            executed,
            repeat: s.repeat,
            preedit: self.preedit(),
            mode: self.mode.as_ref().map(|mode| mode.name.clone()),
            raw: self.table_input().map_or_else(
                || config::Chord::tokens_to_string(&self.raw),
                |table| table.typed.clone(),
            ),
            pending: config::Chord::tokens_to_string(
                &crate::input::render_with_pending(&self.raw, false, &self.settings).1,
            ),
            context: self.context().name(),
            ime_enabled: self.ime_enabled,
        }
    }
    fn call_script(
        &mut self,
        runtime: &mut Runtime,
        name: &str,
        s: &Stroke,
        binding: Option<Command>,
        executed: bool,
        commit: &mut String,
    ) -> Result<(), String> {
        let operations = runtime.call(name, self.snapshot(s, binding, executed))?;
        for op in operations {
            // A mode typed with a held key ends at the first thing typed without it.
            if matches!(
                op,
                Operation::Default(_)
                    | Operation::Romaji(_)
                    | Operation::Insert(_)
                    | Operation::Press(_)
            ) && modifier(s.main().event.codepoint) == 0
            {
                self.end_held_mode(commit);
            }
            match op {
                Operation::Default(None) => self.default_stroke(s, commit),
                Operation::Default(Some(script)) => self.scripted_stroke(s, script, commit),
                Operation::DefaultInMode(name) => self.mode_stroke(&name, s, commit),
                Operation::Romaji(text) if self.table_active() => {
                    for ch in text.chars() {
                        if self.table_active() && self.table_type(ch, commit) {
                            continue;
                        }
                        if !self.swallow_char(ch) {
                            commit.push(ch);
                        }
                    }
                }
                Operation::Romaji(text) => {
                    if self.in_conversion() {
                        commit.push_str(&self.finish());
                    }
                    self.raw.extend(config::Chord::tokens_from_str(&text));
                    self.reconcile_pending_sequence();
                }
                Operation::Insert(output) => self.append_output(&output, commit),
                Operation::Command(command) => {
                    self.execute_command(command, commit);
                }
                Operation::IgnorePressed => self.ignore_pressed(s.main().id),
                Operation::Press(key) => self.press_key(key, commit),
            }
        }
        Ok(())
    }
    fn dispatch_stroke(
        &mut self,
        s: &Stroke,
        binding: Option<Command>,
        commit: &mut String,
    ) -> bool {
        // A question waits: this key answers it and does nothing else.
        let key = s.main().event.codepoint;
        if self.confirm.is_some() && modifier(key) == 0 {
            self.answer_confirmation(key);
            self.keyboard.mark_claimed(s);
            return true;
        }
        // Off-state input uses its binding table and host delivery only. This
        // also covers the entire activation stroke: no Lua hooks run on it.
        if !self.ime_enabled {
            if binding.is_some()
                && !matches!(binding, Some(Command::ImeOff))
            {
                self.flush_sequence();
            }
            let executed = binding.is_some_and(|c| self.execute_command(c, commit));
            if !executed {
                self.default_stroke(s, commit);
            }
            self.keyboard.mark_claimed(s);
            last_error("");
            return executed;
        }
        let backup = EditorBackup::take(self);
        let checkpoint = commit.len();
        let mut runtime = self.key_runtime.take().expect("non-reentrant key dispatch");
        let run = (|| -> Result<bool, String> {
            runtime.begin()?;
            if binding.is_some()
                && !matches!(binding, Some(Command::ImeOff))
            {
                self.flush_sequence();
            }
            self.call_script(&mut runtime, "before_bindings", s, binding, false, commit)?;
            let executed = binding.is_some_and(|c| self.execute_command(c, commit));
            self.call_script(&mut runtime, "after_bindings", s, binding, executed, commit)?;
            if !executed {
                if binding.is_some() {
                    if !s.repeat || !s.main().claimed {
                        if modifier(key) == 0 {
                            self.end_held_mode(commit);
                        }
                        self.default_stroke(s, commit);
                    }
                } else {
                    self.call_script(&mut runtime, "keyevent", s, binding, false, commit)?;
                }
            }
            Ok(executed)
        })();
        self.key_runtime = Some(runtime);
        let success = match run {
            Ok(applied) => {
                last_error("");
                applied
            }
            Err(error) => {
                backup.restore(self);
                commit.truncate(checkpoint);
                last_error(&error);
                // Beside the caret until the next key, like why a mode could not be entered.
                self.mode_error = self
                    .key_runtime
                    .as_mut()
                    .and_then(Runtime::take_problem)
                    .and_then(|problem| CString::new(problem.replace('\0', "")).ok());
                false
            }
        };
        self.keyboard.mark_claimed(s);
        success
    }
    pub(super) fn append_output(&mut self, output: &KeyOutput, commit: &mut String) {
        // Inserted text is not a reading: a table mode writes it as it is.
        if self.table_active() {
            if self.table_composing() {
                commit.push_str(&self.finish());
            }
            let KeyOutput::Text(text) = output;
            commit.push_str(&text.text);
            return;
        }
        if self.in_conversion() {
            commit.push_str(&self.finish());
        }
        self.flush_sequence();
        self.kana
            .extend(crate::input::render_input(&self.raw, true, &self.settings));
        self.raw.clear();
        self.kana.push_key_output(output);
    }
    // Moves the completed part of the romaji buffer into the input, written in
    // `script` (typed runs only); the incomplete tail stays in the buffer.
    fn flush_typed(&mut self, script: Option<Script>) {
        let (mut rendered, pending) =
            crate::input::render_with_pending(&self.raw, false, &self.settings);
        for tok in &pending {
            if tok.to_romaji_char().is_some() {
                rendered.pop();
            }
        }
        if rendered.is_empty() {
            return;
        }
        if let Some(script) = script {
            for run in &mut rendered.0 {
                if run.romaji.is_some() && !run.fixed {
                    run.text = crate::composition::in_script(&run.text, script.kind);
                    if !matches!(script.kind, ScriptKind::Alphabet | ScriptKind::HalfAlphabet) {
                        // Kana stay in the chosen script: fixed text that never
                        // becomes kanji, but may still share a clause with its
                        // neighbours ("食べ" + "ない").
                        run.fixed = true;
                        run.split = false;
                        run.merge = true;
                    }
                }
            }
        }
        self.kana.extend(rendered);
        self.raw = pending;
    }
    // `default {script = ...}`: text typed with this key comes out in the script.
    // Kana scripts convert what the romaji table produces (fixed, so they are
    // never converted to kanji); the alphabet scripts
    // write the letter itself (upper case with Shift unless `capital` says).
    fn scripted_stroke(&mut self, s: &Stroke, script: Script, commit: &mut String) {
        if self.table_active() {
            self.default_stroke(s, commit);
            return;
        }
        // Text typed before this key keeps its own script.
        self.flush_typed(None);
        // Other held keys of the stroke (the script's own modifier) write nothing.
        let letter = char::from_u32(s.main().event.codepoint)
            .filter(|ch| ch.is_ascii_alphanumeric())
            .filter(|_| {
                s.mask & (config::CTRL | config::ALT | config::WIN) == 0
                    && self.ime_enabled
                    && !self.keyboard.press(s.main().id).is_some_and(|p| p.claimed)
            });
        match (script.kind, letter) {
            (ScriptKind::Alphabet | ScriptKind::HalfAlphabet, Some(letter)) => {
                if self.in_conversion() {
                    commit.push_str(&self.finish());
                }
                let upper = script.capital.unwrap_or(s.mask & config::SHIFT != 0);
                let letter = if upper {
                    letter.to_ascii_uppercase()
                } else {
                    letter.to_ascii_lowercase()
                };
                let text = if script.kind == ScriptKind::Alphabet {
                    crate::composition::fullwidth(letter)
                } else {
                    letter
                };
                self.kana.append(crate::input::InputRun {
                    text: text.to_string(),
                    fixed: false,
                    split: true,
                    merge: true,
                    reading: None,
                    alternatives: Vec::new(),
                    romaji: Some(letter.to_ascii_lowercase().to_string()),
                    closed: false,
                });
                if let Some(p) = self.keyboard.press_mut(s.main().id) {
                    p.claimed = true;
                }
                self.keyboard.mark_claimed(s);
            }
            _ => {
                for p in &s.keys {
                    if p.id != s.main().id {
                        if let Some(p) = self.keyboard.press_mut(p.id) {
                            p.claimed = true;
                        }
                    }
                }
                self.default_stroke(s, commit);
                self.flush_typed(Some(script));
            }
        }
    }
    // A key typed with Shift, read by the `shiftMode` of the table (docs/romaji.md): as the key
    // without Shift (`3` for the key that types `#`), with Shift counted or dropped.
    fn shifted(&self, s: &Stroke) -> Shifted {
        let Some(mode) = self.settings.shift_mode else {
            return Shifted::Same;
        };
        let main = s.main().event;
        if !self.ime_enabled
            || s.text.is_some()
            || s.repeat
            || s.mask != config::SHIFT
            || modifier(main.codepoint) != 0
            || main.codepoint == u32::from(b' ')
        {
            return Shifted::Same;
        }
        let base = if main.base != 0 { main.base } else { main.codepoint };
        // Keys that type nothing (Enter, arrows) are not the business of the table.
        if char::from_u32(base).is_none_or(char::is_control) && base != config::YEN_KEY {
            return Shifted::Same;
        }
        let mut based = s.clone();
        if let Some(press) = based.keys.last_mut() {
            press.event.codepoint = base;
        }
        match mode {
            ShiftMode::Ignore => {
                based.keys.retain(|press| modifier(press.event.codepoint) == 0);
                based.mask = 0;
                Shifted::As(based)
            }
            ShiftMode::Fallback => Shifted::As(based),
            ShiftMode::Strict => {
                if self.matching_chord(&based).is_some()
                    || self
                        .settings
                        .romaji
                        .keys()
                        .flatten()
                        .any(|chord| based.matches(chord))
                {
                    Shifted::As(based)
                } else {
                    Shifted::Swallow
                }
            }
        }
    }
    fn matching_chord(&self, s: &Stroke) -> Option<config::Chord> {
        self.settings
            .romaji
            .keys()
            .flatten()
            .filter(|c| !c.is_single() && s.matches(c))
            .max_by_key(|c| (c.groups.len(), c.groups.clone()))
            .cloned()
    }
    fn pending_non_printable_suffix(&self) -> Option<usize> {
        let pending = crate::input::render_with_pending(&self.raw, false, &self.settings).1;
        let offset = pending.iter().position(|c| c.as_char().is_none())?;
        Some(self.raw.len() - pending.len() + offset)
    }
    fn will_break_sequence(&self, next: &config::Chord) -> bool {
        let Some(start) = self.pending_non_printable_suffix() else {
            return false;
        };
        let mut candidate = self.raw[start..].to_vec();
        candidate.push(next.clone());
        !self.settings.has_prefix(&candidate)
    }
    pub(super) fn reconcile_pending_sequence(&mut self) {
        if self.keyboard.sequence.is_empty() {
            return;
        }
        if let Some(start) = self.pending_non_printable_suffix() {
            if !self.settings.has_prefix(&self.raw[start..]) {
                self.flush_sequence();
            }
        } else {
            self.keyboard.sequence.clear();
        }
    }
    // `default {mode = "名前"}`: this key is typed in the mode.
    fn mode_stroke(&mut self, name: &str, s: &Stroke, commit: &mut String) {
        if !self.mode_is(name) {
            self.end_held_mode(commit);
            if self.enter_mode(name, false, commit) {
                if let Some(mode) = &mut self.mode {
                    mode.held = true;
                }
            }
        }
        // As with `default {script = ...}`: the keys held for it write nothing.
        for p in &s.keys[..s.keys.len() - 1] {
            if let Some(p) = self.keyboard.press_mut(p.id) {
                p.claimed = true;
            }
        }
        self.default_stroke(s, commit);
    }
    // A key in a table mode: the character it types joins the reading, without the
    // romaji table, its shiftMode or symbols.tsv.
    fn table_stroke(&mut self, s: &Stroke, commit: &mut String) {
        let main = s.main().event;
        self.flush_sequence();
        let shortcut = s.mask & (config::CTRL | config::ALT | config::WIN) != 0
            && !crate::typing_symbol(main.codepoint, s.mask);
        if shortcut || char::from_u32(main.codepoint).is_none() || modifier(main.codepoint) != 0 {
            self.forward_stroke(s);
            return;
        }
        for p in &s.keys {
            if modifier(p.event.codepoint) != 0
                || self
                    .keyboard
                    .press(p.id)
                    .is_some_and(|p| p.claimed || p.delivered)
            {
                continue;
            }
            if let Some(press) = self.keyboard.press_mut(p.id) {
                press.claimed = true;
            }
            let ch = s.text.or_else(|| {
                crate::modes::key_char(p.event.codepoint, p.event.modifiers | s.mask)
            });
            match ch {
                Some(ch) if self.table_active() => {
                    if !self.table_type(ch, commit) {
                        // Taking the choice in the list ended a one-commit mode: the key is
                        // then typed as without a mode (direct input if it was off before).
                        if self.ime_enabled {
                            self.emit_key(p.event.codepoint, p.event.modifiers, commit);
                        } else {
                            commit.push(ch);
                        }
                    }
                }
                // A one-commit mode ended with an earlier key of this stroke.
                Some(_) if self.ime_enabled => {
                    self.emit_key(p.event.codepoint, p.event.modifiers, commit);
                }
                _ => self.forward_one(p, p.id == s.main().id && !s.repeat),
            }
        }
        self.keyboard.mark_claimed(s);
    }
    // Keys already pressed when a reading was committed automatically, and not yet
    // acted on, can be the start of its rest.
    pub(crate) fn swallow_held(&mut self) {
        let held: Vec<(u64, u32, u32)> = self
            .keyboard
            .pressed
            .iter()
            .filter(|p| {
                !p.used
                    && !p.claimed
                    && !p.passed
                    && !p.stopped
                    && !p.fired
                    && p.repeat.is_none()
                    && modifier(p.event.codepoint) == 0
            })
            .map(|p| (p.id, p.event.codepoint, p.event.modifiers))
            .collect();
        for (id, key, mods) in held {
            if !crate::modes::key_char(key, mods).is_some_and(|ch| self.swallow_char(ch)) {
                break;
            }
            if let Some(p) = self.keyboard.press_mut(id) {
                p.used = true;
                p.claimed = true;
                p.stopped = true;
            }
        }
    }
    fn default_stroke(&mut self, s: &Stroke, commit: &mut String) {
        if self.keyboard.press(s.main().id).is_some_and(|p| p.claimed) {
            return;
        }
        if self.ime_enabled && self.table_active() {
            self.table_stroke(s, commit);
            return;
        }
        let adjusted;
        let s = match self.shifted(s) {
            Shifted::Same => s,
            Shifted::Swallow => {
                self.keyboard.mark_claimed(s);
                return;
            }
            Shifted::As(stroke) => {
                adjusted = stroke;
                &adjusted
            }
        };
        let mut fallback_plain = None;
        if s.text.is_none() && self.ime_enabled {
            if let Some(chord) = self.matching_chord(s) {
                if self.will_break_sequence(&chord) {
                    self.flush_sequence();
                }
                if !self.extends_raw(&chord) {
                    if self.in_conversion() {
                        commit.push_str(&self.finish());
                        if !self.ime_enabled {
                            self.forward_stroke(s);
                            return;
                        }
                    }
                    self.kana
                        .extend(crate::input::render_input(&self.raw, true, &self.settings));
                    self.raw.clear();
                }
                if let Some(rule) = self.settings.romaji.get(std::slice::from_ref(&chord)) {
                    let has_longer = self
                        .settings
                        .romaji
                        .keys()
                        .any(|r| r.len() > 1 && r.starts_with(std::slice::from_ref(&chord)));
                    if self.raw.is_empty() && !has_longer {
                        match rule {
                            crate::config::RomajiRule::Text(t) => {
                                self.append_output(&crate::config::KeyOutput::Text(t.clone()), commit);
                                self.keyboard.mark_claimed(s);
                                return;
                            }
                            crate::config::RomajiRule::Output(t) => {
                                self.append_output(
                                    &crate::config::KeyOutput::Text(t.clone().into()),
                                    commit,
                                );
                                self.keyboard.mark_claimed(s);
                                return;
                            }
                            // Keeps no input (`apply_romaji`).
                            crate::config::RomajiRule::Confirmed { confirmed, output, .. } => {
                                let after = output.clone().into();
                                self.append_output(&crate::config::KeyOutput::Text(confirmed.clone()), commit);
                                self.append_output(&crate::config::KeyOutput::Text(after), commit);
                                self.keyboard.mark_claimed(s);
                                return;
                            }
                            _ => {}
                        }
                    }
                }
                if self.in_conversion() {
                    commit.push_str(&self.finish());
                }
                self.raw.push(chord);
                self.reconcile_pending_sequence();
                self.keyboard.mark_claimed(s);
                return;
            }
            if self.settings.shift_mode == Some(ShiftMode::Fallback)
                && s.mask == config::SHIFT
                && s.keys.len() == 2
                && modifier(s.main().event.codepoint) == 0
            {
                fallback_plain = Some(s.main().event);
            }
        }
        if self.ime_enabled
            && !s.repeat
            && (fallback_plain.is_some() || (s.keys.len() == 1 && s.mask == 0))
        {
            let event = fallback_plain.unwrap_or(s.main().event);
            let code = config::Chord::norm_key(event.codepoint);
            let tok = config::Chord::single(code);
            if self.will_break_sequence(&tok) {
                self.flush_sequence();
            }
            if char::from_u32(code).is_some_and(|c| !c.is_control()) {
                self.emit_key(code, event.modifiers, commit);
                self.keyboard.mark_claimed(s);
                return;
            }
            let pending = crate::input::render_with_pending(&self.raw, false, &self.settings).1;
            if s.text.is_none() && self.settings.accepts_token(&pending, &tok) {
                if self.in_conversion() {
                    commit.push_str(&self.finish());
                }
                self.raw.push(tok);
                self.keyboard.sequence.push(s.main().clone());
                self.reconcile_pending_sequence();
                self.keyboard.mark_claimed(s);
                return;
            }
            self.flush_sequence();
            self.forward_stroke(s);
            return;
        }
        self.flush_sequence();
        let shortcut = s.mask & (config::CTRL | config::ALT | config::WIN) != 0
            && !crate::typing_symbol(s.main().event.codepoint, s.mask);
        let native_main = char::from_u32(s.main().event.codepoint).is_none();
        if !self.ime_enabled || shortcut || native_main || modifier(s.main().event.codepoint) != 0 {
            self.forward_stroke(s);
            return;
        }
        for p in &s.keys {
            if modifier(p.event.codepoint) != 0 {
                continue;
            }
            let seen = self
                .keyboard
                .press(p.id)
                .is_some_and(|p| p.claimed || p.delivered);
            if seen {
                continue;
            }
            let key = p.event.codepoint;
            if valid(key) && char::from_u32(key).is_some_and(|c| !c.is_control()) {
                self.emit_key(key, p.event.modifiers, commit);
                if let Some(p) = self.keyboard.press_mut(p.id) {
                    p.claimed = true;
                }
            } else {
                // No applicable editing command: restore the real host key.
                self.forward_one(p, p.id == s.main().id && !s.repeat);
            }
        }
        self.keyboard.mark_claimed(s);
    }
    fn extends_raw(&self, next: &config::Chord) -> bool {
        let first = self
            .raw
            .len()
            .saturating_sub(self.settings.max_key_len.saturating_sub(1));
        (first..self.raw.len()).any(|start| {
            let mut prefix = self.raw[start..].to_vec();
            prefix.push(next.clone());
            self.settings.has_prefix(&prefix)
        })
    }
    pub(super) fn discard_pending_sequence(&mut self) {
        if let Some(start) = self.pending_non_printable_suffix() {
            let tail = self.raw.split_off(start);
            self.raw.extend(tail.into_iter().filter(|c| c.as_char().is_some()));
        }
        self.keyboard.discard_sequence();
    }
    pub(super) fn flush_sequence(&mut self) {
        if let Some(start) = self.pending_non_printable_suffix() {
            let tail = self.raw.split_off(start);
            self.raw.extend(tail.into_iter().filter(|c| c.as_char().is_some()));
        }
        for press in std::mem::take(&mut self.keyboard.sequence) {
            self.forward_one(&press, true);
        }
    }
    fn forward_one(&mut self, p: &Press, released: bool) {
        let delivered = self
            .keyboard
            .press(p.id)
            .map_or(p.delivered, |p| p.delivered);
        if !delivered {
            self.keyboard.forward.push_back(ForwardEvent {
                kind: KEY_DOWN,
                ..p.event
            });
            if let Some(p) = self.keyboard.press_mut(p.id) {
                p.delivered = true;
            }
            if released {
                self.keyboard.forward.push_back(ForwardEvent {
                    kind: KEY_UP,
                    ..p.event
                });
                if let Some(p) = self.keyboard.press_mut(p.id) {
                    p.delivered = false;
                }
            }
        }
    }
    fn forward_stroke(&mut self, s: &Stroke) {
        for p in &s.keys {
            // Ordinary keys already used by a custom stroke must not reappear.
            if modifier(p.event.codepoint) == 0
                && self.keyboard.press(p.id).is_some_and(|p| p.claimed)
            {
                continue;
            }
            self.forward_one(p, p.id == s.main().id && !s.repeat);
        }
        self.keyboard.mark_claimed(s);
    }
}
