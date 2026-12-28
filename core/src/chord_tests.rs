//! `pressed`, `ignore_keyevent_pressed()`, `press()` and the `ignore` key list.
use super::*;
use crate::config::{self, KeyScript};

fn script(source: &str) -> KakiumeContext {
    build(None, source)
}
// The same with these key assignments (the text of a bindings.tsv; empty for none) instead of the standard ones.
fn keyed(keys: &str, source: &str) -> KakiumeContext {
    build(Some(keys), source)
}
fn build(keys: Option<&str>, source: &str) -> KakiumeContext {
    let mut s = config::test_settings().unwrap();
    if let Some(keys) = keys {
        (s.bindings, s.binding_sequences) =
            crate::bindings_tsv::parse(keys, "test bindings").unwrap();
    }
    let def = KeyScript {
        source: Arc::from(source.as_bytes()),
        source_name: "chord-test.lua".into(),
    };
    let vm = keyscript::Runtime::load(&def).unwrap();
    if let Some(passthrough) = vm.passthrough() {
        s.passthrough = passthrough.clone();
    }
    if let Some(ignore) = vm.ignore() {
        s.ignore = ignore.clone();
    }
    s.trigger_on_press = vm.trigger_on_press().unwrap_or_default();
    s.key_script = Some(def);
    KakiumeContext::with_settings(Arc::new(s))
}
fn down(c: &mut KakiumeContext, key: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: key,
        modifiers: 0,
    })
}
fn up(c: &mut KakiumeContext, key: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: key,
        modifiers: 0,
    })
}
fn log(c: &KakiumeContext) -> Vec<String> {
    c.key_runtime
        .as_ref()
        .unwrap()
        .lua()
        .globals()
        .get::<mlua::Table>("log")
        .unwrap()
        .sequence_values::<String>()
        .map(Result::unwrap)
        .collect()
}
const A: u32 = b'A' as u32;
const B: u32 = b'B' as u32;
const C: u32 = b'C' as u32;

const LOGGER: &str = r#"log={}
function keyevent()
  local t = {}
  for k in pairs(pressed) do t[#t+1] = k end
  table.sort(t)
  log[#log+1] = key .. ':' .. table.concat(t, ',')
  if ignore_all then ignore_keyevent_pressed() end
end"#;

#[test]
fn pressed_lists_every_other_held_key_even_when_pressed_later() {
    let mut c = keyed("", LOGGER);
    for key in [A, B, C] {
        down(&mut c, key);
    }
    assert!(log(&c).is_empty());
    up(&mut c, A);
    assert_eq!(log(&c), ["A:B,C"]);
    // Without ignore_keyevent_pressed, the others keep their own releases.
    up(&mut c, B);
    up(&mut c, C);
    assert_eq!(log(&c), ["A:B,C", "B:C", "C:"]);
    // The last pressed key sees the earlier ones in both `modifiers` and `pressed`.
    let mut c = keyed("", LOGGER);
    for key in [A, B, C] {
        down(&mut c, key);
    }
    up(&mut c, C);
    assert_eq!(log(&c), ["C:A,B"]);
}

#[test]
fn ignore_keyevent_pressed_silences_the_other_releases() {
    for first in [A, B, C] {
        let mut c = keyed("", &format!("ignore_all = true\n{LOGGER}"));
        for key in [A, B, C] {
            down(&mut c, key);
        }
        up(&mut c, first);
        for key in [A, B, C] {
            if key != first {
                up(&mut c, key);
            }
        }
        assert_eq!(log(&c).len(), 1, "released {first} first");
    }
}

#[test]
fn a_new_press_makes_ignored_keys_count_again() {
    let mut c = keyed("", &format!("ignore_all = true\n{LOGGER}"));
    down(&mut c, A);
    down(&mut c, B);
    up(&mut c, A);
    assert_eq!(log(&c), ["A:B"]);
    // B is ignored now. Pressing a key again revives it...
    down(&mut c, C);
    up(&mut c, B);
    assert_eq!(log(&c), ["A:B", "B:C"]);
    // ...and that firing ignores C in turn.
    up(&mut c, C);
    assert_eq!(log(&c).len(), 2);
    // Pressing A once more, with C held, fires again from C.
    let mut c = keyed("", &format!("ignore_all = true\n{LOGGER}"));
    down(&mut c, A);
    down(&mut c, B);
    up(&mut c, A);
    down(&mut c, A);
    up(&mut c, B);
    assert_eq!(log(&c), ["A:B", "B:A"]);
}

#[test]
fn ignore_list_keys_never_touch_other_strokes() {
    let mut c = keyed("", &format!("ignore = {{'Tab', 'Z'}}\n{LOGGER}"));
    down(&mut c, A);
    assert!(down(&mut c, config::TAB_KEY).consumed);
    assert!(down(&mut c, b'Z' as u32).consumed);
    down(&mut c, B);
    assert!(up(&mut c, config::TAB_KEY).consumed);
    assert!(up(&mut c, b'Z' as u32).consumed);
    assert!(log(&c).is_empty());
    up(&mut c, A);
    up(&mut c, B);
    assert_eq!(log(&c), ["A:B", "B:"]);
    assert!(c.keyboard.forward.is_empty());
    // With the IME off the key belongs to the application.
    let mut c = keyed(
        "input Muhenkan ime_off",
        "ignore = {'Tab'}\nfunction keyevent() end",
    );
    down(&mut c, config::MUHENKAN_KEY);
    up(&mut c, config::MUHENKAN_KEY);
    assert!(!c.ime_enabled);
    assert!(!down(&mut c, config::TAB_KEY).consumed);
}

#[test]
fn ignore_lists_are_checked_like_passthrough() {
    for source in [
        "ignore = {'Shift'}",
        "ignore = {'A+B'}",
        "ignore = {'A', 'A'}",
        "ignore = 'A'",
        "ignore = {'NoSuchKey'}",
    ] {
        let script = KeyScript {
            source: Arc::from(format!("{source}\nfunction keyevent() end").as_bytes()),
            source_name: "bad".into(),
        };
        assert!(keyscript::Runtime::load(&script).is_err(), "{source}");
    }
}

#[test]
fn press_delivers_a_key_like_default_without_bindings() {
    let mut c = keyed(
        "input Enter commit",
        "function keyevent() if key == 'Q' then press('Enter') else default() end end",
    );
    for ch in "ka".chars() {
        c.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
    }
    assert_eq!(c.preedit(), "か");
    down(&mut c, b'Q' as u32);
    let out = up(&mut c, b'Q' as u32);
    // The Enter binding would have committed か; press() only hands Enter to the application.
    assert_eq!(out.commit, "");
    assert_eq!(c.preedit(), "か");
    let forwarded: Vec<_> = c
        .keyboard
        .forward
        .iter()
        .map(|e| (e.kind, e.codepoint, e.physical))
        .collect();
    assert_eq!(
        forwarded,
        [
            (KEY_DOWN, config::ENTER_KEY, 0),
            (KEY_UP, config::ENTER_KEY, 0)
        ]
    );
    // Space with nothing to convert is a space; it is committed as text.
    let mut c = script("function keyevent() press('Space') end");
    down(&mut c, A);
    assert_eq!(up(&mut c, A).commit, " ");
    assert!(c.keyboard.forward.is_empty());
    // Modifier keys cannot be pressed this way.
    let mut c = script("function keyevent() press('Shift') end");
    down(&mut c, A);
    up(&mut c, A);
    LAST_ERROR.with(|e| assert!(e.borrow().to_str().unwrap().contains("modifier")));
}

// A combination is only bounded by the keys: 20 keys at once, a long key name,
// and a long sequence all work.
#[test]
fn chords_and_sequences_have_no_small_key_limit() {
    let letters: Vec<char> = ('A'..='Z').collect();
    let chord = |n: usize| {
        letters[..n]
            .iter()
            .map(char::to_string)
            .collect::<Vec<_>>()
            .join("+")
    };
    assert_eq!(
        config::parse_chord(&chord(26))
            .unwrap()
            .groups
            .concat()
            .len(),
        26
    );
    assert!(config::parse_chord("A+B+A").is_err()); // keys still cannot repeat
    let dir = std::env::temp_dir().join(format!("kakiume-chord-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("romaji.tsv"),
        format!(
            "{}\tあ\n{}\tい\n",
            chord(20),
            "KA".repeat(6) // twelve keys in sequence
        ),
    )
    .unwrap();
    std::fs::write(dir.join("settings.jsonc"), "{\"romaji\": \"romaji.tsv\"}").unwrap();
    let settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = KakiumeContext::with_settings(Arc::new(settings));
    for key in &letters[..20] {
        down(&mut c, *key as u32);
    }
    up(&mut c, 'T' as u32); // the key pressed last sees all earlier ones held
    assert_eq!(c.preedit(), "あ");
}

// ---- trigger = "press"

#[test]
fn the_bundled_script_acts_when_a_plain_key_is_pressed() {
    let mut c = KakiumeContext::default();
    assert!(c.settings.trigger_on_press);
    // The text appears at the press; the release adds nothing.
    for (key, shown) in [('K', "k"), ('A', "か")] {
        let pressed = down(&mut c, key as u32);
        assert!(pressed.consumed);
        assert_eq!(pressed.preedit, shown);
    }
    assert_eq!(up(&mut c, 'K' as u32).preedit, "か");
    assert_eq!(up(&mut c, 'A' as u32).preedit, "か");
    // Rolling over keeps the order of the presses.
    let mut c = KakiumeContext::default();
    for key in ['K', 'A', 'S', 'I'] {
        down(&mut c, key as u32);
    }
    for key in ['K', 'A', 'S', 'I'] {
        up(&mut c, key as u32);
    }
    assert_eq!(c.preedit(), "かし");
    // Enter commits when pressed; Backspace deletes when pressed.
    let mut c = KakiumeContext::default();
    for key in ['K', 'A'] {
        down(&mut c, key as u32);
        up(&mut c, key as u32);
    }
    assert_eq!(down(&mut c, config::BACKSPACE_KEY).preedit, "");
    assert_eq!(up(&mut c, config::BACKSPACE_KEY).preedit, "");
    for key in ['K', 'A'] {
        down(&mut c, key as u32);
        up(&mut c, key as u32);
    }
    assert_eq!(down(&mut c, config::ENTER_KEY).commit, "か");
    assert_eq!(up(&mut c, config::ENTER_KEY).commit, "");
}

#[test]
fn a_held_repeatable_key_acts_once_when_pressed_and_then_repeats() {
    let mut c = KakiumeContext::default();
    for key in "KAKIKU".chars() {
        down(&mut c, key as u32);
        up(&mut c, key as u32);
    }
    assert_eq!(c.preedit(), "かきく");
    assert_eq!(down(&mut c, config::BACKSPACE_KEY).preedit, "かき");
    assert_eq!(down(&mut c, config::BACKSPACE_KEY).preedit, "か"); // OS repeat
    assert_eq!(down(&mut c, config::BACKSPACE_KEY).preedit, "");
    // The command is exhausted: the same hold stops, and is not replayed to the app.
    assert!(down(&mut c, config::BACKSPACE_KEY).consumed);
    up(&mut c, config::BACKSPACE_KEY);
    assert!(c.keyboard.forward.is_empty());
    // A fresh press with nothing to delete is left to the application, as before:
    // the press waits, its repeat hands the key down, and the release hands it up.
    assert!(down(&mut c, config::BACKSPACE_KEY).consumed);
    assert!(c.keyboard.forward.is_empty());
    down(&mut c, config::BACKSPACE_KEY);
    up(&mut c, config::BACKSPACE_KEY);
    let kinds: Vec<_> = c.keyboard.forward.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [KEY_DOWN, KEY_UP]);
    // Space: convert on the press, and holding it does not start cycling candidates.
    let mut c = KakiumeContext::default();
    for key in "KA".chars() {
        down(&mut c, key as u32);
        up(&mut c, key as u32);
    }
    down(&mut c, ' ' as u32);
    assert!(c.in_conversion());
    let shown = c.preedit();
    down(&mut c, ' ' as u32); // OS repeat of the press that converted
    down(&mut c, ' ' as u32);
    assert_eq!(c.preedit(), shown);
    up(&mut c, ' ' as u32);
    assert_eq!(c.preedit(), shown);
}

const COMBO_KEYS: &str = "input Space+E commit\ninput Space convert";
const COMBO: &str = r#"trigger = "press"
log = {}
function keyevent() log[#log + 1] = key; default() end"#;

#[test]
fn keys_that_can_join_a_combination_still_wait_for_their_release() {
    // Space and E belong to Space+E: nothing is decided before a release.
    let mut c = keyed(COMBO_KEYS, COMBO);
    let (space, e) = (' ' as u32, 'E' as u32);
    for key in [b'K', b'A'] {
        down(&mut c, key as u32);
        up(&mut c, key as u32);
    }
    down(&mut c, space);
    down(&mut c, e);
    assert_eq!(c.preedit(), "か");
    assert_eq!(up(&mut c, e).commit, "か"); // the combination
    up(&mut c, space);
    // Rolling Space over E is two taps, as in the release model.
    let mut c = keyed(COMBO_KEYS, COMBO);
    for key in [b'K', b'A'] {
        down(&mut c, key as u32);
        up(&mut c, key as u32);
    }
    down(&mut c, space);
    down(&mut c, e);
    up(&mut c, space);
    assert!(c.in_conversion()); // Space alone: convert
    up(&mut c, e);
    // A plain key pressed while such a key is held waits for the release, too.
    let mut c = keyed(COMBO_KEYS, COMBO);
    down(&mut c, space);
    down(&mut c, 'X' as u32);
    assert_eq!(c.preedit(), "");
    up(&mut c, 'X' as u32);
    up(&mut c, space);
    assert!(log(&c).contains(&"X".to_string()));
}

#[test]
fn custom_scripts_keep_the_release_timing_unless_they_ask_otherwise() {
    let mut c = script("function keyevent() default() end");
    assert!(!c.settings.trigger_on_press);
    assert_eq!(down(&mut c, 'K' as u32).preedit, "");
    assert_eq!(up(&mut c, 'K' as u32).preedit, "k");
    let mut c = script("trigger = 'release'\nfunction keyevent() default() end");
    assert_eq!(down(&mut c, 'K' as u32).preedit, "");
    for bad in ["trigger = 'now'", "trigger = true", "trigger = {}"] {
        let def = KeyScript {
            source: Arc::from(format!("{bad}\nfunction keyevent() end").as_bytes()),
            source_name: "bad".into(),
        };
        assert!(keyscript::Runtime::load(&def).is_err(), "{bad}");
    }
    // Lua sees the key and `pressed` at the press, with no earlier undecided key.
    let mut c = keyed("", &format!("trigger = 'press'\n{LOGGER}"));
    down(&mut c, A);
    assert_eq!(log(&c), ["A:"]);
    down(&mut c, B);
    assert_eq!(log(&c), ["A:", "B:"]); // A has already acted: it is not a chord partner
    up(&mut c, A);
    up(&mut c, B);
    assert_eq!(log(&c).len(), 2);
}
