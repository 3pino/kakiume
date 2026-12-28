//! Checking a key script (`check_key_script`) and showing a callback's error beside the caret.
use super::*;
use crate::config::{self, KeyScript};

fn key_script(source: &str) -> KeyScript {
    KeyScript {
        source: Arc::from(source.as_bytes()),
        source_name: "/settings/folder/keyevent.lua".into(),
    }
}
fn found(source: &str) -> ScriptError {
    keyscript::check(&key_script(source)).unwrap_err()
}

#[test]
fn a_syntax_error_names_its_line() {
    let error = found("function keyevent()\n  if key == 'A' default() end\nend");
    assert!(error.syntax, "{error:?}");
    assert_eq!(error.line, Some(2), "{error:?}");
    assert!(error.message.starts_with("'then' expected"), "{error:?}");
}

#[test]
fn an_error_while_loading_names_its_line() {
    for (source, line, part) in [
        ("function keyevent() end\ninser('a')", 2, "global 'inser'"),
        ("insert('a')\nfunction keyevent() end", 1, "only available in callbacks"),
        ("function keyevent() end\n\ntrigger = 'pres'", 3, "trigger must be"),
        (
            "-- keys\npassthrough = {'Left', 'Rigt'}\nfunction keyevent() end",
            2,
            "passthrough: unsupported key name: \"Rigt\"",
        ),
        ("function keyevent() end\nignore = {'Shift'}", 2, "ignore cannot name"),
    ] {
        let error = found(source);
        assert!(!error.syntax, "{error:?}");
        assert_eq!(error.line, Some(line), "{error:?}");
        assert!(error.message.contains(part), "{error:?}");
    }
    let missing = found("x = 1");
    assert_eq!(missing.line, None);
    assert_eq!(missing.message, "keyevent must be a function");
    assert!(found("while true do end").message.contains("instruction limit"));
}

#[test]
fn the_bundled_scripts_pass_and_callbacks_are_not_called() {
    for source in [
        include_str!("../../examples/keyevent.lua"),
        include_str!("../../examples/macros2.lua"),
        include_str!("../../examples/mejiro.lua"),
        // A mistake that only shows when the callback runs.
        "function keyevent() inser('a') end",
    ] {
        keyscript::check(&key_script(source)).unwrap();
    }
}

#[test]
fn the_settings_say_which_script_is_checked() {
    let dir = std::env::temp_dir().join(format!("kakiume-check-script-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let settings = dir.join("settings.jsonc");
    std::fs::write(&settings, "{\"romaji\": \"romaji.tsv\"}").unwrap();
    assert!(check_key_script(&settings).unwrap().is_none());
    std::fs::write(&settings, "{\"keyevent\": \"keys.lua\"}").unwrap();
    let missing = check_key_script(&settings).unwrap().unwrap();
    assert_eq!(missing.path, dir.join("keys.lua"));
    assert!(missing.error.is_some());
    std::fs::write(dir.join("keys.lua"), "function keyevent( end").unwrap();
    let broken = check_key_script(&settings).unwrap().unwrap().error.unwrap();
    assert!(broken.syntax && broken.line == Some(1), "{broken:?}");
    // What the input method says when it starts names the same file and line.
    let loaded = keyscript::Runtime::load(&KeyScript {
        source: Arc::from(&b"function keyevent( end"[..]),
        source_name: dir.join("keys.lua").display().to_string(),
    })
    .err()
    .unwrap();
    assert!(loaded.contains("keys.lua:1:"), "{loaded}");
    std::fs::write(dir.join("keys.lua"), "function keyevent() default() end").unwrap();
    assert!(check_key_script(&settings).unwrap().unwrap().error.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_callback_error_shows_beside_the_caret_until_the_next_key() {
    let mut settings = config::test_settings().unwrap();
    settings.key_script = Some(key_script(
        "function keyevent()\n  if key == 'Q' then inser('a') end\n  if key == 'W' then command('fly') end\n  default()\nend",
    ));
    let mut c = KakiumeContext::with_settings(Arc::new(settings));
    let mut send = |c: &mut KakiumeContext, kind, key: u8| {
        c.handle(&KakiumeKeyEvent {
            kind,
            codepoint: u32::from(key),
            modifiers: 0,
        })
    };
    let label = |c: &KakiumeContext| {
        unsafe { CStr::from_ptr(kakiume_mode_label(c)) }
            .to_str()
            .unwrap()
            .to_owned()
    };
    for (key, expected) in [
        (b'Q', "keyevent.lua 2 行目: attempt to call a nil value (global 'inser')"),
        (b'W', "keyevent.lua 3 行目: "),
    ] {
        send(&mut c, KEY_DOWN, key);
        send(&mut c, KEY_UP, key);
        assert!(label(&c).starts_with(expected), "{}", label(&c));
        send(&mut c, KEY_DOWN, b'A');
        assert_eq!(label(&c), "");
        send(&mut c, KEY_UP, b'A');
    }
}
