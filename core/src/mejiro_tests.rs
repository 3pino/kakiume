//! examples/mejiro.lua as a keyevent script, driven through physical key events.
use super::*;
use crate::config::{self, KeyScript};

fn context() -> KakiumeContext {
    let mut s = config::test_settings().unwrap();
    let def = KeyScript {
        source: Arc::from(include_bytes!("../../examples/mejiro.lua").as_slice()),
        source_name: "examples/mejiro.lua".into(),
    };
    let vm = keyscript::Runtime::load(&def).unwrap();
    (s.bindings, s.binding_sequences) = bindings_tsv::parse(
        include_str!("../../examples/mejiro-bindings.tsv"),
        "examples/mejiro-bindings.tsv",
    )
    .unwrap();
    s.passthrough = vm.passthrough().unwrap().clone();
    s.ignore = vm.ignore().unwrap().clone();
    s.trigger_on_press = false;
    s.key_script = Some(def);
    KakiumeContext::with_settings(Arc::new(s))
}
fn down(c: &mut KakiumeContext, code: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: code,
        modifiers: 0,
    })
}
fn up(c: &mut KakiumeContext, code: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: code,
        modifiers: 0,
    })
}
fn ch(c: char) -> u32 {
    c as u32
}
// Physical keys of the layout, named by role.
fn left(roles: &str) -> Vec<u32> {
    roles
        .chars()
        .map(|r| match r {
            'T' => ch('W'),
            'Y' => ch('E'),
            'I' => ch('R'),
            'S' => ch('L'),
            'K' => ch('S'),
            'N' => ch('A'),
            'A' => ch('T'),
            'U' => ch('G'),
            'n' => ch('B'),
            't' => config::ESCAPE_KEY,
            'k' => ch(' '),
            'l' => ch('Q'),
            _ => panic!("role {r}"),
        })
        .collect()
}
fn right(roles: &str) -> Vec<u32> {
    roles
        .chars()
        .map(|r| match r {
            'I' => ch('U'),
            'Y' => ch('I'),
            'T' => ch('D'),
            'U' => ch('H'),
            'A' => ch('N'),
            'N' => ch('O'),
            'K' => ch('C'),
            'S' => ch('Y'),
            'n' => ch('F'),
            'k' => config::ENTER_KEY,
            't' => config::BACKSPACE_KEY,
            'l' => ch('J'),
            _ => panic!("role {r}"),
        })
        .collect()
}
// Press in the given order, then release in the same order.
fn chord(c: &mut KakiumeContext, codes: &[u32]) -> Output {
    for code in codes {
        assert!(down(c, *code).consumed, "press {code:#x} must be consumed");
    }
    let mut last = up(c, codes[0]);
    for code in &codes[1..] {
        last = up(c, *code);
    }
    last
}
fn typed(l: &str, r: &str) -> String {
    let mut c = context();
    chord(&mut c, &[left(l), right(r)].concat());
    c.preedit()
}
fn typed_in_order(keys: &[u32]) -> String {
    let mut c = context();
    chord(&mut c, keys);
    c.preedit()
}

#[test]
fn a_chord_fires_on_the_first_release_with_every_held_key() {
    let mut c = context();
    assert_eq!(down(&mut c, ch('S')).preedit, "");
    down(&mut c, ch('T'));
    assert_eq!(c.preedit(), "");
    // The first key pressed, not the last, is released first.
    assert_eq!(up(&mut c, ch('S')).preedit, "か");
    // Releasing the other adds nothing.
    up(&mut c, ch('T'));
    assert_eq!(c.preedit(), "か");
}

#[test]
fn consonant_rows_and_vowels_follow_the_tables() {
    assert_eq!(typed("KA", ""), "か");
    assert_eq!(typed("KI", ""), "き");
    assert_eq!(typed("KIA", ""), "け");
    assert_eq!(typed("KAU", ""), "こ");
    assert_eq!(typed("A", ""), "あ");
    assert_eq!(typed("TKIA", ""), "へ");
    assert_eq!(typed("SKNIA", ""), "め");
    assert_eq!(typed("SKNAU", ""), "も");
    assert_eq!(typed("STA", ""), "ら");
    assert_eq!(typed("KNA", ""), "が");
    assert_eq!(typed("NSA", ""), "ざ");
    assert_eq!(typed("TNA", ""), "だ");
    assert_eq!(typed("TKNA", ""), "ば");
    assert_eq!(typed("STKA", ""), "ぱ");
    assert_eq!(typed("STKNA", ""), "ふぁ");
    assert_eq!(typed("STNA", ""), "ぁ");
    assert_eq!(typed("SKA", ""), "わ");
    // The letters of a hand are an unordered set.
    assert_eq!(typed("AK", ""), "か");
    assert_eq!(typed("UAK", ""), "こ");
    // The right hand alone, with only consonants and vowels, is not text.
    assert_eq!(typed("", "KA"), "");
}

#[test]
fn vowel_combinations() {
    assert_eq!(typed("KYA", ""), "きゃ");
    assert_eq!(typed("KYU", ""), "きゅ");
    assert_eq!(typed("KYAU", ""), "きょ");
    assert_eq!(typed("KY", ""), "かい");
    assert_eq!(typed("KYIA", ""), "けい");
    assert_eq!(typed("KIU", ""), "くい");
    assert_eq!(typed("KYI", ""), "きょう");
    assert_eq!(typed("KYIU", ""), "きゅう");
    assert_eq!(typed("KIAU", ""), "こう");
    assert_eq!(typed("KYIAU", ""), "くう");
    assert_eq!(typed("YA", ""), "や");
    assert_eq!(typed("Y", ""), "あい");
}

#[test]
fn exceptional_kana() {
    assert_eq!(typed("STKNU", ""), "ヴ");
    assert_eq!(typed("STKNYA", ""), "ふゃ");
    assert_eq!(typed("STKNIU", ""), "てゅ");
    assert_eq!(typed("STKNYIU", ""), "ヴゅ");
    assert_eq!(typed("SKU", ""), "ゎ");
    assert_eq!(typed("SKYA", ""), "ゐ");
    assert_eq!(typed("SKYU", ""), "いう");
    assert_eq!(typed("SKYAU", ""), "ゑ");
    assert_eq!(typed("SKIU", ""), "うい");
    assert_eq!(typed("SKYIU", ""), "うう");
    assert_eq!(typed("TNU", ""), "づ");
    assert_eq!(typed("TNYA", ""), "てぃ");
    assert_eq!(typed("TNYU", ""), "でゅ");
    assert_eq!(typed("TNYAU", ""), "でぃ");
    assert_eq!(typed("TNIU", ""), "とぅ");
    assert_eq!(typed("TNYIU", ""), "どぅ");
}

#[test]
fn extra_sounds_follow_their_kana_whatever_the_press_order() {
    assert_eq!(typed("KAn", ""), "かん");
    assert_eq!(typed("KAt", ""), "かつ");
    assert_eq!(typed("KAk", ""), "かく");
    assert_eq!(typed("KAnt", ""), "かち");
    assert_eq!(typed("KAtk", ""), "かき");
    assert_eq!(typed("KAntk", ""), "かっ");
    assert_eq!(typed("nKA", ""), "かん");
    assert_eq!(typed("ntKA", ""), "かち");
    assert_eq!(typed("KnA", ""), "かん");
    // A hand is kana + extra sound; the left hand comes first.
    assert_eq!(typed("KA", "n"), "かん");
    assert_eq!(typed("n", "KA"), "んか");
    assert_eq!(typed_in_order(&[right("n"), left("KA")].concat()), "かん");
    assert_eq!(typed_in_order(&[left("KA"), right("n")].concat()), "かん");
    assert_eq!(typed_in_order(&[right("KA"), left("n")].concat()), "んか");
    assert_eq!(typed_in_order(&[left("n"), right("KA")].concat()), "んか");
    assert_eq!(typed("KAn", "KA"), "かんか");
    assert_eq!(typed("KA", "KAn"), "かかん");
}

#[test]
fn both_hands_left_then_right() {
    assert_eq!(typed("KA", "KA"), "かか");
    assert_eq!(typed_in_order(&[right("U"), left("KA")].concat()), "かう");
    assert_eq!(typed_in_order(&[left("KA"), right("U")].concat()), "かう");
}

// KAn on the left and TAn on the right: かんたん, whatever the press order and
// whichever key is released first.
#[test]
fn a_full_two_hand_chord_depends_on_neither_press_nor_release_order() {
    let l = left("KAn");
    let r = right("TAn");
    let presses = [
        vec![l[0], l[1], l[2], r[0], r[1], r[2]],
        vec![l[0], r[0], l[1], r[1], l[2], r[2]],
        vec![r[0], r[1], r[2], l[0], l[1], l[2]],
        vec![l[0], l[1], r[0], r[1], l[2], r[2]],
        vec![r[0], l[0], r[1], l[1], r[2], l[2]],
        vec![l[2], l[1], l[0], r[2], r[1], r[0]],
    ];
    for order in &presses {
        for first in 0..order.len() {
            let mut c = context();
            for key in order {
                down(&mut c, *key);
            }
            up(&mut c, order[first]);
            for (i, key) in order.iter().enumerate() {
                if i != first {
                    up(&mut c, *key);
                }
            }
            assert_eq!(
                c.preedit(),
                "かんたん",
                "press {order:?}, released {first} first"
            );
        }
    }
}

// Held keys join the next chord once any key is pressed again.
#[test]
fn keys_still_held_join_the_next_chord_when_a_key_is_pressed_again() {
    let l = left("KAn");
    let r = right("TAn");
    let mut c = context();
    for key in l.iter().chain(&r) {
        down(&mut c, *key);
    }
    up(&mut c, l[0]);
    assert_eq!(c.preedit(), "かんたん");
    // An-TAn are still held; pressing K again makes all of them count.
    down(&mut c, l[0]);
    up(&mut c, r[2]);
    assert_eq!(c.preedit(), "かんたんかんたん");
    up(&mut c, r[1]);
    up(&mut c, r[0]);
    assert_eq!(c.preedit(), "かんたんかんたん");
}

#[test]
fn incomplete_hands_are_ignored() {
    assert_eq!(typed("K", ""), "");
    assert_eq!(typed("Kn", ""), "");
    assert_eq!(typed("K", "KA"), "か");
    assert_eq!(typed("Kn", "KAn"), "かん");
    assert_eq!(typed("SKNT", "KA"), "か");
}

#[test]
fn particles_when_only_extra_keys_are_held() {
    assert_eq!(typed("t", ""), "に");
    assert_eq!(typed("", "t"), "は");
    assert_eq!(typed("k", ""), "の");
    assert_eq!(typed("", "k"), "が");
    assert_eq!(typed("tk", ""), "で");
    assert_eq!(typed("", "tk"), "も");
    assert_eq!(typed("nt", ""), "と");
    assert_eq!(typed("", "nt"), "か");
    assert_eq!(typed("ntk", ""), "を");
    assert_eq!(typed("", "ntk"), "へ");
    assert_eq!(typed("t", "t"), "には");
    assert_eq!(typed("tk", "tk"), "でも");
    assert_eq!(typed("ntk", "ntk"), "をへ");
    // の comes first when the right hand has it (but not の and の: that is のが).
    assert_eq!(typed("t", "k"), "のに");
    assert_eq!(typed("nt", "k"), "のと");
    assert_eq!(typed("tk", "k"), "ので");
    assert_eq!(typed("ntk", "k"), "のを");
    assert_eq!(typed("k", "t"), "のは");
    // A lone n has no particle; it falls back to its extra sound.
    assert_eq!(typed("t", "n"), "にん");
    assert_eq!(typed("tk", "n"), "でん");
}

#[test]
fn particle_exceptions() {
    assert_eq!(typed("k", "k"), "のが");
    assert_eq!(typed("nt", "nt"), "や");
    assert_eq!(typed("n", "t"), "。");
    assert_eq!(typed("n", "k"), "、");
    assert_eq!(typed("n", "nt"), "？");
    assert_eq!(typed("n", "tk"), "！");
}

#[test]
fn keys_made_by_particle_exceptions() {
    let mut c = context();
    chord(&mut c, &left("KA"));
    assert_eq!(c.preedit(), "か");
    // right n alone = Enter: commits the preedit
    let out = chord(&mut c, &right("n"));
    assert_eq!(out.commit, "か");
    assert_eq!(c.preedit(), "");
    // Enter with nothing to commit goes to the application.
    chord(&mut c, &right("n"));
    assert!(c
        .keyboard
        .forward
        .iter()
        .any(|e| e.codepoint == config::ENTER_KEY));
    c.keyboard.forward.clear();
    // left n alone = Space with nothing to convert: a space
    let out = chord(&mut c, &left("n"));
    assert_eq!(out.commit, " ");
    // n-n = Tab goes to the application
    chord(&mut c, &[left("n"), right("n")].concat());
    assert!(c
        .keyboard
        .forward
        .iter()
        .any(|e| e.codepoint == config::TAB_KEY));
}

#[test]
fn space_converts_the_preedit_instead_of_typing_a_space() {
    let mut c = context();
    chord(&mut c, &left("KA"));
    let out = chord(&mut c, &left("n"));
    assert_eq!(out.commit, "");
    assert!(c.in_conversion() || c.preedit() == "か");
}

#[test]
fn ime_off_and_back_on() {
    let mut c = context();
    assert!(c.ime_enabled);
    chord(&mut c, &[left("ntk"), right("n")].concat());
    assert!(!c.ime_enabled);
    // While off, the keys belong to the application.
    assert!(!down(&mut c, ch('S')).consumed);
    up(&mut c, ch('S'));
    // Henkan (the firmware's rb) turns it back on.
    down(&mut c, config::HENKAN_KEY);
    up(&mut c, config::HENKAN_KEY);
    assert!(c.ime_enabled);
}

#[test]
fn firmware_muhenkan_and_henkan_are_thumb_pairs() {
    assert_eq!(typed_in_order(&[config::MUHENKAN_KEY]), "で");
    assert_eq!(typed_in_order(&[config::HENKAN_KEY]), "も");
    assert_eq!(
        typed_in_order(&[left("KA"), vec![config::MUHENKAN_KEY]].concat()),
        "かき"
    );
}

#[test]
fn ignored_keys_do_not_disturb_a_chord() {
    let mut c = context();
    for code in [ch('Z'), ch('K')] {
        assert!(down(&mut c, code).consumed);
        assert!(up(&mut c, code).consumed);
    }
    assert_eq!(c.preedit(), "");
    assert!(c.keyboard.forward.is_empty());
    let mut c = context();
    for key in [ch('S'), ch('T'), ch('Z')] {
        down(&mut c, key);
    }
    up(&mut c, ch('Z'));
    assert_eq!(c.preedit(), "");
    up(&mut c, ch('S'));
    up(&mut c, ch('T'));
    assert_eq!(c.preedit(), "か");
    assert!(c.keyboard.forward.is_empty());
}

// Tab is the left U and Delete the right U: either, or both, count as one U.
#[test]
fn tab_and_delete_are_the_u_keys() {
    let tab = config::TAB_KEY;
    let delete = config::DELETE_KEY;
    let g = ch('G');
    let h = ch('H');
    // Left U (G or Tab, or both) is one U: KA + U = こ, alone = う.
    for u in [vec![g], vec![tab], vec![g, tab], vec![tab, g]] {
        assert_eq!(typed_in_order(&[left("KA"), u.clone()].concat()), "こ");
        assert_eq!(typed_in_order(&[u.clone(), left("KA")].concat()), "こ");
        assert_eq!(typed_in_order(&u), "う");
        assert_eq!(typed_in_order(&[u, right("TA")].concat()), "うた");
    }
    // Right U (H or Delete, or both) is one U. Alone it is undo.
    for u in [vec![h], vec![delete], vec![h, delete], vec![delete, h]] {
        // The right U belongs to the right hand.
        assert_eq!(typed_in_order(&[left("KA"), u.clone()].concat()), "かう");
        assert_eq!(
            typed_in_order(&[left("KA"), right("KA"), u.clone()].concat()),
            "かこ"
        );
        let mut c = context();
        chord(&mut c, &[left("KAn"), right("TAn")].concat());
        assert_eq!(c.preedit(), "かんたん");
        chord(&mut c, &u);
        assert_eq!(c.preedit(), "");
    }
    // Right KA + U is a right-hand-only stroke of consonants and vowels: not text.
    assert_eq!(typed_in_order(&[right("KA"), vec![delete]].concat()), "");
    // The two hands' U keys at once: one U on each hand.
    assert_eq!(typed_in_order(&[tab, delete]), "うう");
}

#[test]
fn keys_outside_the_layout_take_the_ordinary_path() {
    let mut c = context();
    down(&mut c, ch('V'));
    up(&mut c, ch('V'));
    assert_eq!(c.preedit(), "v");
}

#[test]
fn key_repeat_does_nothing() {
    let mut c = context();
    down(&mut c, ch('S'));
    down(&mut c, ch('T'));
    for _ in 0..5 {
        assert!(down(&mut c, ch('T')).consumed);
    }
    up(&mut c, ch('S'));
    up(&mut c, ch('T'));
    assert_eq!(c.preedit(), "か");
    assert!(c.keyboard.forward.is_empty());
}

#[test]
fn arrows_pass_through() {
    let mut c = context();
    let out = down(&mut c, config::LEFT_KEY);
    assert!(!out.consumed);
    up(&mut c, config::LEFT_KEY);
}

#[test]
fn l_is_a_long_vowel_mark_after_the_kana_of_its_hand() {
    assert_eq!(typed("KNAl", "TAl"), "がーたー");
    assert_eq!(typed("KAl", ""), "かー");
    assert_eq!(typed("KAl", "TA"), "かーた");
    assert_eq!(typed("KA", "TAl"), "かたー");
    assert_eq!(typed("KAln", ""), "かーん");
    assert_eq!(typed("lKA", ""), "かー");
    // Without kana in its hand, l does nothing; it never makes a particle either.
    assert_eq!(typed("l", ""), "");
    assert_eq!(typed("", "l"), "");
    assert_eq!(typed("tl", ""), "に");
    assert_eq!(typed("K", "TAl"), "たー");
    // Any press / release order.
    let keys = [left("KNAl"), right("TAl")].concat();
    let mut reversed = keys.clone();
    reversed.reverse();
    assert_eq!(typed_in_order(&keys), "がーたー");
    assert_eq!(typed_in_order(&reversed), "がーたー");
}

#[test]
fn right_hand_consonant_vowel_strokes_are_not_text() {
    for roles in ["KA", "S", "TAU", "YA", "N", "KIA"] {
        assert_eq!(typed("", roles), "", "{roles}");
    }
    // With an extra, an l, or the left hand, the right hand counts again.
    assert_eq!(typed("", "KAn"), "かん");
    assert_eq!(typed("", "KAl"), "かー");
    assert_eq!(typed("KA", "TA"), "かた");
}

#[test]
fn right_hand_u_alone_undoes_the_last_chord() {
    let mut c = context();
    chord(&mut c, &[left("KAn"), right("TAn")].concat());
    assert_eq!(c.preedit(), "かんたん");
    chord(&mut c, &right("U"));
    assert_eq!(c.preedit(), "");
    // Undo goes back one chord at a time.
    chord(&mut c, &left("KA"));
    chord(&mut c, &[left("KAn"), right("TAn")].concat());
    assert_eq!(c.preedit(), "かかんたん");
    chord(&mut c, &right("U"));
    assert_eq!(c.preedit(), "か");
    chord(&mut c, &right("U"));
    assert_eq!(c.preedit(), "");
    // Nothing to undo.
    chord(&mut c, &right("U"));
    assert_eq!(c.preedit(), "");
    assert!(c.keyboard.forward.is_empty());
    // The right U together with other keys is not undo.
    assert_eq!(typed("KA", "I"), "かい");
}

#[test]
fn undo_does_not_reach_across_other_input() {
    let mut c = context();
    chord(&mut c, &left("KA"));
    // A key outside the layout cuts the history; the preedit stays.
    down(&mut c, ch('V'));
    up(&mut c, ch('V'));
    let before = c.preedit();
    assert!(before.starts_with('か') && before.len() > 3, "{before}");
    chord(&mut c, &right("U"));
    assert_eq!(c.preedit(), before);
}

// Through the real settings loader, not the test helper above: a chord script
// must keep the release timing (a press-time script would read each key alone).
#[test]
fn loaded_through_settings_the_script_acts_on_release() {
    let dir = std::env::temp_dir().join(format!("kakiume-mejiro-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy("../examples/mejiro.lua", dir.join("mejiro.lua")).unwrap();
    std::fs::copy("../examples/romaji.tsv", dir.join("romaji.tsv")).unwrap();
    std::fs::write(
        dir.join("settings.jsonc"),
        "{\"romaji\": \"romaji.tsv\", \"keyevent\": \"mejiro.lua\"}",
    )
    .unwrap();
    let settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!settings.trigger_on_press);
    let mut c = KakiumeContext::with_settings(Arc::new(settings));
    // The chord (K+A) is read at the first release, so nothing appears at the presses.
    assert_eq!(down(&mut c, ch('S')).preedit, "");
    assert_eq!(down(&mut c, ch('T')).preedit, "");
    assert_eq!(up(&mut c, ch('S')).preedit, "か");
}
