//! A kana-input table: `shiftMode`, the yen key, and the voiced marks ゛゜.
use super::*;
use crate::config::{self, ShiftMode};
use crate::keyboard::ForwardEvent;

const TABLE: &str = "[romaji]\n\tshiftMode=MODE\n\n\
1,2,3,4,5\tぬ,ふ,あ,う,え\n\
Q,W,E,R,T\tた,て,い,す,か\n\
Y,U,I,O,P,At,Lbracket\tん,な,に,ら,せ,゛,゜\n\
A,S,D,F,G\tち,と,し,は,き\n\
Backslash\tろ\n\
Yen\tー\n\
Shift>3,Shift>4\tぁ,ぅ\n\
Shift>Lbracket\t「\n\
Shift>A\tっ\n";

fn context(table: &str, mode: &str) -> KakiumeContext {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kakiume-kana-{}-{next}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.jsonc"), "{\"romaji\": \"kana.tsv\"}").unwrap();
    std::fs::write(dir.join("kana.tsv"), table.replace("MODE", mode)).unwrap();
    let mut settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
    settings.conversion.backend = neural::Backend::Dictionary;
    std::fs::remove_dir_all(dir).unwrap();
    KakiumeContext::with_settings(Arc::new(settings))
}

fn event(c: &mut KakiumeContext, kind: u32, codepoint: u32, base: u32, modifiers: u32, physical: u32) -> Output {
    c.handle_physical(ForwardEvent { kind, codepoint, modifiers, physical, base })
}

// Presses and releases a key: with Shift held when `shift`.
// `typed` is what the layout gives (`#` for Shift+3), `base` the key without Shift.
fn tap(c: &mut KakiumeContext, typed: u32, base: u32, shift: bool) -> Output {
    let mods = if shift { config::SHIFT } else { 0 };
    if shift {
        event(c, KEY_DOWN, config::LSHIFT_KEY, 0, config::SHIFT, 1);
    }
    event(c, KEY_DOWN, typed, base, mods, 100 + typed);
    let out = event(c, KEY_UP, typed, base, mods, 100 + typed);
    if shift {
        event(c, KEY_UP, config::LSHIFT_KEY, 0, 0, 1);
    }
    out
}
fn key(c: &mut KakiumeContext, ch: char) -> Output {
    tap(c, ch.to_ascii_uppercase() as u32, 0, false)
}
fn shifted(c: &mut KakiumeContext, ch: char, base: char) -> Output {
    tap(c, ch as u32, base as u32, true)
}

#[test]
fn shift_fallback_uses_the_shifted_rule_and_otherwise_the_key_itself() {
    let mut c = context(TABLE, "fallback");
    key(&mut c, 'q');
    assert_eq!(c.preedit(), "た");
    // Shift+3 is typed as `#`; the table has Shift>3.
    shifted(&mut c, '#', '3');
    assert_eq!(c.preedit(), "たぁ");
    // Shift+1 has no rule of its own: the key 1.
    shifted(&mut c, '!', '1');
    assert_eq!(c.preedit(), "たぁぬ");
    // Shift+W has none either: W.
    shifted(&mut c, 'W', 'W');
    assert_eq!(c.preedit(), "たぁぬて");
    // Shift+A has one.
    shifted(&mut c, 'A', 'A');
    assert_eq!(c.preedit(), "たぁぬてっ");
    shifted(&mut c, '{', '[');
    assert_eq!(c.preedit(), "たぁぬてっ「");
}

#[test]
fn shift_ignore_drops_shift() {
    let mut c = context(TABLE, "ignore");
    shifted(&mut c, '#', '3');
    assert_eq!(c.preedit(), "あ");
    shifted(&mut c, 'A', 'A');
    assert_eq!(c.preedit(), "あち");
}

#[test]
fn shift_strict_needs_a_rule_for_shift() {
    let mut c = context(TABLE, "strict");
    key(&mut c, 'q');
    shifted(&mut c, '!', '1');
    shifted(&mut c, 'W', 'W');
    assert_eq!(c.preedit(), "た");
    shifted(&mut c, '#', '3');
    shifted(&mut c, 'A', 'A');
    assert_eq!(c.preedit(), "たぁっ");
    key(&mut c, 'w');
    assert_eq!(c.preedit(), "たぁって");
}

#[test]
fn without_a_shift_mode_shift_gives_the_typed_key() {
    let table = TABLE.replace("\tshiftMode=MODE\n", "");
    let mut c = context(&table, "x");
    // `!` is not a key of this table: the typed text ends the input.
    shifted(&mut c, '#', '3');
    assert_eq!(c.preedit(), "");
}

#[test]
fn a_bad_shift_mode_is_refused() {
    assert!(crate::romaji_tsv::parse("[romaji]\n  shiftMode=sometimes\nA\tあ\n", "t").is_err());
    assert!(crate::romaji_tsv::parse("shiftMode=strict\nA\tあ\n", "t").is_err());
    assert!(crate::romaji_tsv::parse("[romaji]\nshiftMode=strict\nshiftMode=strict\nA\tあ\n", "t").is_err());
    let document = crate::romaji_tsv::parse("[romaji]\n\tshiftMode=strict\nA\tあ\n", "t").unwrap();
    assert_eq!(document.to_text(), "[romaji]\nshiftMode=strict\nA\tあ\n");
    assert_eq!(ShiftMode::parse("strict"), Some(ShiftMode::Strict));
}

#[test]
fn the_yen_key_and_the_backslash_key_are_two_keys() {
    let mut c = context(TABLE, "fallback");
    tap(&mut c, u32::from(b'\\'), 0, false);
    assert_eq!(c.preedit(), "ろ");
    tap(&mut c, config::YEN_KEY, 0, false);
    assert_eq!(c.preedit(), "ろー");
}

#[test]
fn without_a_rule_for_yen_the_yen_key_is_not_the_backslash_key() {
    let table = TABLE.replace("Yen\tー\n", "");
    let mut c = context(&table, "fallback");
    tap(&mut c, config::YEN_KEY, 0, false);
    assert_eq!(c.preedit(), "");
    assert_eq!(
        c.keyboard
            .forward
            .iter()
            .map(|e| (e.kind, e.codepoint))
            .collect::<Vec<_>>(),
        vec![(KEY_DOWN, config::YEN_KEY), (KEY_UP, config::YEN_KEY)]
    );
}

#[test]
fn voiced_marks_join_the_kana_before_them() {
    let mut c = context(TABLE, "fallback");
    // Q is た; the At key is ゛, the Lbracket key ゜.
    key(&mut c, 'q');
    tap(&mut c, u32::from(b'@'), 0, false);
    assert_eq!(c.preedit(), "だ");
    key(&mut c, 'a');
    key(&mut c, 'f');
    // は゛ is ば, は゜ is ぱ; ち゜ cannot be, so the mark stays.
    tap(&mut c, u32::from(b'@'), 0, false);
    assert_eq!(c.preedit(), "だちば");
    key(&mut c, 'f');
    tap(&mut c, u32::from(b'['), 0, false);
    assert_eq!(c.preedit(), "だちばぱ");
    key(&mut c, 'a');
    tap(&mut c, u32::from(b'['), 0, false);
    assert_eq!(c.preedit(), "だちばぱち゜");
}

// Types the key that gives `typed` on a JIS keyboard.
fn press(c: &mut KakiumeContext, typed: char) {
    let code = match typed {
        '¥' => config::YEN_KEY,
        other => u32::from(other.to_ascii_uppercase()),
    };
    tap(c, code, 0, false);
}

#[test]
fn the_shipped_kana_table_is_the_jis_layout() {
    let mut c = context(include_str!("../../examples/kana.tsv"), "");
    // Every key but the two voiced marks, row by row.
    for typed in "1234567890-^¥qwertyuiopasdfghjkl;:]zxcvbnm,./\\".chars() {
        press(&mut c, typed);
    }
    assert_eq!(c.preedit(), "ぬふあうえおやゆよわほへーたていすかんなにらせちとしはきくまのりれけむつさそひこみもねるめろ");
}

#[test]
fn the_shipped_kana_table_types_the_small_kana_and_the_marks_with_shift() {
    let mut c = context(include_str!("../../examples/kana.tsv"), "");
    // What the JIS layout types with Shift, and the key without it.
    for (typed, base) in "#$%&'()0EZ{}<>?".chars().zip("34567890EZ[],./".chars()) {
        shifted(&mut c, typed, base);
    }
    assert_eq!(c.preedit(), "ぁぅぇぉゃゅょをぃっ「」、。・");
}

#[test]
fn every_voiced_kana_comes_from_the_shipped_kana_table() {
    let mut c = context(include_str!("../../examples/kana.tsv"), "");
    for typed in "tgh:bxdrpcqazwsfv2^-4".chars() {
        press(&mut c, typed);
        press(&mut c, '@');
    }
    for typed in "fv2^-".chars() {
        press(&mut c, typed);
        press(&mut c, '[');
    }
    assert_eq!(c.preedit(), "がぎぐげござじずぜぞだぢづでどばびぶべぼゔぱぴぷぺぽ");
}

#[test]
fn marks_in_the_unit() {
    use crate::input::with_mark;
    assert_eq!(with_mark('か', '゛'), Some('が'));
    assert_eq!(with_mark('う', '゛'), Some('ゔ'));
    assert_eq!(with_mark('ハ', '゜'), Some('パ'));
    assert_eq!(with_mark('あ', '゛'), None);
    assert_eq!(with_mark('か', '゜'), None);
}
