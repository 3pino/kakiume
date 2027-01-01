//! One editing/commit path for zenz previews, manual clauses and dictionary fallback.
use crate::{
    config::Command,
    input::{render, render_input, render_with_pending, InputRun, InputText},
    kanji, last_error, learning, neural, restructure, search, KakiumeContext, Output,
};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::Arc;

const MAX_RESEGMENTS: usize = 3;
const RESEGMENT_MAX_COST_DELTA: i64 = 2_500;
const MAX_RESEGMENT_TAIL_SEGMENTS: usize = 4;
const MAX_RESEGMENT_TAIL_CHARS: usize = 24;

#[derive(Clone, Debug)]
pub(super) struct TailClause {
    pub(super) reading: String,
    pub(super) surface: String,
}

#[derive(Clone, Debug)]
pub(super) struct TailPlan {
    pub(super) reading: String,
    pub(super) clauses: Vec<TailClause>,
}

#[derive(Clone, Debug)]
pub(super) struct ConversionSegment {
    pub(super) fixed: bool,
    // Attributed reading slices survive regrouping; fixed fragments inside a
    // mixed clause remain protected without freezing its normal fragments.
    pub(super) source: Option<InputText>,
    pub(super) manual: bool,
    // Candidate lists are published once, after focus evaluation completes.
    pub(super) ranked: bool,
    // Fixed surface stays in `reading` for labels; this separate lookup reading
    // must never be used as the displayed or committed text.
    pub(super) fixed_reading: Option<String>,
    pub(super) alternatives: Vec<String>,
    pub(super) reading: String,
    pub(super) candidates: Vec<String>,
    pub(super) selected: usize,
    // A surface that is not learned when committed: one removed from history
    // in this conversion, or an alphabet / half-width katakana rendering.
    pub(super) unlearned: Option<String>,
    // Resegmentation plans starting at this segment, keyed by the first clause surface.
    pub(super) tail_plans: HashMap<String, TailPlan>,
    pub(super) resegmented: bool,
    pub(super) candidates_ready: bool,
}

/// A deletion of the latest learning, waiting for the user's answer.
pub(super) struct Confirm {
    id: String,
    pub(super) message: CString,
    /// The message without how to answer it, for a window which draws the keys itself.
    pub(super) question: CString,
}

// A clause chosen among conversions, as opposed to the user's own spelling.
fn learnable(segment: &ConversionSegment) -> bool {
    let plain = |run: &InputRun| !run.fixed && run.split && run.merge && run.alternatives.is_empty();
    !segment.fixed
        && segment
            .source
            .as_ref()
            .is_none_or(|source| source.0.iter().all(|run| plain(run) || kanji_only(run)))
        && segment.alternatives.is_empty()
}

fn has_kana(reading: &str) -> bool {
    reading.chars().any(is_kana)
}

fn is_kana(ch: char) -> bool {
    ('ぁ'..='ゖ').contains(&ch) || ('ァ'..='ヺ').contains(&ch)
}

// Kanji typed without a reading count as typed kana do: they are learned as
// they were typed (速こうで), and the reading found for them is not.
fn kanji_only(run: &InputRun) -> bool {
    run.alternatives.is_empty()
        && run
            .reading
            .as_ref()
            .is_none_or(|reading| *reading == run.text)
        && run.text.chars().all(kanji::is_kanji)
}

// Whether a segment may be part of one learned clause with its neighbour.
fn may_join(segment: &ConversionSegment) -> bool {
    // Without a source, fixed text was inserted to stand alone.
    !segment.source.as_ref().map_or(segment.fixed, |source| {
        source.0.iter().any(|run| !run.merge)
    })
}

// A clause ending in kanji typed without a reading has nothing after it that
// tells where its word ends: 速 and こうです are one word, and こうです learned
// alone would change what typing こうです gives. Such clauses are learned as one.
fn join_after_kanji(clauses: &mut Vec<learning::Clause>, mut joinable: Vec<bool>) {
    let mut at = 0;
    while at + 1 < clauses.len() {
        let next = at + 1;
        if clauses[next].joined
            && joinable[at]
            && joinable[next]
            && clauses[at].reading.chars().last().is_some_and(kanji::is_kanji)
            && clauses[next]
                .reading
                .chars()
                .next()
                .is_some_and(|ch| kanji::is_kanji(ch) || is_kana(ch))
        {
            let after = clauses.remove(next);
            joinable.remove(next);
            let clause = &mut clauses[at];
            clause.reading.push_str(&after.reading);
            clause.surface.push_str(&after.surface);
            clause.manual |= after.manual;
            clause.learn = has_kana(&clause.reading);
        } else {
            at += 1;
        }
    }
}

// How many segments from `index` on are katakana typed as such (a kana script
// held while typing, fixed text): never converted, but a choice the user made
// by writing it, so it is accepted like a result they confirmed.
fn katakana_run(segments: &[ConversionSegment], index: usize, input: &InputText) -> usize {
    let katakana = |at: usize| {
        let segment = &segments[at];
        let surface = &segment.candidates[segment.selected];
        segment.fixed
            && segment.alternatives.is_empty()
            && segment.unlearned.is_none()
            && !surface.is_empty()
            && surface
                .chars()
                .all(|ch| ('ァ'..='ヺ').contains(&ch) || ch == 'ー')
            && typed(segments, at, input)
    };
    (index..segments.len())
        .take_while(|&at| katakana(at))
        .count()
}

// Input characters a segment covers, in the order segments were cut.
fn segment_width(segment: &ConversionSegment) -> usize {
    segment.source.as_ref().map_or_else(
        || segment.reading.chars().count(),
        |source| source.text().chars().count(),
    )
}

// Whether every character of a segment was typed as romaji (not inserted).
fn typed(segments: &[ConversionSegment], index: usize, input: &InputText) -> bool {
    let start: usize = segments[..index].iter().map(segment_width).sum();
    let end = start + segment_width(&segments[index]);
    let mut at = 0;
    for run in &input.0 {
        let len = run.text.chars().count();
        if at < end && start < at + len && run.romaji.is_none() {
            let mut inserted = run
                .text
                .chars()
                .skip(start.saturating_sub(at))
                .take(end.min(at + len) - start.max(at));
            if run.reading.as_ref().is_some_and(|reading| *reading != run.text)
                || !run.alternatives.is_empty()
                || !inserted.all(kanji::is_kanji)
            {
                return false;
            }
        }
        at += len;
    }
    true
}

// Whether the end of `left` and the start of `right` may share a clause.
fn joins(left: &InputText, right: &InputText) -> bool {
    left.0.last().is_some_and(|run| run.merge) && right.0.first().is_some_and(|run| run.merge)
}

// The reading and selected surface of any segment, as context for the
// clause after it. OR input has no single reading.
fn clause_key(segment: &ConversionSegment) -> Option<(String, String)> {
    if !segment.alternatives.is_empty() {
        return None;
    }
    let reading = segment
        .fixed_reading
        .clone()
        .unwrap_or_else(|| segment.reading.clone());
    let surface = segment.candidates[segment.selected].clone();
    (!reading.is_empty() && !surface.is_empty()).then_some((reading, surface))
}

#[derive(Clone)]
pub(super) struct LivePreview {
    pub(super) input: InputText,
    pub(super) segments: Vec<ConversionSegment>,
}

impl LivePreview {
    fn converted(&self, count: usize) -> String {
        self.segments[..count]
            .iter()
            .map(|segment| segment.candidates[segment.selected].as_str())
            .collect()
    }
    // The text to show for `input` while the model has not answered yet: the
    // converted clauses that are still valid, then what was typed after them as is.
    // Typing on keeps every clause. Deleting keeps the leading clauses whose readings
    // still match, so Backspace does not flash the whole text back to kana.
    pub(super) fn text_for(&self, input: &InputText) -> Option<String> {
        if let Some(suffix) = input.suffix_after(&self.input) {
            return Some(self.converted(self.segments.len()) + &suffix);
        }
        let plain = |input: &InputText| {
            input
                .0
                .iter()
                .all(|run| !run.fixed && run.alternatives.is_empty())
        };
        if !plain(input) || !plain(&self.input) {
            return None;
        }
        let typed = input.text();
        let mut used = 0;
        let mut kept = 0;
        for segment in &self.segments {
            let plain_segment =
                !segment.fixed && segment.source.is_none() && segment.alternatives.is_empty();
            let Some(rest) = typed[used..]
                .strip_prefix(segment.reading.as_str())
                .filter(|_| plain_segment)
            else {
                break;
            };
            used = typed.len() - rest.len();
            kept += 1;
        }
        (kept > 0).then(|| self.converted(kept) + &typed[used..])
    }
}

fn kana_text(reading: &str, hiragana: bool) -> String {
    let mut kana = String::with_capacity(reading.len());
    for ch in reading.chars() {
        if !hiragana && (('ぁ'..='ゖ').contains(&ch) || ('ゝ'..='ゞ').contains(&ch)) {
            kana.push(char::from_u32(ch as u32 + 0x60).unwrap());
        } else if hiragana && (('ァ'..='ヶ').contains(&ch) || ('ヽ'..='ヾ').contains(&ch)) {
            kana.push(char::from_u32(ch as u32 - 0x60).unwrap());
        } else if hiragana && ('ヷ'..='ヺ').contains(&ch) {
            kana.push(['わ', 'ゐ', 'ゑ', 'を'][(ch as u32 - 'ヷ' as u32) as usize]);
            kana.push('\u{3099}');
        } else {
            kana.push(ch);
        }
    }
    kana
}

// Half-width katakana (JIS X 0201) of full-width katakana; voiced marks
// become separate characters. Other characters stay as they are, except
// full-width ASCII, which becomes ASCII.
pub(super) fn half_katakana(text: &str) -> String {
    const PLAIN: &str = "ｧｱｨｲｩｳｪｴｫｵｶｶｷｷｸｸｹｹｺｺｻｻｼｼｽｽｾｾｿｿﾀﾀﾁﾁｯﾂﾂﾃﾃﾄﾄﾅﾆﾇﾈﾉﾊﾊﾊﾋﾋﾋﾌﾌﾌﾍﾍﾍﾎﾎﾎﾏﾐﾑﾒﾓｬﾔｭﾕｮﾖﾗﾘﾙﾚﾛﾜﾜｲｴｦﾝｳｶｹﾜｲｴｦ";
    // ァ(U+30A1)..ヺ(U+30FA): the base letter, and whether it is voiced (゛) or semi-voiced (゜).
    const VOICED: &str = "000000000001010101010101010101010100101010000001201201201201200000000000000000000001001111";
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let code = ch as u32;
        if (0x30A1..=0x30FA).contains(&code) {
            let at = (code - 0x30A1) as usize;
            out.push(PLAIN.chars().nth(at).unwrap());
            match VOICED.as_bytes()[at] {
                b'1' => out.push('ﾞ'),
                b'2' => out.push('ﾟ'),
                _ => {}
            }
        } else if let Some(half) = match ch {
            'ー' => Some('ｰ'),
            '。' => Some('｡'),
            '、' => Some('､'),
            '「' => Some('｢'),
            '」' => Some('｣'),
            '・' => Some('･'),
            '゛' => Some('ﾞ'),
            '゜' => Some('ﾟ'),
            '　' => Some(' '),
            _ => None,
        } {
            out.push(half);
        } else if (0xFF01..=0xFF5E).contains(&code) {
            out.push(char::from_u32(code - 0xFEE0).unwrap());
        } else {
            out.push(ch);
        }
    }
    out
}

pub(super) fn fullwidth(ch: char) -> char {
    match ch {
        ' ' => '　',
        '!'..='~' => char::from_u32(ch as u32 + 0xFEE0).unwrap(),
        other => other,
    }
}

// Text produced by the romaji table, written in a script (`default {script = ...}`).
pub(super) fn in_script(text: &str, kind: crate::keyscript::ScriptKind) -> String {
    use crate::keyscript::ScriptKind;
    match kind {
        ScriptKind::Hiragana => kana_text(text, true),
        ScriptKind::Katakana => kana_text(text, false),
        ScriptKind::HalfKatakana => half_katakana(&kana_text(text, false)),
        ScriptKind::Alphabet => text.chars().map(fullwidth).collect(),
        ScriptKind::HalfAlphabet => text.to_owned(),
    }
}

// The typed keys as text: lower case, UPPER CASE and Capitalized, full-width
// unless `half`. Pressing the command again moves to the next form.
fn alphabet_forms(romaji: &str, half: bool) -> [String; 3] {
    let width = |text: String| {
        if half {
            return text;
        }
        text.chars().map(fullwidth).collect()
    };
    let lower = romaji.to_ascii_lowercase();
    let mut capitalized = lower.clone();
    if let Some(first) = capitalized.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    [
        width(lower),
        width(romaji.to_ascii_uppercase()),
        width(capitalized),
    ]
}

fn plain_segment(segment: &ConversionSegment) -> bool {
    !segment.fixed
        && segment.source.is_none()
        && segment.alternatives.is_empty()
        && crate::config::contains_japanese(&segment.reading)
}

fn input_segment(run: InputRun) -> ConversionSegment {
    ConversionSegment {
        fixed: run.fixed,
        source: None,
        manual: false,
        ranked: false,
        fixed_reading: if run.fixed {
            run.reading.or_else(|| {
                run.text
                    .chars()
                    .all(|ch| ('ぁ'..='ゖ').contains(&ch) || matches!(ch, 'ゝ' | 'ゞ' | 'ー'))
                    .then(|| run.text.clone())
            })
        } else {
            None
        },
        candidates: vec![run.text.clone()],
        reading: run.text,
        alternatives: run.alternatives,
        selected: 0,
        unlearned: None,
        tail_plans: HashMap::new(),
        resegmented: false,
        candidates_ready: false,
    }
}

fn source_segment(
    input: InputText,
    dict: Option<&crate::dictionary::Dictionary>,
) -> ConversionSegment {
    if input.0.len() == 1
        && (!input.0[0].alternatives.is_empty()
            || input.0[0].fixed && !input.0[0].split && !input.0[0].merge)
    {
        return input_segment(input.0.into_iter().next().unwrap());
    }
    let prepared = restructure::Prepared::new(&input, dict);
    let fixed = input.0.iter().all(|run| run.fixed);
    ConversionSegment {
        fixed,
        source: restructure::attributed(&input).then_some(input),
        manual: false,
        ranked: false,
        fixed_reading: fixed.then(|| prepared.reading.clone()),
        alternatives: Vec::new(),
        reading: prepared.reading.clone(),
        candidates: vec![prepared.literal().to_owned()],
        selected: 0,
        unlearned: None,
        tail_plans: HashMap::new(),
        resegmented: false,
        candidates_ready: false,
    }
}

impl ConversionSegment {
    fn selected_tail(&self) -> Option<&TailPlan> {
        self.candidates
            .get(self.selected)
            .and_then(|surface| self.tail_plans.get(surface))
    }
    // The text of the clause as it was typed.
    fn typed(&self) -> String {
        self.source
            .as_ref()
            .map_or_else(|| self.reading.clone(), InputText::text)
    }
    fn trim_candidates(&mut self, limit: usize) {
        let fallback = self.typed();
        while self.candidates.len() > limit {
            let discard = (1..self.candidates.len())
                .rev()
                .find(|&i| self.candidates[i] != fallback)
                .unwrap_or(self.candidates.len() - 1);
            let removed = self.candidates.remove(discard);
            if !self.candidates.contains(&removed) {
                self.tail_plans.remove(&removed);
            }
        }
    }
    fn focusable(&self) -> bool {
        !self.fixed
            || self
                .source
                .as_ref()
                .is_some_and(|s| s.0.iter().all(|r| r.split || r.merge))
    }
    fn editable_source(&self) -> Option<InputText> {
        if !self.alternatives.is_empty() {
            return None;
        }
        if let Some(input) = &self.source {
            return input
                .0
                .iter()
                .all(|r| r.split || r.merge)
                .then(|| input.clone());
        }
        if self.fixed {
            return None;
        }
        let mut input = InputText::default();
        input.push_str(&self.reading);
        Some(input)
    }
}

impl KakiumeContext {
    pub(super) fn in_conversion(&self) -> bool {
        !self.segments.is_empty()
    }

    pub(super) fn candidates(&self) -> &[String] {
        self.segments
            .get(self.focused_segment)
            .filter(|segment| !segment.fixed && !self.awaiting_candidates(segment))
            .map_or(&[], |segment| segment.candidates.as_slice())
    }

    fn awaiting_candidates(&self, segment: &ConversionSegment) -> bool {
        !segment.fixed
            && !segment.manual
            && !segment.ranked
            && segment.alternatives.is_empty()
            && self.settings.has_dictionary()
            && self.settings.conversion.backend == neural::Backend::Zenz
    }

    // Deleting a displayed character keeps the earlier romaji as typed, so that
    // "g" left behind by "gta" still combines with the next vowel ("ga" -> が).
    // None when no shorter romaji prefix displays exactly that shortened text.
    fn raw_without_last_character(&self) -> Option<Vec<crate::config::Chord>> {
        fn shape(input: &InputText) -> Vec<(&str, bool, bool, bool, &[String])> {
            input
                .0
                .iter()
                .map(|run| {
                    (
                        run.text.as_str(),
                        run.fixed,
                        run.split,
                        run.merge,
                        &run.alternatives[..],
                    )
                })
                .collect()
        }
        let mut shortened = render_input(&self.raw, false, &self.settings);
        shortened.pop()?;
        let target = shape(&shortened);
        (0..self.raw.len())
            .rev()
            .find(|&index| {
                let prefix = render_input(&self.raw[..index], false, &self.settings);
                shape(&prefix) == target
            })
            .map(|index| self.raw[..index].to_vec())
    }

    pub(super) fn selected(&self) -> usize {
        self.segments
            .get(self.focused_segment)
            .filter(|segment| !segment.fixed && !self.awaiting_candidates(segment))
            .map_or(0, |segment| segment.selected)
    }

    fn resegment_tail_end(&self, index: usize) -> usize {
        if !self.segments.get(index).is_some_and(plain_segment) {
            return (index + 1).min(self.segments.len());
        }
        let mut end = index + 1;
        let mut chars = self.segments[index].reading.chars().count();
        let limit = (index + MAX_RESEGMENT_TAIL_SEGMENTS).min(self.segments.len());
        while end < limit && plain_segment(&self.segments[end]) {
            let next_chars = chars + self.segments[end].reading.chars().count();
            if end >= index + 2 && next_chars > MAX_RESEGMENT_TAIL_CHARS {
                break;
            }
            chars = next_chars;
            end += 1;
        }
        end
    }

    fn tail_reading(&self, index: usize, end: usize) -> String {
        self.segments[index..end]
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect()
    }

    fn tail_plan_at(&self, index: usize) -> Option<(usize, &TailPlan)> {
        let plan = self.segments.get(index)?.selected_tail()?;
        let end = self.resegment_tail_end(index);
        (end >= index + 2 && self.tail_reading(index, end) == plan.reading).then_some((end, plan))
    }

    fn apply_resegment(&mut self, index: usize) -> bool {
        let Some((end, plan)) = self.tail_plan_at(index) else {
            return false;
        };
        let plan = plan.clone();
        let dict = self.settings.dictionary();
        let replacement: Vec<ConversionSegment> = plan
            .clauses
            .iter()
            .map(|clause| {
                let mut input = InputText::default();
                input.push_str(&clause.reading);
                source_segment(input, dict)
            })
            .collect();
        self.segments.splice(index..end, replacement);
        for (offset, clause) in plan.clauses.into_iter().enumerate() {
            let seg_idx = index + offset;
            if offset == 0 {
                self.refresh_segment(seg_idx);
                self.prefer(seg_idx, clause.surface);
                let segment = &mut self.segments[seg_idx];
                segment.ranked = true;
                segment.manual = true;
            } else {
                let segment = &mut self.segments[seg_idx];
                segment.candidates = vec![clause.surface];
                segment.selected = 0;
                segment.ranked = true;
                segment.candidates_ready = false;
            }
        }
        for j in 0..index {
            self.segments[j].resegmented = false;
        }
        true
    }

    pub(super) fn conversion_text(&self) -> String {
        if let Some((end, plan)) = self.tail_plan_at(self.focused_segment) {
            let focus = self.focused_segment;
            let mut text: String = self.segments[..focus]
                .iter()
                .map(|segment| segment.candidates[segment.selected].as_str())
                .collect();
            for clause in &plan.clauses {
                text.push_str(&clause.surface);
            }
            for segment in &self.segments[end..] {
                text.push_str(&segment.candidates[segment.selected]);
            }
            return text;
        }
        self.segments
            .iter()
            .map(|segment| segment.candidates[segment.selected].as_str())
            .collect()
    }

    pub(super) fn preedit(&self) -> String {
        if let Some(text) = self.table_preedit() {
            return text;
        }
        if self.in_conversion() {
            return self.conversion_text();
        }
        if let Some(text) = self.preview_text(false) {
            return text;
        }
        let mut out = self.kana.text();
        out.push_str(&render(&self.raw, false, &self.settings));
        out
    }

    pub(super) fn clear_conversion(&mut self) {
        self.segments.clear();
        self.focused_segment = 0;
    }

    pub(super) fn focused_span(&self) -> (usize, usize) {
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

    /// The reading of the focused clause; empty outside conversion.
    pub(super) fn focused_reading(&self) -> String {
        if !self.in_conversion() {
            return String::new();
        }
        match self.tail_plan_at(self.focused_segment) {
            Some((_, plan)) => plan.clauses.first().map(|clause| clause.reading.clone()),
            None => Some(self.segments[self.focused_segment].reading.clone()),
        }
        .unwrap_or_default()
    }

    pub(super) fn segment_label(&self) -> String {
        if let Some((end, plan)) = self.tail_plan_at(self.focused_segment) {
            let focus = self.focused_segment;
            if focus + plan.clauses.len() + (self.segments.len() - end) < 2 {
                return String::new();
            }
            let mut parts: Vec<String> = self.segments[..focus]
                .iter()
                .map(|segment| segment.reading.clone())
                .collect();
            for (offset, clause) in plan.clauses.iter().enumerate() {
                if offset == 0 {
                    parts.push(format!("【{}】", clause.reading));
                } else {
                    parts.push(clause.reading.clone());
                }
            }
            parts.extend(self.segments[end..].iter().map(|s| s.reading.clone()));
            return parts.join("｜");
        }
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

    fn learned(&self) -> Option<Arc<learning::Index>> {
        self.settings.learning.as_ref().map(|store| store.index())
    }

    fn user_words(&self) -> Option<Arc<crate::userdict::Words>> {
        self.settings
            .user_dictionary
            .as_ref()
            .map(|store| store.words())
    }

    // The selected clause right before a segment, as context for its search.
    // Inserted and fixed text counts too: it is what the user wrote before.
    pub(super) fn clause_before(&self, index: usize) -> Option<(String, String)> {
        clause_key(self.segments.get(index.checked_sub(1)?)?)
    }

    // Plain typed clauses of the text about to be committed are learned. Fixed
    // text, OR input, clauses with protected fragments and inserted text are the
    // user's own spelling, not a choice among conversions: they are kept only as
    // the context of the clause after them. A partially converted live preview
    // is not learned. Adjacent clauses are marked so the pair is learned too.
    pub(super) fn committed_clauses(&self) -> Vec<learning::Clause> {
        if self.sensitive || self.settings.learning.is_none() {
            return Vec::new();
        }
        let clauses = |segments: &[ConversionSegment], input: &InputText, live: bool| {
            let mut result = Vec::new();
            let mut joinable = Vec::new(); // Per clause of `result`.
            let mut previous = false; // The segment before was pushed.
            let mut index = 0;
            while index < segments.len() {
                // Katakana typed as such is accepted as written, word by word.
                let words = katakana_run(segments, index, input);
                if words > 0 {
                    let surface: String = segments[index..index + words]
                        .iter()
                        .map(|segment| segment.candidates[segment.selected].as_str())
                        .collect();
                    let reading = kana_text(&surface, true);
                    let dict = self.settings.dictionary();
                    for (reading, surface, learn) in
                        learning::katakana_words(dict, &reading, &surface)
                    {
                        result.push(learning::Clause {
                            reading,
                            surface,
                            manual: false,
                            joined: previous,
                            learn,
                        });
                        joinable.push(false);
                        previous = true;
                    }
                    index += words;
                    continue;
                }
                let at = index;
                index += 1;
                let segment = &segments[at];
                let surface = &segment.candidates[segment.selected];
                let own = learnable(segment)
                    && segment.unlearned.as_ref() != Some(surface)
                    && typed(segments, at, input);
                let Some((reading, surface)) = clause_key(segment) else {
                    previous = false;
                    continue;
                };
                let learn = own && has_kana(&reading);
                result.push(learning::Clause {
                    reading,
                    surface,
                    manual: own && !live && segment.manual,
                    joined: previous,
                    learn,
                });
                joinable.push(own && may_join(segment));
                previous = true;
            }
            join_after_kanji(&mut result, joinable);
            for clause in &mut result {
                clause.manual &= clause.learn;
            }
            result
        };
        if self.in_conversion() {
            return clauses(&self.segments, &self.full_input(), false);
        }
        let Some(preview) = &self.live_preview else {
            return Vec::new();
        };
        if preview.input != self.full_input() {
            return Vec::new();
        }
        clauses(&preview.segments, &preview.input, true)
    }

    /// The word `register_word` offers. In conversion, the focused clause;
    /// while typing, the reading only. A commit (`committing`) that was not
    /// converted offers its whole text. A surface equal to the reading is left out.
    pub(super) fn registration_draft(&self, committing: bool) -> (String, String) {
        let (reading, surface) = if let Some(segment) = self
            .segments
            .get(self.focused_segment)
            .filter(|_| self.in_conversion())
        {
            let (reading, surface) = clause_key(segment).unwrap_or_else(|| {
                (
                    segment.reading.clone(),
                    segment.candidates[segment.selected].clone(),
                )
            });
            (reading, surface)
        } else {
            let mut typed = self.kana.text();
            typed.push_str(&render(&self.raw, true, &self.settings));
            let surface = if committing {
                self.preview_text(true).unwrap_or_else(|| typed.clone())
            } else {
                String::new()
            };
            (typed, surface)
        };
        let reading = kana_text(&reading, true);
        let surface = if surface == reading {
            String::new()
        } else {
            surface
        };
        (reading, surface)
    }

    // What a conversion mode learns: the reading and surface of each converted clause.
    fn mode_words(&self) -> Vec<(String, String)> {
        if !self.in_conversion_mode() {
            return Vec::new();
        }
        let segments = if self.in_conversion() {
            &self.segments
        } else {
            match &self.live_preview {
                Some(preview) if preview.input == self.full_input() => &preview.segments,
                _ => return Vec::new(),
            }
        };
        segments
            .iter()
            .filter(|segment| !segment.fixed)
            .filter_map(clause_key)
            .collect()
    }

    pub(super) fn finish(&mut self) -> String {
        if self.table_composing() {
            return self.table_commit();
        }
        if self.in_conversion() {
            self.apply_resegment(self.focused_segment);
        }
        let composing = self.composing();
        let words = self.mode_words();
        let clauses = self.committed_clauses();
        if self.ime_enabled
            && (self.in_conversion() || !self.raw.is_empty() || !self.kana.is_empty())
        {
            self.recent_commit = Some(self.registration_draft(true));
        }
        let text = if self.in_conversion() {
            self.conversion_text()
        } else {
            self.preview_text(true).unwrap_or_else(|| {
                let mut text = self.kana.text();
                text.push_str(&render(&self.raw, true, &self.settings));
                text
            })
        };
        self.discard();
        if let Some(store) = &self.settings.learning {
            if let Err(error) = store.learn(self.settings.dictionary(), &clauses) {
                last_error(&error);
            }
        }
        self.record_mode_words(&words);
        if composing && self.mode.as_ref().is_some_and(|mode| mode.once) {
            self.leave_mode();
        }
        text
    }

    // The whole input under conversion, as typed.
    fn full_input(&self) -> InputText {
        let mut input = self.kana.clone();
        input.extend(render_input(&self.raw, true, &self.settings));
        input
    }

    // The romaji that produced a segment's reading; `None` when any of it was
    // inserted, fixed or an OR input, or when the segment cuts a romaji unit.
    fn segment_romaji(&self, index: usize) -> Option<String> {
        let width = |segment: &ConversionSegment| {
            segment.source.as_ref().map_or_else(
                || segment.reading.chars().count(),
                |source| source.text().chars().count(),
            )
        };
        let segment = &self.segments[index];
        if segment.fixed || !segment.alternatives.is_empty() {
            return None;
        }
        let start: usize = self.segments[..index].iter().map(width).sum();
        let end = start + width(segment);
        let mut romaji = String::new();
        let mut at = 0;
        for run in &self.full_input().0 {
            let len = run.text.chars().count();
            let (from, to) = (at.max(start), (at + len).min(end));
            at += len;
            if from >= to {
                continue;
            }
            if run.fixed || !run.alternatives.is_empty() {
                return None;
            }
            let keys = run.romaji.as_deref()?;
            let key_tokens = crate::config::Chord::tokens_from_str(keys);
            let (from, to) = (from - (at - len), to - (at - len));
            // Rendering a prefix of the keys must give exactly the text before
            // the cut (so ん, っ and kya are not split in the middle). The
            // longest such prefix keeps nn with its ん rather than with the next kana.
            let cut = |chars: usize| {
                let target: String = run.text.chars().take(chars).collect();
                (0..=keys.len())
                    .rev()
                    .find(|&i| render(&key_tokens[..i], true, &self.settings) == target)
            };
            let (i, j) = (cut(from)?, cut(to)?);
            romaji.push_str(&keys[i..j]);
        }
        Some(romaji)
    }

    // Enter or Y deletes the learning the question named; any other key declines.
    pub(super) fn answer_confirmation(&mut self, key: u32) {
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        let accept =
            key == crate::config::ENTER_KEY || matches!(char::from_u32(key), Some('y' | 'Y'));
        if let (true, Some(store)) = (accept, &self.settings.learning) {
            if let Err(error) = store.forget_commit(&confirm.id) {
                last_error(&error);
            }
        }
    }

    pub(super) fn discard(&mut self) {
        self.clear_conversion();
        self.kana.clear();
        self.raw.clear();
        self.live_preview = None;
        self.conversion_layout = None;
        self.pending_conversion = None;
        self.pending_script = None;
        self.discard_table_input();
        self.keyboard.discard_sequence();
        self.neural.submit(&self.settings, None);
    }

    // The incomplete romaji tail is displayed but never sent to the model.
    pub(super) fn live_input(&self) -> (InputText, String) {
        let (mut rendered, pending) = render_with_pending(&self.raw, false, &self.settings);
        for tok in &pending {
            if tok.to_romaji_char().is_some() {
                rendered.pop();
            }
        }
        let mut input = self.kana.clone();
        input.extend(rendered);
        (input, crate::config::Chord::tokens_to_string(&pending))
    }

    pub(super) fn preview_text(&self, finalize: bool) -> Option<String> {
        if self.in_conversion() {
            return None;
        }
        let preview = self.live_preview.as_ref()?;
        if finalize {
            let mut input = self.kana.clone();
            input.extend(render_input(&self.raw, true, &self.settings));
            return preview.text_for(&input);
        }
        let (input, pending) = self.live_input();
        let mut text = preview.text_for(&input)?;
        text.push_str(&pending);
        Some(text)
    }

    pub(super) fn sync_neural(&mut self) {
        // A new input ends the "just committed" word.
        if self.composing() {
            self.recent_commit = None;
        }
        if self
            .conversion_layout
            .as_ref()
            .is_some_and(|layout| layout.input != self.live_input().0)
        {
            self.conversion_layout = None;
        }
        if self.pending_conversion.as_ref().is_some_and(|input| {
            !self.ime_enabled || self.in_conversion() || *input != self.live_input().0
        }) {
            self.pending_conversion = None;
        }
        if self.pending_conversion.is_none() {
            self.neural.stop_waiting("abandoned", &self.settings);
        }
        let task = if !self.ime_enabled || !self.settings.has_dictionary() {
            None
        } else if self.in_conversion() {
            let segment = &self.segments[self.focused_segment];
            if !self.awaiting_candidates(segment) {
                None
            } else {
                let candidates = segment.candidates.clone();
                Some(neural::Task::Focus {
                    reading: segment.reading.clone(),
                    source: segment.source.clone(),
                    candidates,
                    before: self.clause_before(self.focused_segment),
                    left: self.segments[..self.focused_segment]
                        .iter()
                        .map(|part| part.candidates[part.selected].as_str())
                        .collect(),
                    right: self.segments[self.focused_segment + 1..]
                        .iter()
                        .map(|part| part.candidates[part.selected].as_str())
                        .collect(),
                })
            }
        } else {
            let (input, _) = self.live_input();
            if input.is_empty() {
                None
            } else {
                Some(neural::Task::Live(input))
            }
        };
        self.neural.submit(&self.settings, task);
    }

    pub(super) fn prefer(&mut self, index: usize, text: String) {
        let segment = &mut self.segments[index];
        if segment.fixed {
            return;
        }
        segment.tail_plans.remove(&text);
        if let Some(source) = &segment.source {
            let prepared = restructure::Prepared::new(source, self.settings.wait_dictionary());
            if !prepared.accepts(0, prepared.len(), &text) {
                return;
            }
        }
        if let Some(selected) = segment
            .candidates
            .iter()
            .position(|candidate| candidate == &text)
        {
            segment.selected = selected;
        } else {
            segment.candidates.insert(0, text);
            segment.trim_candidates(self.settings.conversion.candidates);
            segment.selected = 0;
        }
    }

    // Selects again what a clause showed before its candidates were searched. Text as typed
    // that a mode left out of them gives way to the first candidate.
    fn prefer_shown(&mut self, index: usize, shown: String) {
        let segment = &self.segments[index];
        if !segment.candidates.contains(&shown)
            && self.mode_omits(&segment.reading, &segment.typed(), &shown)
        {
            return;
        }
        self.prefer(index, shown);
    }

    pub(super) fn poll_neural(&mut self) -> Option<Output> {
        let reply = self.neural.poll()?;
        last_error(&self.neural.error);
        let before = self.output(false, String::new());
        match reply {
            neural::Reply::Live { input, runs } if !self.in_conversion() => {
                if input != self.live_input().0 {
                    // `sync_neural` asks again for what is typed now.
                    self.neural.rejected(&self.settings);
                    self.sync_neural();
                    return None;
                }
                self.neural.applied();
                self.apply_live(input, runs);
            }
            neural::Reply::Focus(candidates) if self.in_conversion() => {
                self.neural.applied();
                let segment = &mut self.segments[self.focused_segment];
                if !segment.fixed && !segment.manual && !segment.ranked && !candidates.is_empty() {
                    // The model decided the head of a clause that had no live choice
                    // (a resized or moved one). Publish the whole list once.
                    segment.candidates = candidates;
                    segment.trim_candidates(self.settings.conversion.candidates);
                    segment
                        .tail_plans
                        .retain(|surface, _| segment.candidates.contains(surface));
                    segment.selected = 0;
                    segment.ranked = true;
                }
                self.ensure_resegmented(self.focused_segment);
            }
            _ => return None,
        }
        self.sync_neural();
        let output = self.output(false, String::new());
        (output.preedit != before.preedit
            || output.candidates != before.candidates
            || output.selected != before.selected
            || output.segment != before.segment
            || output.focus_start != before.focus_start
            || output.focus_len != before.focus_len)
            .then_some(output)
    }

    // Shows the answer for `input` as the live preview, and converts it if that was asked.
    fn apply_live(&mut self, input: InputText, runs: Vec<neural::LiveRun>) {
        let dict = self.settings.wait_dictionary();
        let mut segments = Vec::new();
        for part in runs {
            let Some(path) = part.path else {
                segments.push(source_segment(part.input, dict));
                continue;
            };
            let prepared = restructure::Prepared::new(&part.input, dict);
            let mut clauses: Vec<(usize, usize, String)> = Vec::new();
            for piece in path.pieces {
                // No clause ends inside fixed text or text inserted with split = false.
                if (!piece.boundary_before || !prepared.boundary(piece.start))
                    && !clauses.is_empty()
                {
                    let clause = clauses.last_mut().unwrap();
                    clause.1 = piece.end;
                    clause.2.push_str(&piece.text);
                } else {
                    clauses.push((piece.start, piece.end, piece.text));
                }
            }
            for (start, end, text) in clauses {
                let source = prepared
                    .slice(start, end)
                    .expect("dictionary path respects protected reading boundaries");
                let mut segment = source_segment(source, dict);
                segment.candidates = vec![text];
                segments.push(segment);
            }
        }
        for segment in segments.iter_mut().filter(|segment| !segment.fixed) {
            if let Some(surface) = self.mode_preferred(&segment.reading) {
                segment.candidates = vec![surface];
            }
        }
        let converting = self.pending_conversion.as_ref() == Some(&input);
        let script = self
            .pending_script
            .take()
            .filter(|(wanted, _)| converting && *wanted == input)
            .map(|(_, command)| command);
        self.live_preview = Some(LivePreview { input, segments });
        if converting {
            self.neural.stop_waiting("answered", &self.settings);
            self.pending_conversion = None;
            self.execute_command(Command::Convert, &mut String::new());
            if let Some(command) = script.filter(|_| self.in_conversion()) {
                self.apply_to_all_segments(command);
            }
            self.sync_neural();
        }
    }

    fn composition_has_japanese(&self, extra_reading: Option<&str>) -> bool {
        extra_reading.is_some_and(crate::config::contains_japanese)
            || self
                .segments
                .iter()
                .any(|segment| crate::config::contains_japanese(&segment.reading))
    }

    fn symbol_segments<'a>(
        &'a self,
        override_reading: Option<(usize, &'a str)>,
    ) -> Vec<crate::config::SymbolSegment<'a>> {
        self.segments
            .iter()
            .enumerate()
            .map(|(i, segment)| {
                let reading = match override_reading {
                    Some((target, reading)) if target == i => reading,
                    _ => segment.reading.as_str(),
                };
                crate::config::SymbolSegment {
                    reading,
                    surface: segment.candidates[segment.selected].as_str(),
                    fixed: segment.fixed,
                }
            })
            .collect()
    }

    fn sync_symbol_pairs(&mut self, anchor: usize) {
        if anchor >= self.segments.len() || self.segments[anchor].fixed {
            return;
        }
        let has_japanese = self.composition_has_japanese(None);
        let segments = self.symbol_segments(None);
        let updates = self
            .settings
            .symbol_pair_updates(&segments, anchor, has_japanese);
        for (seg_idx, new_surface) in updates {
            if let Some(pos) = self.segments[seg_idx]
                .candidates
                .iter()
                .position(|c| c == &new_surface)
            {
                if self.segments[seg_idx].selected != pos {
                    self.segments[seg_idx].selected = pos;
                    self.segments[seg_idx].manual = true;
                }
            } else {
                self.prefer(seg_idx, new_surface);
                self.segments[seg_idx].manual = true;
            }
        }
    }

    #[cfg(test)]
    pub(super) fn choices(&self, reading: &str, index: usize) -> Vec<String> {
        self.choices_with_limit(reading, index, self.settings.conversion.candidates)
    }

    fn choices_with_limit(&self, reading: &str, index: usize, limit: usize) -> Vec<String> {
        let has_japanese = self.composition_has_japanese(Some(reading));
        let symbol_segments = self.symbol_segments(Some((index, reading)));
        let mut candidates =
            self.settings
                .symbol_candidates_in(&symbol_segments, index, has_japanese, limit);
        let learned = self.learned();
        let user = self.user_words();
        let before = self.clause_before(index);
        let dictionary = self.settings.wait_dictionary().map_or_else(
            || vec![reading.to_owned()],
            |dict| {
                let lexicon = search::Lexicon {
                    dict,
                    learned: learned.as_deref(),
                    user: user.as_deref(),
                    before: before.as_ref().map(|(r, s)| (r.as_str(), s.as_str())),
                };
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
                        fixed_surface: segment.fixed.then_some(segment.candidates[0].as_str()),
                    })
                    .collect();
                search::contextual_candidates(lexicon, &parts, index, limit)
                    .unwrap_or_else(|| search::candidates(lexicon, reading, limit))
            },
        );
        if candidates.is_empty() {
            candidates = dictionary;
            candidates.truncate(limit);
        } else {
            let mut seen: HashSet<String> = candidates.iter().cloned().collect();
            for choice in dictionary {
                if candidates.len() >= limit {
                    break;
                }
                if seen.insert(choice.clone()) {
                    candidates.push(choice);
                }
            }
        }
        candidates.retain(|surface| !self.mode_omits(reading, reading, surface));
        candidates
    }

    pub(super) fn refresh_segment(&mut self, index: usize) {
        self.refresh_segment_with_limit(index, None);
    }

    fn refresh_segment_with_limit(&mut self, index: usize, max_candidates: Option<usize>) {
        let limit = max_candidates.unwrap_or(self.settings.conversion.candidates);
        let ready = max_candidates.is_none();
        if let Some(source) = &self.segments[index].source {
            let dict = self.settings.wait_dictionary();
            let prepared = restructure::Prepared::new(source, dict);
            let learned = self.learned();
            let user = self.user_words();
            let before = self.clause_before(index);
            let candidates = if self.segments[index].fixed {
                vec![prepared.literal().to_owned()]
            } else {
                dict.map_or_else(
                    || vec![prepared.literal().to_owned()],
                    |dict| {
                        let lexicon = search::Lexicon {
                            dict,
                            learned: learned.as_deref(),
                            user: user.as_deref(),
                            before: before.as_ref().map(|(r, s)| (r.as_str(), s.as_str())),
                        };
                        prepared
                            .paths(lexicon, limit, None)
                            .into_iter()
                            .map(|p| p.text)
                            .collect()
                    },
                )
            };
            let mut candidates = candidates;
            candidates.retain(|surface| {
                !self.mode_omits(&self.segments[index].reading, prepared.literal(), surface)
            });
            if candidates.is_empty() {
                candidates.push(prepared.literal().to_owned());
            }
            self.rank_by_mode(&self.segments[index].reading, &mut candidates);
            self.segments[index].candidates = candidates;
            self.segments[index].tail_plans.clear();
            self.segments[index].resegmented = false;
            self.segments[index].candidates_ready = ready || self.segments[index].fixed;
            self.segments[index].selected = 0;
            self.segments[index].manual = false;
            self.segments[index].ranked = false;
            return;
        }
        if self.segments[index].fixed {
            return;
        }
        let reading = self.segments[index].reading.clone();
        let alternatives = &self.segments[index].alternatives;
        let mut candidates = if alternatives.is_empty() {
            self.choices_with_limit(&reading, index, limit)
        } else {
            let branches: Vec<_> = alternatives
                .iter()
                .map(|reading| self.choices_with_limit(reading, index, limit))
                .collect();
            let mut choices = Vec::new();
            let mut seen = HashSet::new();
            // Interleave ranks, so later readings are not crowded out by the
            // candidates of the first reading. Configuration order breaks ties.
            let longest = branches.iter().map(Vec::len).max().unwrap_or(0);
            for rank in 0..longest {
                for branch in &branches {
                    if let Some(choice) = branch.get(rank) {
                        if choices.len() < limit && seen.insert(choice.clone()) {
                            choices.push(choice.clone());
                        }
                    }
                }
            }
            choices
        };
        if candidates.is_empty() {
            candidates.push(reading.clone());
        }
        self.rank_by_mode(&reading, &mut candidates);
        self.segments[index].tail_plans.clear();
        self.segments[index].resegmented = false;
        self.segments[index].candidates_ready = ready;
        self.segments[index].candidates = candidates;
        self.segments[index].trim_candidates(self.settings.conversion.candidates);
        self.segments[index].selected = 0;
        self.segments[index].manual = false;
        self.segments[index].ranked = false;
    }

    pub(super) fn ensure_candidates(&mut self, index: usize) {
        let Some(segment) = self.segments.get(index) else {
            return;
        };
        if segment.candidates_ready || segment.fixed {
            return;
        }
        let preserve = segment.ranked || segment.manual;
        let selected = segment.candidates.get(segment.selected).cloned();
        let was_ranked = segment.ranked;
        let was_manual = segment.manual;
        let unlearned = segment.unlearned.clone();
        self.refresh_segment(index);
        if preserve {
            if let Some(selected) = selected {
                if was_manual {
                    self.prefer(index, selected);
                } else {
                    self.prefer_shown(index, selected);
                }
                if was_ranked {
                    let segment = &mut self.segments[index];
                    let head = segment.candidates.remove(segment.selected);
                    segment.candidates.insert(0, head);
                    segment.selected = 0;
                }
            }
            let segment = &mut self.segments[index];
            segment.ranked = was_ranked;
            segment.manual = was_manual;
            segment.unlearned = unlearned;
        }
    }

    pub(super) fn ensure_resegmented(&mut self, index: usize) {
        let Some(segment) = self.segments.get(index) else {
            return;
        };
        if segment.resegmented {
            return;
        }
        self.segments[index].resegmented = true;
        let end = self.resegment_tail_end(index);
        if end < index + 2 {
            return;
        }
        let Some(dict) = self.settings.wait_dictionary() else {
            return;
        };
        let tail_reading = self.tail_reading(index, end);
        let current_first_reading = self.segments[index].reading.as_str();
        let current_first_len = current_first_reading.chars().count();
        let learned = self.learned();
        let user = self.user_words();
        let before = self.clause_before(index);
        let lexicon = search::Lexicon {
            dict,
            learned: learned.as_deref(),
            user: user.as_deref(),
            before: before.as_ref().map(|(r, s)| (r.as_str(), s.as_str())),
        };
        let offsets: Vec<usize> = tail_reading
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(tail_reading.len()))
            .collect();
        let mut tail_plans = HashMap::new();
        let mut added = Vec::new();
        for path in search::resegment_paths(
            lexicon,
            &tail_reading,
            current_first_len,
            MAX_RESEGMENTS,
            RESEGMENT_MAX_COST_DELTA,
        ) {
            let mut spans: Vec<(usize, usize, String)> = Vec::new();
            for piece in path.pieces {
                if !piece.boundary_before && !spans.is_empty() {
                    let last = spans.last_mut().unwrap();
                    last.1 = piece.end;
                    last.2.push_str(&piece.text);
                } else {
                    spans.push((piece.start, piece.end, piece.text));
                }
            }
            let clauses: Vec<TailClause> = spans
                .into_iter()
                .map(|(start, end, surface)| TailClause {
                    reading: tail_reading[offsets[start]..offsets[end]].to_owned(),
                    surface,
                })
                .collect();
            let Some(first) = clauses.first() else {
                continue;
            };
            let first_surface = first.surface.clone();
            if first.reading == current_first_reading
                || self.mode_omits(&first.reading, &first.reading, &first_surface)
                || self.segments[index].candidates.contains(&first_surface)
                || tail_plans.contains_key(&first_surface)
            {
                continue;
            }
            added.push(first_surface.clone());
            tail_plans.insert(
                first_surface,
                TailPlan {
                    reading: tail_reading.clone(),
                    clauses,
                },
            );
        }
        if added.is_empty() {
            return;
        }
        let segment = &mut self.segments[index];
        segment.tail_plans = tail_plans;
        let min_pos = (segment.selected + 1).min(segment.candidates.len());
        let mut insert_at = segment.candidates.len().min(3).max(min_pos);
        for text in added {
            segment.candidates.insert(insert_at, text);
            insert_at += 1;
        }
        segment.trim_candidates(self.settings.conversion.candidates);
        segment
            .tail_plans
            .retain(|surface, _| segment.candidates.contains(surface));
    }

    pub(super) fn move_focus(&mut self, right: bool) {
        self.apply_resegment(self.focused_segment);
        let index = if right {
            (self.focused_segment + 1..self.segments.len()).find(|i| self.segments[*i].focusable())
        } else {
            (0..self.focused_segment)
                .rev()
                .find(|i| self.segments[*i].focusable())
        };
        if let Some(index) = index {
            // A published list remains stable when returning to its clause.
            // New or resized clauses are already marked unranked.
            self.focused_segment = index;
            self.ensure_candidates(index);
            self.ensure_resegmented(index);
        }
    }

    pub(super) fn resize_segment(&mut self, longer: bool) {
        self.apply_resegment(self.focused_segment);
        let index = self.focused_segment;
        let Some(current) = self.segments[index].editable_source() else {
            return;
        };
        let dict = self.settings.wait_dictionary();
        let prepared = restructure::Prepared::new(&current, dict);
        // The clause after the resized one is searched with the resized clause
        // as its context (registered words and learned pairs), so it is
        // refreshed after it.
        let mut refresh_next = false;
        if longer {
            let Some(next) = self
                .segments
                .get(index + 1)
                .and_then(ConversionSegment::editable_source)
            else {
                return;
            };
            if !joins(&current, &next) {
                return; // merge = false: no clause shared with a neighbour.
            }
            let right = restructure::Prepared::new(&next, dict);
            let Some(split) = (1..=right.len()).find(|&at| right.boundary(at)) else {
                return;
            };
            let mut merged = current;
            merged.extend(right.slice(0, split).unwrap());
            self.segments[index] = source_segment(merged, dict);
            if split == right.len() {
                self.segments.remove(index + 1);
            } else {
                self.segments[index + 1] =
                    source_segment(right.slice(split, right.len()).unwrap(), dict);
                refresh_next = true;
            }
        } else {
            let Some(split) = (1..prepared.len()).rev().find(|&at| prepared.boundary(at)) else {
                return;
            };
            let mut tail = prepared.slice(split, prepared.len()).unwrap();
            self.segments[index] = source_segment(prepared.slice(0, split).unwrap(), dict);
            if let Some(next) = self
                .segments
                .get(index + 1)
                .and_then(ConversionSegment::editable_source)
                .filter(|next| joins(&tail, next))
            {
                tail.extend(next);
                self.segments[index + 1] = source_segment(tail, dict);
            } else {
                self.segments.insert(index + 1, source_segment(tail, dict));
            }
            refresh_next = true;
        }
        self.refresh_segment(index);
        if refresh_next {
            self.refresh_segment(index + 1);
        }
        for j in 0..index {
            self.segments[j].resegmented = false;
        }
        self.ensure_resegmented(index);
        let anchors: Vec<usize> = (0..self.segments.len())
            .filter(|&i| {
                i != index
                    && (!refresh_next || i != index + 1)
                    && !self.segments[i].fixed
                    && self.segments[i].manual
            })
            .collect();
        for anchor in anchors {
            self.sync_symbol_pairs(anchor);
        }
    }

    // F6–F10 while typing: start the conversion as Space does, then apply the
    // command to every clause. The clauses are then edited like any converted
    // text (Enter commits them), and F6–F8 are learned like manual picks.
    fn rewrite_input(&mut self, command: Command) -> bool {
        if !self.execute_command(Command::Convert, &mut String::new()) {
            return false;
        }
        if self.in_conversion() {
            self.apply_to_all_segments(command);
        } else if let Some(input) = self.pending_conversion.clone() {
            // The model's answer has not arrived: finish when it does.
            self.pending_script = Some((input, command));
        }
        true
    }

    // The input is one clause when it is rewritten while typing, however the conversion split it:
    // only text that may not join its neighbours (fixed text) stays apart.
    fn merge_clauses(&mut self) {
        let dict = self.settings.wait_dictionary();
        let mut merged: Vec<ConversionSegment> = Vec::new();
        let mut open: Option<InputText> = None;
        for segment in std::mem::take(&mut self.segments) {
            let source = segment.editable_source().filter(|_| !segment.fixed);
            match (source, open.as_mut()) {
                (Some(source), Some(open)) if joins(open, &source) => open.extend(source),
                (Some(source), _) => {
                    if let Some(done) = open.replace(source) {
                        merged.push(source_segment(done, dict));
                    }
                }
                (None, _) => {
                    if let Some(done) = open.take() {
                        merged.push(source_segment(done, dict));
                    }
                    merged.push(segment);
                }
            }
        }
        if let Some(done) = open {
            merged.push(source_segment(done, dict));
        }
        self.segments = merged;
    }

    fn apply_to_all_segments(&mut self, command: Command) {
        self.merge_clauses();
        for index in 0..self.segments.len() {
            if !self.segments[index].fixed {
                self.focused_segment = index;
                self.execute_command(command, &mut String::new());
            }
        }
        self.focused_segment = self
            .segments
            .iter()
            .position(ConversionSegment::focusable)
            .unwrap_or(0);
        self.ensure_candidates(self.focused_segment);
    }

    pub(super) fn execute_command(&mut self, command: Command, commit: &mut String) -> bool {
        if let Some(applied) = self.mode_command(command, commit) {
            return applied;
        }
        match command {
            Command::Convert if self.ime_enabled && !self.in_conversion() => {
                let mut input = self.kana.clone();
                input.extend(render_input(&self.raw, true, &self.settings));
                if input.is_empty() {
                    return false;
                }
                // Fixed-only input stays editable without a conversion UI.
                if input
                    .0
                    .iter()
                    .all(|run| run.fixed && !run.split && !run.merge)
                {
                    return true;
                }
                let restore = self
                    .conversion_layout
                    .as_ref()
                    .is_some_and(|layout| layout.input == input);
                let ready = restore
                    || self
                        .live_preview
                        .as_ref()
                        .is_some_and(|preview| preview.input == input);
                if !ready && self.settings.has_dictionary() {
                    // Finalize the incomplete tail, then await this exact revision
                    // asynchronously. Never block TSF or construct fallback clauses.
                    let again = self.pending_conversion.as_ref() == Some(&input);
                    self.kana = input.clone();
                    self.raw.clear();
                    // Asked again with no answer yet (the model still loading, slow or stuck):
                    // the dictionary converts now, so the text is not left unconverted.
                    if again && self.settings.dictionary_ready() {
                        self.neural.stop_waiting("dictionary", &self.settings);
                        let runs = neural::dictionary_runs(&self.settings, input.clone());
                        self.apply_live(input, runs);
                        return true;
                    }
                    self.neural.wait(&self.settings, input.text().chars().count());
                    self.pending_conversion = Some(input);
                    self.pending_script = None;
                    self.sync_neural();
                    return true;
                }
                self.pending_conversion = None;
                let preview = if restore {
                    self.conversion_layout.take()
                } else {
                    self.live_preview
                        .take()
                        .filter(|preview| preview.input == input)
                };
                let adopting = !restore && preview.is_some();
                self.segments = preview.map_or_else(
                    || {
                        let dict = self.settings.wait_dictionary();
                        restructure::groups(input)
                            .into_iter()
                            .map(|group| source_segment(group, dict))
                            .collect()
                    },
                    |preview| preview.segments,
                );
                self.focused_segment = self
                    .segments
                    .iter()
                    .position(ConversionSegment::focusable)
                    .unwrap();
                for index in 0..self.segments.len() {
                    if adopting {
                        if index == self.focused_segment {
                            let selected = self.segments[index].candidates
                                [self.segments[index].selected]
                                .clone();
                            self.refresh_segment(index);
                            self.prefer_shown(index, selected);
                            // The live conversion already chose this head with the model;
                            // the others stay in dictionary order, so show them at once.
                            let segment = &mut self.segments[index];
                            let head = segment.candidates.remove(segment.selected);
                            segment.candidates.insert(0, head);
                            segment.selected = 0;
                            segment.ranked = true;
                            if segment.candidates[0] != segment.reading {
                                self.sync_symbol_pairs(index);
                            }
                        } else {
                            let segment = &mut self.segments[index];
                            segment.ranked = true;
                            segment.resegmented = false;
                            if !segment.fixed && segment.candidates[0] != segment.reading {
                                self.sync_symbol_pairs(index);
                            }
                        }
                    } else if index == self.focused_segment {
                        self.refresh_segment(index);
                    } else {
                        self.refresh_segment_with_limit(index, Some(2));
                    }
                }
                self.ensure_resegmented(self.focused_segment);
            }
            Command::CandidateNext
                if self.in_conversion() && self.segments[self.focused_segment].focusable() =>
            {
                let segment = &mut self.segments[self.focused_segment];
                segment.selected = (segment.selected + 1) % segment.candidates.len();
                segment.manual = true;
                self.sync_symbol_pairs(self.focused_segment);
            }
            Command::CandidatePrev
                if self.in_conversion() && self.segments[self.focused_segment].focusable() =>
            {
                let segment = &mut self.segments[self.focused_segment];
                segment.selected =
                    (segment.selected + segment.candidates.len() - 1) % segment.candidates.len();
                segment.manual = true;
                self.sync_symbol_pairs(self.focused_segment);
            }
            Command::Candidate(place)
                if self.in_conversion() && self.segments[self.focused_segment].focusable() =>
            {
                let segment = &mut self.segments[self.focused_segment];
                let at = crate::candidates::place_on_page(segment.selected, place);
                // No candidate there: the key does what it does without this command.
                if at >= segment.candidates.len() {
                    return false;
                }
                segment.selected = at;
                segment.manual = true;
                self.sync_symbol_pairs(self.focused_segment);
            }
            Command::SegmentShorter if self.in_conversion() => self.resize_segment(false),
            Command::SegmentLonger if self.in_conversion() => self.resize_segment(true),
            Command::FocusPrev if self.in_conversion() => self.move_focus(false),
            Command::FocusNext if self.in_conversion() => self.move_focus(true),
            Command::DeleteChar if !self.in_conversion() => {
                if let Some(raw) = self.raw_without_last_character() {
                    self.raw = raw;
                    return true;
                }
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
                self.discard();
            }
            Command::ImeOff if self.ime_enabled => {
                self.discard();
                self.ime_enabled = false;
            }
            Command::ImeOn if !self.ime_enabled && !self.in_conversion() => {
                self.ime_enabled = true;
                self.settings.preload_async();
                self.neural.warm_up(&self.settings);
            }
            Command::Katakana | Command::Hiragana
                if self.in_conversion() && !self.segments[self.focused_segment].fixed =>
            {
                self.apply_resegment(self.focused_segment);
                let segment = &self.segments[self.focused_segment];
                let hiragana = command == Command::Hiragana;
                let kana = segment.source.as_ref().map_or_else(
                    || kana_text(&segment.reading, hiragana),
                    |source| {
                        source
                            .0
                            .iter()
                            .map(|run| {
                                if run.fixed {
                                    run.text.clone()
                                } else {
                                    kana_text(&run.text, hiragana)
                                }
                            })
                            .collect()
                    },
                );
                self.prefer(self.focused_segment, kana);
                self.segments[self.focused_segment].manual = true;
                self.sync_symbol_pairs(self.focused_segment);
            }
            Command::HalfKatakana
                if self.in_conversion() && !self.segments[self.focused_segment].fixed =>
            {
                self.apply_resegment(self.focused_segment);
                let segment = &self.segments[self.focused_segment];
                let kana = segment.source.as_ref().map_or_else(
                    || half_katakana(&kana_text(&segment.reading, false)),
                    |source| {
                        source
                            .0
                            .iter()
                            .map(|run| {
                                if run.fixed {
                                    run.text.clone()
                                } else {
                                    half_katakana(&kana_text(&run.text, false))
                                }
                            })
                            .collect()
                    },
                );
                self.prefer(self.focused_segment, kana);
                self.segments[self.focused_segment].manual = true;
                self.sync_symbol_pairs(self.focused_segment);
            }
            Command::Alphabet | Command::HalfAlphabet if self.in_conversion() => {
                self.apply_resegment(self.focused_segment);
                let Some(romaji) = self.segment_romaji(self.focused_segment) else {
                    return false;
                };
                let forms = alphabet_forms(&romaji, command == Command::HalfAlphabet);
                let segment = &self.segments[self.focused_segment];
                let current = &segment.candidates[segment.selected];
                let next = forms
                    .iter()
                    .position(|form| form == current)
                    .map_or(0, |at| (at + 1) % forms.len());
                let text = forms[next].clone();
                self.prefer(self.focused_segment, text.clone());
                let segment = &mut self.segments[self.focused_segment];
                segment.manual = true;
                segment.unlearned = Some(text);
                self.sync_symbol_pairs(self.focused_segment);
            }
            Command::Katakana
            | Command::Hiragana
            | Command::HalfKatakana
            | Command::Alphabet
            | Command::HalfAlphabet
                if self.ime_enabled && !self.in_conversion() =>
            {
                return self.rewrite_input(command);
            }
            Command::Commit => {
                if !self.in_conversion() && self.raw.is_empty() && self.kana.is_empty() {
                    return false;
                }
                commit.push_str(&self.finish());
            }
            Command::ForgetCandidate
                if self.in_conversion() && self.segments[self.focused_segment].focusable() =>
            {
                self.apply_resegment(self.focused_segment);
                let Some(store) = self.settings.learning.clone() else {
                    return false;
                };
                let segment = &self.segments[self.focused_segment];
                let surface = segment.candidates[segment.selected].clone();
                if let Err(error) = store.forget(&segment.reading, &surface) {
                    last_error(&error);
                }
                // The candidate list and selection stay as published.
                self.segments[self.focused_segment].unlearned = Some(surface);
            }
            Command::RegisterWord if self.ime_enabled => {
                if self.in_conversion() {
                    self.apply_resegment(self.focused_segment);
                }
                let idle = !self.in_conversion() && self.raw.is_empty() && self.kana.is_empty();
                self.registration = Some(if idle {
                    self.recent_commit.clone().unwrap_or_default()
                } else {
                    self.registration_draft(false)
                });
            }
            Command::ForgetLast if self.ime_enabled => {
                let Some(store) = self.settings.learning.clone() else {
                    return false;
                };
                let commit = match store.last_commit() {
                    Ok(Some(commit)) => commit,
                    Ok(None) => return false,
                    Err(error) => {
                        last_error(&error);
                        return false;
                    }
                };
                let mut shown: String = commit.surface.chars().take(30).collect();
                if commit.surface.chars().count() > 30 {
                    shown.push('…');
                }
                let question = format!("直前の学習「{shown}」を削除しますか？").replace('\0', "");
                let message = format!("{question}  Enter / Y: 削除  他のキー: やめる");
                self.confirm = Some(Confirm {
                    id: commit.id,
                    message: CString::new(message).unwrap_or_default(),
                    question: CString::new(question).unwrap_or_default(),
                });
            }
            Command::ModifiersPass => self.keyboard.hold_modifiers = false,
            Command::ModifiersHold => self.keyboard.hold_modifiers = true,
            Command::Cancel if self.in_conversion() => {
                self.conversion_layout = Some(LivePreview {
                    input: self.live_input().0,
                    segments: self.segments.clone(),
                });
                self.clear_conversion();
                self.live_preview = None;
                self.pending_conversion = None;
                self.neural.submit(&self.settings, None);
            }
            Command::Cancel if self.live_preview.is_some() || self.pending_conversion.is_some() => {
                self.pending_conversion = None;
                self.live_preview = None;
                // Start a fresh live revision even when the reading is unchanged.
                self.neural.submit(&self.settings, None);
            }
            _ => return false,
        }
        true
    }
}
