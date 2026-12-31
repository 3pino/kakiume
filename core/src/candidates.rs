//! What the candidate window shows beside each candidate, and the pages `candidate_1`.. count in.

use crate::config::{self, Chord, Command, Context};
use crate::KakiumeContext;

/// The candidates on one page of the window (`KAKIUME_CANDIDATE_PAGE` in kakiume.h).
pub(crate) const PAGE: usize = 10;

/// The index of the `place`th (from 1) candidate of the page that shows `selected`.
pub(crate) fn place_on_page(selected: usize, place: u8) -> usize {
    selected / PAGE * PAGE + usize::from(place).saturating_sub(1)
}

/// 「半」 for half-width katakana and for text of ASCII only, 「全」 for full-width letters and digits
/// and for text of full-width ASCII forms only; nothing for other candidates.
pub(crate) fn width_mark(text: &str) -> &'static str {
    let all = |range: std::ops::RangeInclusive<char>| {
        !text.is_empty() && text.chars().all(|c| range.contains(&c))
    };
    if text.chars().any(|c| ('\u{ff61}'..='\u{ff9f}').contains(&c)) || all(' '..='~') {
        "半"
    } else if text
        .chars()
        .any(|c| matches!(c, '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ'))
        || all('\u{ff01}'..='\u{ff5e}')
    {
        "全"
    } else {
        ""
    }
}

// The key as it is typed (`1`, `;`), or its name in bindings.tsv (`F1`, `Ctrl`).
fn key_label(key: u32) -> String {
    char::from_u32(key)
        .filter(char::is_ascii_graphic)
        .map_or_else(|| config::key_name(key), String::from)
}

fn keys_label(keys: &[Chord]) -> String {
    let stroke = |chord: &Chord| {
        chord
            .groups
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|&key| key_label(key))
                    .collect::<Vec<_>>()
                    .join("+")
            })
            .collect::<Vec<_>>()
            .join(">")
    };
    keys.iter().map(stroke).collect::<Vec<_>>().join(" ")
}

// A key that types a character: one printable key, alone or with Shift.
fn types_text(chord: &Chord) -> bool {
    let shift = [config::SHIFT_KEY, config::LSHIFT_KEY, config::RSHIFT_KEY];
    let mut others = chord
        .groups
        .iter()
        .flatten()
        .filter(|&key| !shift.contains(key));
    matches!((others.next(), others.next()), (Some(&key), None) if key < 127)
}

impl KakiumeContext {
    // The shortest assignment of `command` in `context` among those `usable` takes.
    fn assigned_key(
        &self,
        command: Command,
        context: Context,
        usable: impl Fn(&Chord) -> bool,
    ) -> Option<String> {
        let size = |chord: &Chord| chord.groups.iter().map(Vec::len).sum::<usize>();
        let single = self
            .settings
            .bindings
            .iter()
            .filter(|((chord, at), bound)| *at == context && **bound == command && usable(chord))
            .map(|((chord, _), _)| chord)
            .min_by_key(|chord| (size(chord), chord.groups.clone()));
        if let Some(chord) = single {
            return Some(keys_label(std::slice::from_ref(chord)));
        }
        self.settings
            .binding_sequences
            .iter()
            .filter(|((keys, at), bound)| {
                *at == context && **bound == command && keys.iter().all(&usable)
            })
            .map(|((keys, _), _)| keys_label(keys))
            .min()
    }

    /// The key that selects each place of the shown page: what `candidate_1`.. is assigned to, as
    /// it works now; empty where nothing is assigned.
    pub(crate) fn candidate_keys(&self) -> [String; PAGE] {
        std::array::from_fn(|index| {
            let command = Command::Candidate(index as u8 + 1);
            let key = match self.context() {
                Context::Conversion => self.assigned_key(command, Context::Conversion, |_| true),
                // A dictionary mode lists candidates while typing: the keys which type text go
                // into the reading, the others work as they do in the list.
                Context::Input if self.table_listing() => self
                    .assigned_key(command, Context::Input, |_| true)
                    .or_else(|| {
                        self.assigned_key(command, Context::Conversion, |chord| !types_text(chord))
                    }),
                _ => None,
            };
            key.unwrap_or_default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KakiumeKeyEvent, Output, KEY_DOWN, KEY_UP};
    use std::sync::Arc;

    const BASE: &str = "input Space convert\ninput Enter commit\nconversion Space candidate_next\nconversion Enter commit\n";

    fn tap(c: &mut KakiumeContext, key: u8) -> Output {
        let event = |kind| KakiumeKeyEvent {
            kind,
            codepoint: u32::from(key),
            modifiers: 0,
        };
        let pressed = c.handle(&event(KEY_DOWN));
        let released = c.handle(&event(KEY_UP));
        Output {
            commit: pressed.commit + &released.commit,
            ..released
        }
    }
    // か, converted, with these assignments besides the basic ones.
    fn converting(assignments: &str) -> (KakiumeContext, Output) {
        let mut settings = config::test_settings().unwrap();
        let table = crate::bindings_tsv::load(&format!("{BASE}{assignments}"), "test bindings").unwrap();
        (settings.bindings, settings.binding_sequences) = (table.bindings, table.sequences);
        let mut c = KakiumeContext::with_settings(Arc::new(settings));
        tap(&mut c, b'K');
        tap(&mut c, b'A');
        tap(&mut c, b' ');
        assert!(c.in_conversion());
        // Without a dictionary the clause has its reading alone.
        c.segments[0].candidates = ["か", "蚊", "カ"].map(String::from).to_vec();
        let out = c.output(true, String::new());
        (c, out)
    }

    #[test]
    fn any_assigned_key_picks_a_candidate_and_is_shown() {
        let (mut c, out) = converting(
            "conversion S candidate_2\nconversion A candidate_1\nconversion N0 candidate_10\n",
        );
        assert_eq!(out.reading, "か");
        assert_eq!(out.notes.len(), out.candidates.len());
        // The third place keeps its standard key.
        assert_eq!(out.keys[..3], ["A", "S", "3"]);
        assert_eq!(out.keys[9], "0");
        let out = tap(&mut c, b'S');
        assert_eq!((out.selected, out.commit.as_str()), (1, ""));
        let out = tap(&mut c, b'A');
        assert_eq!((out.selected, out.commit.as_str()), (0, ""));
        // No tenth candidate: the key does what it does without the assignment.
        let out = tap(&mut c, b'0');
        assert!(!c.in_conversion() && !out.commit.is_empty());
        assert!(format!("{}{}", out.commit, out.preedit).ends_with('0'));
    }

    #[test]
    fn places_with_no_key_show_none_and_digits_are_typed() {
        let none: String = (1..=10).map(|n| format!("#+ conversion - candidate_{n}\n")).collect();
        let (mut c, out) = converting(&none);
        assert!(out.keys.iter().all(String::is_empty));
        let out = tap(&mut c, b'2');
        assert!(format!("{}{}", out.commit, out.preedit).ends_with('2'));
    }

    #[test]
    fn width_marks() {
        for text in ["ｶﾀｶﾅ", "ｶｷｳﾒで", "Kakiume", "｢", "[", "?"] {
            assert_eq!(width_mark(text), "半", "{text}");
        }
        for text in ["ｋａｋｉ", "２０２６年", "［", "？"] {
            assert_eq!(width_mark(text), "全", "{text}");
        }
        for text in ["カタカナ", "漢字", "「", "Kakiumeで", "なに？", "σ", ""] {
            assert_eq!(width_mark(text), "", "{text}");
        }
    }

    #[test]
    fn places_count_from_the_shown_page() {
        assert_eq!(place_on_page(0, 1), 0);
        assert_eq!(place_on_page(9, 10), 9);
        assert_eq!(place_on_page(13, 1), 10);
        assert_eq!(place_on_page(13, 3), 12);
    }
}
