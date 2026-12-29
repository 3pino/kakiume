//! Assignments and `romaji` rules of several strokes (`GG`, `Ctrl>KCtrl>S`, `Space>FS`).
//!
//! Until such a key string is complete its strokes are done as usual, so what is typed shows
//! as always. The editor from before them is kept, and a completed string goes back there
//! and runs. A stroke that would reach the application cannot be taken back: it is held,
//! and done when the string breaks off. Nothing here depends on time.

use super::*;
use crate::config::RomajiRule;

/// A key string that has been started.
#[derive(Clone)]
pub(super) struct Pending {
    context: Context,
    /// The strokes so far.
    strokes: Vec<Stroke>,
    /// The last of them, from the first one that could not be done at once.
    held: Vec<Stroke>,
    /// The editor before the first stroke that was done, with the keys `romaji` held then.
    undo: Option<(Editor, Vec<Press>)>,
}

enum Action {
    Command(Command),
    Write(RomajiRule),
}

enum Found {
    Complete(Action),
    Begun,
    Nothing,
}

// The most exact keys first, as with a single combination (`LShift` before `Shift`).
fn exactness(keys: &[Chord]) -> Vec<(usize, Vec<Vec<u32>>)> {
    keys.iter()
        .map(|c| (c.groups.len(), c.groups.clone()))
        .collect()
}

impl KakiumeContext {
    fn find(&self, strokes: &[Stroke], context: Context) -> Found {
        let begins = |keys: &[Chord]| {
            keys.len() >= strokes.len() && strokes.iter().zip(keys).all(|(s, c)| s.matches(c))
        };
        let bindings: Vec<(&Vec<Chord>, Command)> = self
            .settings
            .binding_sequences
            .iter()
            .filter(|((keys, ctx), _)| *ctx == context && begins(keys))
            .map(|((keys, _), command)| (keys, *command))
            .collect();
        let writes = context == Context::Input && !self.table_active();
        let rules: Vec<(&Vec<Chord>, &RomajiRule)> = self
            .settings
            .romaji_sequences
            .iter()
            .filter(|(keys, _)| writes && begins(keys))
            .collect();
        if let Some((_, command)) = bindings
            .iter()
            .filter(|(keys, _)| keys.len() == strokes.len())
            .max_by_key(|(keys, _)| exactness(keys))
        {
            return Found::Complete(Action::Command(*command));
        }
        if let Some((_, rule)) = rules
            .iter()
            .filter(|(keys, _)| keys.len() == strokes.len())
            .max_by_key(|(keys, _)| exactness(keys))
        {
            return Found::Complete(Action::Write((*rule).clone()));
        }
        if bindings.is_empty() && rules.is_empty() {
            Found::Nothing
        } else {
            Found::Begun
        }
    }

    /// Whether the input method has to take this stroke for the sake of a key string. While
    /// strokes are held every key is taken: none may overtake them. A modifier on its own
    /// is taken or passed as without key strings.
    pub(super) fn sequence_takes(&self, s: &Stroke) -> bool {
        let held = self.keyboard.pending.as_ref();
        held.is_some_and(|p| !p.held.is_empty())
            || (modifier(s.main().event.codepoint) == 0 && self.in_sequence(s))
    }

    /// Whether this stroke may be part of a key string.
    pub(super) fn in_sequence(&self, s: &Stroke) -> bool {
        // The next stroke of the string that was started, or the first one of another.
        let next = self.keyboard.pending.as_ref().map_or(0, |p| p.strokes.len());
        let takes = |keys: &[Chord]| {
            [0, next]
                .iter()
                .any(|i| keys.get(*i).is_some_and(|c| s.matches(c)))
        };
        self.settings
            .binding_sequences
            .keys()
            .any(|(keys, ctx)| (*ctx == Context::ImeOff) != self.ime_enabled && takes(keys))
            || (self.ime_enabled
                && self.settings.romaji_sequences.keys().any(|keys| takes(keys)))
    }

    pub(super) fn dispatch(
        &mut self,
        s: &Stroke,
        binding: Option<Command>,
        commit: &mut String,
    ) -> bool {
        // Nothing to follow: typing costs what it did.
        if self.keyboard.pending.is_none()
            && self.settings.binding_sequences.is_empty()
            && self.settings.romaji_sequences.is_empty()
        {
            return self.dispatch_stroke(s, binding, commit);
        }
        // A held key repeating, or the answer to a question, is no part of a string.
        if s.repeat || (self.confirm.is_some() && modifier(s.main().event.codepoint) == 0) {
            self.break_off(commit);
            return self.dispatch_stroke(s, binding, commit);
        }
        let started = self.keyboard.pending.is_some();
        // A key with an assignment of its own runs it on every press: with `G`, `GG` never does.
        if !started && binding.is_some() {
            return self.dispatch_stroke(s, binding, commit);
        }
        let (context, mut strokes) = match &self.keyboard.pending {
            Some(pending) => (pending.context, pending.strokes.clone()),
            None => (self.context(), Vec::new()),
        };
        strokes.push(s.clone());
        match self.find(&strokes, context) {
            Found::Complete(action) => self.complete(s, action, commit),
            Found::Begun => self.go_on(s, context, commit),
            Found::Nothing if started => {
                // What was typed is done as it is, and this key starts over.
                self.break_off(commit);
                let binding = self.binding(s);
                self.dispatch(s, binding, commit)
            }
            Found::Nothing => self.dispatch_stroke(s, binding, commit),
        }
    }

    // One more stroke of a string that is not complete yet.
    fn go_on(&mut self, s: &Stroke, context: Context, commit: &mut String) -> bool {
        let mut pending = self.keyboard.pending.take().unwrap_or_else(|| {
            Box::new(Pending {
                context,
                strokes: Vec::new(),
                held: Vec::new(),
                undo: None,
            })
        });
        pending.strokes.push(s.clone());
        // With Japanese input off a key goes to the application, and a key with an
        // assignment of its own cannot be done as a plain one: both wait.
        if pending.held.is_empty() && self.ime_enabled && self.binding(s).is_none() {
            let before = (Editor::take(self), self.keyboard.sequence.clone());
            let backup = EditorBackup::take(self);
            let (written, sent) = (commit.len(), self.keyboard.forward.len());
            let done = self.dispatch_stroke(s, None, commit);
            if commit.len() == written && self.keyboard.forward.len() == sent {
                pending.undo.get_or_insert(before);
                self.keyboard.pending = Some(pending);
                return done;
            }
            backup.restore(self);
            commit.truncate(written);
        }
        pending.held.push(s.clone());
        self.keyboard.mark_claimed(s);
        self.keyboard.pending = Some(pending);
        true
    }

    fn complete(&mut self, s: &Stroke, action: Action, commit: &mut String) -> bool {
        let pending = self.keyboard.pending.take();
        let backup = EditorBackup::take(self);
        let written = commit.len();
        if let Some((editor, sequence)) = pending.as_ref().and_then(|p| p.undo.clone()) {
            editor.restore(self);
            self.keyboard.sequence = sequence;
        }
        let done = match action {
            Action::Command(command) => self.dispatch_stroke(s, Some(command), commit),
            Action::Write(rule) => self.write_rule(rule, commit),
        };
        if !done {
            // The command does not apply here: the keys are only keys.
            backup.restore(self);
            commit.truncate(written);
            self.keyboard.pending = pending;
            self.break_off(commit);
            let binding = self.binding(s);
            return self.dispatch_stroke(s, binding, commit);
        }
        // Holding the last key on does not repeat anything.
        if let Some(press) = self.keyboard.press_mut(s.main().id) {
            press.stopped = true;
        }
        self.keyboard.mark_claimed(s);
        true
    }

    fn write_rule(&mut self, rule: RomajiRule, commit: &mut String) -> bool {
        let (text, after) = match rule {
            RomajiRule::Text(text) => (text, String::new()),
            RomajiRule::Output(text) => (text.into(), String::new()),
            // A key string keeps no input (`apply_romaji`).
            RomajiRule::Confirmed {
                confirmed, output, ..
            } => (confirmed, output),
            _ => return false,
        };
        self.append_output(&KeyOutput::Text(text), commit);
        if !after.is_empty() {
            self.append_output(&KeyOutput::Text(after.into()), commit);
        }
        true
    }

    /// Does the held strokes of a string that goes no further, as they would have been done.
    pub(super) fn break_off(&mut self, commit: &mut String) {
        let Some(pending) = self.keyboard.pending.take() else {
            return;
        };
        for stroke in pending.held {
            self.do_held(stroke, commit);
        }
    }

    fn do_held(&mut self, mut stroke: Stroke, commit: &mut String) {
        let mut released = Vec::new();
        for key in &mut stroke.keys {
            key.claimed = false;
            match self.keyboard.press_mut(key.id) {
                Some(press) => {
                    press.claimed = false;
                    press.stopped = false;
                }
                // Up again: the application gets the whole of it now.
                None => {
                    key.delivered = false;
                    key.passed = false;
                    released.push(key.event);
                }
            }
        }
        let sent = self.keyboard.forward.len();
        let binding = self.binding(&stroke);
        self.dispatch_stroke(&stroke, binding, commit);
        for event in released.iter().rev() {
            let downs = |kind: u32| {
                self.keyboard
                    .forward
                    .iter()
                    .skip(sent)
                    .filter(|e| {
                        e.kind == kind
                            && e.physical == event.physical
                            && e.codepoint == event.codepoint
                    })
                    .count()
            };
            if downs(KEY_DOWN) > downs(KEY_UP) {
                self.keyboard.forward.push_back(ForwardEvent {
                    kind: KEY_UP,
                    ..*event
                });
            }
        }
    }
}
