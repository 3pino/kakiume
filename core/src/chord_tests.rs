//! `pressed`, `ignore_keyevent_pressed()`, `press()` and the `ignore` key list.
use super::*;
use crate::config::{self, KeyScript};

fn script(source: &str) -> KakiumeContext {
    let mut s = config::test_settings().unwrap();
    let def = KeyScript {
        source: Arc::from(source.as_bytes()),
        source_name: "chord-test.lua".into(),
    };
    let vm = keyscript::Runtime::load(&def).unwrap();
    if let Some(bindings) = vm.bindings() {
        s.bindings = bindings.clone();
    }
    if let Some(passthrough) = vm.passthrough() {
        s.passthrough = passthrough.clone();
    }
    if let Some(ignore) = vm.ignore() {
        s.ignore = ignore.clone();
    }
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

const LOGGER: &str = r#"bindings={}; log={}
function keyevent()
  local t = {}
  for k in pairs(pressed) do t[#t+1] = k end
  table.sort(t)
  log[#log+1] = key .. ':' .. table.concat(t, ',')
  if ignore_all then ignore_keyevent_pressed() end
end"#;

#[test]
fn pressed_lists_every_other_held_key_even_when_pressed_later() {
    let mut c = script(LOGGER);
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
    let mut c = script(LOGGER);
    for key in [A, B, C] {
        down(&mut c, key);
    }
    up(&mut c, C);
    assert_eq!(log(&c), ["C:A,B"]);
}

#[test]
fn ignore_keyevent_pressed_silences_the_other_releases() {
    for first in [A, B, C] {
        let mut c = script(&format!("ignore_all = true\n{LOGGER}"));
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
    let mut c = script(&format!("ignore_all = true\n{LOGGER}"));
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
    let mut c = script(&format!("ignore_all = true\n{LOGGER}"));
    down(&mut c, A);
    down(&mut c, B);
    up(&mut c, A);
    down(&mut c, A);
    up(&mut c, B);
    assert_eq!(log(&c), ["A:B", "B:A"]);
}

#[test]
fn ignore_list_keys_never_touch_other_strokes() {
    let mut c = script(&format!("ignore = {{'Tab', 'Z'}}\n{LOGGER}"));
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
    let mut c =
        script("ignore = {'Tab'}\nbindings={input={Muhenkan='ime_off'}}\nfunction keyevent() end");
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
    let mut c = script(
        "bindings={input={Enter='commit'}}\n\
         function keyevent() if key == 'Q' then press('Enter') else default() end end",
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
        dir.join("settings.lua"),
        format!(
            "return {{romaji = {{[\"{}\"] = \"あ\", [\"{}\"] = \"い\"}}}}",
            chord(20),
            "KA".repeat(6) // twelve keys in sequence
        ),
    )
    .unwrap();
    let settings = config::load(&dir.join("settings.lua"), false).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = KakiumeContext::with_settings(Arc::new(settings));
    for key in &letters[..20] {
        down(&mut c, *key as u32);
    }
    up(&mut c, 'T' as u32); // the key pressed last sees all earlier ones held
    assert_eq!(c.preedit(), "あ");
}
