//! Kanji typed without a reading (`insert("速")`, a romaji rule that writes kanji).
//! The reading stays the typed text, such as 速こうで, so learning and forgetting use
//! it as they use kana. Dictionary words are found under any reading the kanji has
//! (そっこうで) and keep the kanji where it was typed.
use crate::dictionary::{Dictionary, Word};
use crate::input::with_mark;
use crate::search::{self, Piece};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

/// Kanji one word may take from the typed text: each one multiplies the readings
/// to try.
const MAX_KANJI: usize = 2;
/// Looked-up texts kept; the cache starts over when it is full.
const CACHE_LIMIT: usize = 4096;

pub(crate) fn is_kanji(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}'
    )
}

pub(crate) fn has_kanji(text: &str) -> bool {
    text.chars().any(is_kanji)
}

/// Typed text cut at its kanji: `runs[i]` comes before `kanji[i]`, and the last
/// run after all of them.
struct Pattern<'a> {
    runs: Vec<&'a str>,
    kanji: Vec<char>,
}

impl<'a> Pattern<'a> {
    /// `None` without kanji, or with more than `MAX_KANJI`.
    fn new(text: &'a str) -> Option<Self> {
        let mut runs = Vec::new();
        let mut kanji = Vec::new();
        let mut from = 0;
        for (at, ch) in text.char_indices() {
            if is_kanji(ch) {
                if kanji.len() == MAX_KANJI {
                    return None;
                }
                runs.push(&text[from..at]);
                kanji.push(ch);
                from = at + ch.len_utf8();
            }
        }
        runs.push(&text[from..]);
        (!kanji.is_empty()).then_some(Self { runs, kanji })
    }

    /// Whether `surface` keeps every kanji in its place and writes the kana
    /// between them.
    fn fits(&self, surface: &str) -> bool {
        fits(&self.runs, &self.kanji, surface)
    }
}

fn fits(runs: &[&str], kanji: &[char], surface: &str) -> bool {
    let run = runs[0];
    let Some(&first) = kanji.first() else {
        return writes(surface, run);
    };
    surface.match_indices(first).any(|(at, found)| {
        writes(&surface[..at], run)
            && fits(&runs[1..], &kanji[1..], &surface[at + found.len()..])
    })
}

// Whether `surface` writes the typed `run`. Kana alone are the typed ones. With
// kanji, the kana at both ends are still the typed ones (上る is not 上がる), and
// nothing is left out or added.
fn writes(surface: &str, run: &str) -> bool {
    let plain = |ch| hiragana(ch).unwrap_or(ch);
    let surface: Vec<char> = surface.chars().map(plain).collect();
    let run: Vec<char> = run.chars().map(plain).collect();
    let kana = |ch: &&char| matches!(**ch, 'ぁ'..='ゔ' | 'ー');
    let head = surface.iter().take_while(kana).count();
    if head == surface.len() {
        return surface == run;
    }
    let tail = surface.iter().rev().take_while(kana).count();
    surface.len() <= run.len()
        && run.starts_with(&surface[..head])
        && run.ends_with(&surface[surface.len() - tail..])
}

fn hiragana(ch: char) -> Option<char> {
    match ch {
        'ぁ'..='ゖ' | 'ー' => Some(ch),
        'ァ'..='ヶ' => char::from_u32(ch as u32 - 0x60),
        _ => None,
    }
}

// The reading a word of one kanji and kana gives its kanji: 生きる (いきる) → 生, い.
fn own_reading<'a>(reading: &'a str, surface: &str) -> Option<(char, &'a str)> {
    let mut found = surface.char_indices().filter(|&(_, ch)| is_kanji(ch));
    let (at, kanji) = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let mut rest = reading;
    for ch in surface[..at].chars() {
        rest = rest.strip_prefix(hiragana(ch)?)?;
    }
    for ch in surface[at + kanji.len_utf8()..].chars().rev() {
        rest = rest.strip_suffix(hiragana(ch)?)?;
    }
    (!rest.is_empty() && rest.chars().all(|ch| hiragana(ch) == Some(ch))).then_some((kanji, rest))
}

// The forms a reading takes inside compounds: そく → そっ, かみ → がみ, はつ → ぱっ.
fn forms(reading: &str) -> Vec<String> {
    let mut forms = vec![reading.to_owned()];
    let mut chars = reading.chars();
    if let Some(last) = chars.next_back() {
        if !chars.as_str().is_empty() && matches!(last, 'く' | 'つ' | 'ち' | 'き') {
            forms.push(format!("{}っ", chars.as_str()));
        }
    }
    if let Some(start) = reading.strip_suffix("じゅう") {
        forms.push(format!("{start}じゅっ"));
        forms.push(format!("{start}じっ"));
    }
    for index in 0..forms.len() {
        let mut chars = forms[index].chars();
        let Some(first) = chars.next() else {
            continue;
        };
        let rest = chars.as_str().to_owned();
        for mark in ['\u{309b}', '\u{309c}'] {
            if let Some(marked) = with_mark(first, mark) {
                forms.push(format!("{marked}{rest}"));
            }
        }
    }
    forms
}

#[derive(Debug, Default)]
struct Readings {
    kanji: HashMap<char, Vec<Box<str>>>,
    /// Readings of the words kept in memory, sorted, to find prefixes.
    memory: Vec<Box<str>>,
}

impl Readings {
    fn new(dict: &Dictionary) -> Self {
        let mut found: HashMap<char, BTreeSet<Box<str>>> = HashMap::new();
        dict.for_each_surface(|reading, surface| {
            if let Some((kanji, own)) = own_reading(reading, surface) {
                let readings = found.entry(kanji).or_default();
                if !readings.contains(own) {
                    readings.insert(own.into());
                }
            }
        });
        let kanji: HashMap<char, Vec<Box<str>>> = found
            .into_iter()
            .map(|(kanji, readings)| {
                let all: BTreeSet<Box<str>> = readings
                    .iter()
                    .flat_map(|reading| forms(reading))
                    .map(Into::into)
                    .collect();
                (kanji, all.into_iter().collect())
            })
            .collect();
        let mut memory: Vec<Box<str>> = dict.words.keys().map(|key| key.as_str().into()).collect();
        memory.sort_unstable();
        Self { kanji, memory }
    }

    fn of(&self, kanji: char) -> &[Box<str>] {
        self.kanji.get(&kanji).map_or(&[], Vec::as_slice)
    }

    fn starts(&self, dict: &Dictionary, prefix: &str) -> bool {
        let at = self.memory.partition_point(|key| &**key < prefix);
        self.memory
            .get(at)
            .is_some_and(|key| key.starts_with(prefix))
            || dict.shard_has_prefix(prefix)
    }

    // Calls `found` with every way to read the pattern that may begin a word.
    // `head` ends with the run before the kanji numbered `at`.
    fn spell(
        &self,
        dict: &Dictionary,
        pattern: &Pattern<'_>,
        at: usize,
        head: &mut String,
        found: &mut dyn FnMut(&str),
    ) {
        let Some(&kanji) = pattern.kanji.get(at) else {
            found(head);
            return;
        };
        if !self.starts(dict, head) {
            return;
        }
        for reading in self.of(kanji) {
            let length = head.len();
            head.push_str(reading);
            head.push_str(pattern.runs[at + 1]);
            if head.len() <= dict.max_reading {
                self.spell(dict, pattern, at + 1, head, found);
            }
            head.truncate(length);
        }
    }

    // Whether `spoken` is one way to read the pattern.
    fn reads(&self, pattern: &Pattern<'_>, at: usize, spoken: &str) -> bool {
        let Some(rest) = spoken.strip_prefix(pattern.runs[at]) else {
            return false;
        };
        match pattern.kanji.get(at) {
            None => rest.is_empty(),
            Some(&kanji) => self.of(kanji).iter().any(|reading| {
                rest.strip_prefix(&**reading)
                    .is_some_and(|rest| self.reads(pattern, at + 1, rest))
            }),
        }
    }
}

/// A dictionary word found for typed text with kanji.
#[derive(Debug)]
pub(crate) struct Spelled {
    pub word: Word,
    /// The kana reading it was found under.
    pub reading: Box<str>,
}

/// A dictionary's readings of single kanji, made when kanji is first typed.
#[derive(Debug, Default)]
pub(crate) struct Table {
    readings: OnceLock<Readings>,
    found: Mutex<HashMap<String, Arc<[Spelled]>>>,
}

impl Table {
    fn readings(&self, dict: &Dictionary) -> &Readings {
        self.readings.get_or_init(|| Readings::new(dict))
    }

    /// The words of `dict` that read `text` with each kanji kept.
    pub(crate) fn words(&self, dict: &Dictionary, text: &str) -> Arc<[Spelled]> {
        let Some(pattern) = Pattern::new(text) else {
            return Arc::from([]);
        };
        if let Some(words) = self.found.lock().expect("kanji cache").get(text) {
            return words.clone();
        }
        let readings = self.readings(dict);
        let mut words = Vec::new();
        let mut head = pattern.runs[0].to_owned();
        readings.spell(dict, &pattern, 0, &mut head, &mut |spoken| {
            words.extend(
                dict.typed_words(spoken)
                    .iter()
                    .filter(|word| pattern.fits(&word.surface))
                    .map(|word| Spelled {
                        word: word.clone(),
                        reading: spoken.into(),
                    }),
            );
        });
        let words: Arc<[Spelled]> = words.into();
        let mut found = self.found.lock().expect("kanji cache");
        if found.len() >= CACHE_LIMIT {
            found.clear();
        }
        found.insert(text.to_owned(), words.clone());
        words
    }

    /// Whether `surface` under the reading `spoken` is a word for the typed `text`.
    pub(crate) fn matches(
        &self,
        dict: &Dictionary,
        text: &str,
        spoken: &str,
        surface: &str,
    ) -> bool {
        Pattern::new(text).is_some_and(|pattern| {
            pattern.fits(surface) && self.readings(dict).reads(&pattern, 0, spoken)
        })
    }
}

/// `reading` as it is said along a dictionary path: each kanji replaced by the
/// reading the path's word gives it. Without kanji it is `reading` itself.
pub(crate) fn spoken<'a>(dict: &Dictionary, reading: &'a str, pieces: &[Piece]) -> Cow<'a, str> {
    if !has_kanji(reading) {
        return reading.into();
    }
    let chars: Vec<char> = reading.chars().collect();
    let mut spoken = String::new();
    for piece in pieces {
        let text: String = chars.iter().take(piece.end).skip(piece.start).collect();
        spoken.push_str(&said(dict, &text, piece));
    }
    spoken.into()
}

fn said(dict: &Dictionary, text: &str, piece: &Piece) -> String {
    if !has_kanji(text) {
        return text.to_owned();
    }
    let words = dict.kanji_words(text);
    let word = words
        .iter()
        .filter(|spelled| spelled.word.surface == piece.text)
        .min_by_key(|spelled| {
            let word = &spelled.word;
            (
                word.left != piece.left || word.right != piece.right,
                word.cost,
            )
        });
    if let Some(spelled) = word {
        return spelled.reading.to_string();
    }
    // A learned clause is one piece but several words.
    match search::exact_path(dict, text, &piece.text) {
        Some(path) if path.pieces.len() > 1 => spoken(dict, text, &path.pieces).into_owned(),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fits(text: &str, surface: &str) -> bool {
        Pattern::new(text).unwrap().fits(surface)
    }

    #[test]
    fn kanji_stay_where_they_were_typed() {
        assert!(fits("速こうで", "速攻で"));
        assert!(fits("こう速どうろ", "高速道路"));
        assert!(fits("速く行く", "速く行く"));
        assert!(!fits("高生", "高校生"));
        assert!(!fits("速こうで", "即攻で"));
        assert!(!fits("こう速", "速")); // typed kana is not left out
        assert!(!fits("速こう", "速"));
        assert!(!fits("速", "速い")); // and none is added around the kanji
        assert!(!fits("せん生", "生線"));
        assert!(fits("上る", "上る"));
        assert!(!fits("上る", "上がる")); // 送り仮名 is what was typed
        assert!(!fits("上るさか", "上がる坂"));
        assert!(fits("生びーる", "生ビール"));
        assert!(fits("行きさき", "行き先"));
        assert!(Pattern::new("かな").is_none());
        assert!(Pattern::new("一二三").is_none());
    }

    #[test]
    fn a_word_of_one_kanji_and_kana_gives_the_kanji_a_reading() {
        assert_eq!(own_reading("いきる", "生きる"), Some(('生', "い")));
        assert_eq!(own_reading("そく", "速"), Some(('速', "そく")));
        assert_eq!(own_reading("おかね", "お金"), Some(('金', "かね")));
        assert_eq!(own_reading("まどがらす", "窓ガラス"), Some(('窓', "まど")));
        assert_eq!(own_reading("こうそく", "高速"), None);
        assert_eq!(own_reading("いき", "生き物"), None);
        assert!(forms("そく").contains(&"そっ".to_owned()));
        assert!(forms("はつ").contains(&"ぱっ".to_owned()));
        assert!(forms("かみ").contains(&"がみ".to_owned()));
        assert!(forms("じゅう").contains(&"じゅっ".to_owned()));
    }
}
