//! Assignments and `romaji` rules of several strokes (`GG`, `Ctrl>KCtrl>S`, `Space>FS`).
use super::*;
use crate::config::{self, KeyScript};

const PLAIN: &str = "function keyevent() default() end";

fn build(bindings: &str, rules: &[(&str, &str)], source: &str) -> KakiumeContext {
    let mut s = config::test_settings().unwrap();
    (s.bindings, s.binding_sequences) =
        crate::bindings_tsv::parse(bindings, "test bindings").unwrap();
    for (keys, text) in rules {
        s.romaji_sequences.insert(
            config::parse_rule_key(keys).unwrap(),
            config::RomajiRule::Output((*text).into()),
        );
    }
    s.conversion.backend = crate::neural::Backend::Dictionary;
    let def = KeyScript {
        source: Arc::from(source.as_bytes()),
        source_name: "test-keyevent.lua".into(),
    };
    let vm = keyscript::Runtime::load(&def).unwrap();
    s.trigger_on_press = vm.trigger_on_press().unwrap_or_default();
    s.key_script = Some(def);
    KakiumeContext::with_settings(Arc::new(s))
}
fn keyed(bindings: &str) -> KakiumeContext {
    build(bindings, &[], PLAIN)
}
fn event(c: &mut KakiumeContext, kind: u32, key: u32, modifiers: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind,
        codepoint: key,
        modifiers,
    })
}
// Presses and releases a key; what either of the two committed.
fn tap_with(c: &mut KakiumeContext, key: u32, modifiers: u32) -> String {
    let down = event(c, KEY_DOWN, key, modifiers);
    down.commit + &event(c, KEY_UP, key, modifiers).commit
}
fn tap(c: &mut KakiumeContext, key: char) -> String {
    tap_with(c, key as u32, 0)
}
fn typed(c: &mut KakiumeContext, keys: &str) -> String {
    keys.chars().map(|key| tap(c, key)).collect()
}
// Ctrl held around the keys.
fn ctrl(c: &mut KakiumeContext, keys: &str) {
    event(c, KEY_DOWN, config::LCTRL_KEY, 0);
    for key in keys.chars() {
        tap_with(c, key as u32, config::CTRL);
    }
    event(c, KEY_UP, config::LCTRL_KEY, config::CTRL);
}
fn forwarded(c: &mut KakiumeContext) -> Vec<(u32, u32)> {
    c.keyboard
        .forward
        .drain(..)
        .map(|e| (e.kind, e.codepoint))
        .collect()
}

#[test]
fn the_last_key_takes_back_what_the_others_typed_and_runs_the_command() {
    let mut c = keyed("input GG commit");
    typed(&mut c, "KA");
    assert_eq!(tap(&mut c, 'G'), "");
    assert_eq!(c.preedit(), "かg");
    assert_eq!(tap(&mut c, 'G'), "か");
    assert_eq!(c.preedit(), "");
}

#[test]
fn a_key_that_does_not_go_on_starts_over() {
    let mut c = keyed("input GS commit");
    assert_eq!(typed(&mut c, "GG"), "");
    assert_eq!(tap(&mut c, 'S'), "g");
    assert_eq!(c.preedit(), "");
}

#[test]
fn a_key_with_its_own_assignment_runs_it_every_time() {
    let mut c = keyed("input G commit\ninput GG delete_all");
    typed(&mut c, "KA");
    assert_eq!(tap(&mut c, 'G'), "か");
    // Nothing to commit: the key is typed, and the next one commits it.
    assert_eq!(tap(&mut c, 'G'), "");
    assert_eq!(c.preedit(), "g");
    assert_eq!(tap(&mut c, 'G'), "g");
}

#[test]
fn a_later_key_with_its_own_assignment_completes_the_longer_one() {
    let mut c = keyed("input H commit\ninput GH delete_all");
    typed(&mut c, "KA");
    assert_eq!(typed(&mut c, "GH"), "");
    assert_eq!(c.preedit(), "");
    typed(&mut c, "KA");
    assert_eq!(tap(&mut c, 'H'), "か");
}

#[test]
fn keys_stay_typed_where_the_command_does_not_apply() {
    let mut c = keyed("input GG commit");
    assert_eq!(typed(&mut c, "GG"), "");
    // `gg` as the romaji table reads it.
    assert_eq!(c.preedit(), "っg");
}

#[test]
fn a_dropped_start_is_not_completed() {
    let mut c = keyed("input GG commit");
    typed(&mut c, "KAG");
    // What leaving the field does (`kakiume_suspend`).
    c.keyboard.suspend();
    c.discard_pending_sequence();
    assert_eq!(tap(&mut c, 'G'), "");
    assert_eq!(c.preedit(), "かっg");
}

#[test]
fn keys_that_act_when_pressed_work_the_same() {
    let mut c = build(
        "input GG commit",
        &[],
        "trigger = 'press'; function keyevent() default() end",
    );
    typed(&mut c, "KA");
    event(&mut c, KEY_DOWN, b'G' as u32, 0);
    assert_eq!(c.preedit(), "かg");
    event(&mut c, KEY_UP, b'G' as u32, 0);
    assert_eq!(event(&mut c, KEY_DOWN, b'G' as u32, 0).commit, "か");
    assert_eq!(event(&mut c, KEY_UP, b'G' as u32, 0).commit, "");
    assert_eq!(c.preedit(), "");
}

#[test]
fn modifiers_on_their_own_are_strokes_like_any_key() {
    let mut c = keyed("input ShiftShift commit");
    typed(&mut c, "KA");
    assert_eq!(tap_with(&mut c, config::LSHIFT_KEY, 0), "");
    assert_eq!(tap_with(&mut c, config::LSHIFT_KEY, 0), "か");
}

#[test]
fn a_rule_of_several_strokes_writes_its_text() {
    let mut c = build("", &[("Space>FS", "☆")], PLAIN);
    event(&mut c, KEY_DOWN, 32, 0);
    tap(&mut c, 'F');
    event(&mut c, KEY_UP, 32, 0);
    assert_eq!(tap(&mut c, 'S'), "");
    assert_eq!(c.preedit(), "☆");
}

#[test]
fn with_japanese_input_off_the_keys_wait_and_the_command_takes_them() {
    let mut c = keyed("imeoff Ctrl>KCtrl>S ime_on");
    c.ime_enabled = false;
    ctrl(&mut c, "K");
    assert!(forwarded(&mut c).is_empty());
    ctrl(&mut c, "S");
    assert!(c.ime_enabled);
    assert!(forwarded(&mut c).is_empty());
}

#[test]
fn waiting_keys_reach_the_application_in_the_typed_order() {
    let mut c = keyed("imeoff Ctrl>KCtrl>S ime_on");
    c.ime_enabled = false;
    ctrl(&mut c, "K");
    tap(&mut c, 'A');
    assert!(!c.ime_enabled);
    let (k, a, control) = (b'K' as u32, b'A' as u32, config::LCTRL_KEY);
    assert_eq!(
        forwarded(&mut c),
        [
            (KEY_DOWN, control),
            (KEY_DOWN, k),
            (KEY_UP, k),
            (KEY_UP, control),
            (KEY_DOWN, a),
            (KEY_UP, a),
        ]
    );
    // Then keys are the application's again.
    assert!(!event(&mut c, KEY_DOWN, a, 0).consumed);
    assert!(!event(&mut c, KEY_UP, a, 0).consumed);
}

#[test]
fn holding_the_end_of_a_string_does_not_repeat_the_key() {
    let mut c = build(
        "input GBackspace katakana\ninput Backspace delete_char",
        &[],
        "trigger = 'press'; function keyevent() default() end",
    );
    typed(&mut c, "KAKAG");
    event(&mut c, KEY_DOWN, config::BACKSPACE_KEY, 0);
    assert_eq!(c.preedit(), "カカ");
    // The OS repeats the held key.
    event(&mut c, KEY_DOWN, config::BACKSPACE_KEY, 0);
    event(&mut c, KEY_UP, config::BACKSPACE_KEY, 0);
    assert_eq!(c.preedit(), "カカ");
}
