//! Attributed input and romaji rendering; independent of the conversion backend.
use crate::config::{Chord, KeyOutput, RomajiRule, Settings, TextOutput};

// Keep provenance, not just the rendered string: identical surfaces can have
// different conversion policies, and fixed spans must survive cancellation.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(crate) struct InputText(pub(crate) Vec<InputRun>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InputRun {
    pub(crate) text: String,
    pub(crate) fixed: bool,
    /// Clause boundaries may fall inside this run.
    pub(crate) split: bool,
    /// This run may share a clause with its neighbours.
    pub(crate) merge: bool,
    pub(crate) reading: Option<String>,
    pub(crate) alternatives: Vec<String>,
    /// The romaji keystrokes this text was rendered from; `None` for text
    /// from `insert` and fixed output. Only typed text converts to alphabet.
    pub(crate) romaji: Option<String>,
    /// The keys of this run wrote confirmed text as well, so they cannot be cut again. Text typed
    /// next is a run of its own, which keeps its own keys usable.
    pub(crate) closed: bool,
}

impl InputText {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
    pub(crate) fn text(&self) -> String {
        self.0.iter().map(|run| run.text.as_str()).collect()
    }
    // Only reuse a displayed prefix when its input provenance is unchanged.
    pub(crate) fn suffix_after(&self, prefix: &Self) -> Option<String> {
        if prefix.0.len() > self.0.len() {
            return None;
        }
        let mut suffix = String::new();
        for (index, old) in prefix.0.iter().enumerate() {
            let new = &self.0[index];
            if index + 1 == prefix.0.len()
                && !old.fixed
                && old.split == new.split
                && old.merge == new.merge
                && old.alternatives.is_empty()
                && !new.fixed
                && new.alternatives.is_empty()
                && old.reading == new.reading
            {
                suffix.push_str(new.text.strip_prefix(&old.text)?);
            } else if old != new {
                return None;
            }
        }
        suffix.extend(self.0[prefix.0.len()..].iter().map(|run| run.text.as_str()));
        Some(suffix)
    }

    pub(crate) fn append(&mut self, run: InputRun) {
        if run.text.is_empty() {
            return;
        }
        // A typed ゛ or ゜ joins the kana before it (か ゛ → が), as on a kana keyboard.
        if let Some(mark) = sound_mark(&run) {
            if let Some(last) = self.0.last_mut().filter(|last| !last.fixed && last.alternatives.is_empty()) {
                if let Some(joined) = last.text.chars().last().and_then(|ch| with_mark(ch, mark)) {
                    last.text.pop();
                    last.text.push(joined);
                    last.reading = None;
                    match (&mut last.romaji, &run.romaji) {
                        (Some(keys), Some(more)) => keys.push_str(more),
                        (keys, _) => *keys = None,
                    }
                    return;
                }
            }
        }
        if !run.fixed && run.alternatives.is_empty() {
            // Typed and inserted text stay separate runs: only typed text has romaji.
            if let Some(last) = self.0.last_mut().filter(|last| {
                !last.fixed
                    && last.split
                    && last.merge
                    && run.split
                    && run.merge
                    && last.alternatives.is_empty()
                    && last.romaji.is_some() == run.romaji.is_some()
                    && !last.closed
                    && !run.closed
            }) {
                last.text.push_str(&run.text);
                if let (Some(last), Some(romaji)) = (&mut last.romaji, &run.romaji) {
                    last.push_str(romaji);
                }
                return;
            }
        }
        self.0.push(run);
    }
    pub(crate) fn push_str(&mut self, text: &str) {
        self.push_typed(text, None);
    }
    fn push_typed(&mut self, text: &str, romaji: Option<&str>) {
        self.append(InputRun {
            text: text.to_owned(),
            fixed: false,
            split: true,
            merge: true,
            reading: None,
            alternatives: Vec::new(),
            romaji: romaji.map(str::to_owned),
            closed: false,
        });
    }
    pub(crate) fn push_output(&mut self, output: &TextOutput) {
        self.append(InputRun {
            text: output.text.clone(),
            fixed: !output.convert,
            split: output.split,
            merge: output.merge,
            reading: output.reading.clone(),
            alternatives: output.alternatives.clone(),
            romaji: None,
            closed: false,
        });
    }
    /// The text to convert which a rule writes after its confirmed text. It counts as typed: it
    /// is learned, and written in the kana of a script key, like the output of other rules.
    pub(crate) fn push_after_confirmed(&mut self, text: &str, romaji: Option<&str>) {
        self.append(InputRun {
            text: text.to_owned(),
            fixed: false,
            split: true,
            merge: true,
            reading: None,
            alternatives: Vec::new(),
            romaji: romaji.map(str::to_owned),
            closed: true,
        });
    }
    pub(crate) fn push_key_output(&mut self, output: &KeyOutput) {
        match output {
            KeyOutput::Text(text) => self.push_output(text),
        }
    }
    pub(crate) fn extend(&mut self, other: Self) {
        for run in other.0 {
            self.append(run);
        }
    }
    pub(crate) fn pop(&mut self) -> Option<char> {
        let last = self.0.last_mut()?;
        if !last.alternatives.is_empty() {
            let ch = last.text.chars().last();
            self.0.pop();
            return ch;
        }
        let ch = last.text.pop()?;
        last.reading = None; // A shortened surface has no reliable reading.
                             // An unrecognized letter is its own keystroke; a kana's keystrokes are unknown.
        match &mut last.romaji {
            Some(romaji) if ch.is_ascii() && romaji.ends_with(ch) => {
                romaji.pop();
            }
            romaji => *romaji = None,
        }
        if last.text.is_empty() {
            self.0.pop();
        }
        Some(ch)
    }
}

/// The mark of a typed run that is nothing but ゛ or ゜.
fn sound_mark(run: &InputRun) -> Option<char> {
    let mut chars = run.text.chars();
    let mark = chars.next().filter(|ch| matches!(ch, '\u{309b}' | '\u{309c}'))?;
    (chars.next().is_none() && !run.fixed && run.alternatives.is_empty() && run.romaji.is_some())
        .then_some(mark)
}

// Kana with a voiced mark (゛) and, below it, with a semi-voiced mark (゜).
const VOICED: [(&str, &str); 2] = [
    (
        "うかきくけこさしすせそたちつてとはひふへほゝ",
        "ゔがぎぐげござじずぜぞだぢづでどばびぶべぼゞ",
    ),
    (
        "ウカキクケコサシスセソタチツテトハヒフヘホヽ",
        "ヴガギグゲゴザジズゼゾダヂヅデドバビブベボヾ",
    ),
];
const SEMI_VOICED: [(&str, &str); 2] = [
    ("はひふへほ", "ぱぴぷぺぽ"),
    ("ハヒフヘホ", "パピプペポ"),
];

/// `ch` with the mark ゛ or ゜, if there is such a kana.
pub(crate) fn with_mark(ch: char, mark: char) -> Option<char> {
    let table = if mark == '\u{309b}' { &VOICED } else { &SEMI_VOICED };
    table.iter().find_map(|(plain, marked)| {
        let at = plain.chars().position(|c| c == ch)?;
        marked.chars().nth(at)
    })
}

pub(crate) fn render(raw: &[Chord], finalize: bool, settings: &Settings) -> String {
    render_input(raw, finalize, settings).text()
}

pub(crate) fn render_input(raw: &[Chord], finalize: bool, settings: &Settings) -> InputText {
    render_with_pending(raw, finalize, settings).0
}

pub(crate) fn render_with_pending(
    raw: &[Chord],
    finalize: bool,
    settings: &Settings,
) -> (InputText, Vec<Chord>) {
    let mut out = InputText::default();
    let mut tail = Vec::new();
    let mut pending = raw.to_vec();
    while !pending.is_empty() {
        // A rule is decided as soon as its keys are typed, so the shortest one is used: with
        // `TH` and `THI`, `thi` is `TH` and then `i`. A carry rule emits text, then puts its
        // remainder back in front of the unread input (kk + a -> っ + ka).
        let find_rule = || {
            (1..=pending.len().min(settings.max_key_len))
                .find_map(|len| {
                    let key = &pending[..len];
                    let rule = settings.romaji.get(key)?;
                    if matches!(rule, RomajiRule::Final(_)) && (!finalize || len != pending.len()) {
                        None
                    } else {
                        Some((len, rule))
                    }
                })
        };
        let found = find_rule();
        if let Some((len, rule)) = found {
            tail.clear();
            let romaji = Chord::tokens_romaji_text(&pending[..len]);
            match rule {
                RomajiRule::Text(output) => {
                    out.push_output(output);
                    pending.drain(..len);
                }
                RomajiRule::Output(text) | RomajiRule::Final(text) => {
                    out.push_typed(text, romaji.as_deref());
                    pending.drain(..len);
                }
                RomajiRule::Carry {
                    output,
                    pending: carry,
                } => {
                    // kk + a: っ comes from the first k; the carried k is read again.
                    let consumed_len = len.saturating_sub(carry.len());
                    let consumed = Chord::tokens_romaji_text(&pending[..consumed_len]);
                    out.push_typed(output, consumed.as_deref());
                    pending.splice(..len, carry.iter().cloned());
                }
                RomajiRule::Confirmed {
                    confirmed,
                    output,
                    pending: carry,
                } => {
                    let consumed_len = len.saturating_sub(carry.len());
                    let consumed = Chord::tokens_romaji_text(&pending[..consumed_len]);
                    out.push_output(confirmed);
                    out.push_after_confirmed(output, consumed.as_deref());
                    pending.splice(..len, carry.iter().cloned());
                }
            }
        } else {
            // Keep incomplete/unknown sequences visible and lossless.
            let tok = pending.remove(0);
            tail.push(tok.clone());
            if let Some(ch) = tok.to_romaji_char() {
                let s = ch.to_string();
                out.push_typed(&s, Some(&s));
            }
        }
    }
    (out, tail)
}
