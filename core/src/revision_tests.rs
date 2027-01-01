use super::*;
use std::fs;

fn configured(romaji: &str, script: &str) -> KakiumeContext {
    keyed(romaji, None, script)
}
// The same with these key assignments (the text of a bindings.tsv; empty for none) instead of the standard ones.
fn configured_keys(romaji: &str, keys: &str, script: &str) -> KakiumeContext {
    keyed(romaji, Some(keys), script)
}
fn keyed(romaji: &str, keys: Option<&str>, script: &str) -> KakiumeContext {
    let path = std::env::temp_dir().join(format!(
        "kakiume-revision-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir_all(&path).unwrap();
    fs::write(
        path.join("settings.jsonc"),
        if keys.is_some() {
            "{\"romaji\": \"romaji.tsv\", \"keyevent\": \"keys.lua\", \"bindings\": \"bindings.tsv\"}"
        } else {
            "{\"romaji\": \"romaji.tsv\", \"keyevent\": \"keys.lua\"}"
        },
    )
    .unwrap();
    if let Some(keys) = keys {
        fs::write(path.join("bindings.tsv"), keys).unwrap();
    }
    fs::write(path.join("romaji.tsv"), romaji).unwrap();
    fs::write(path.join("keys.lua"), script).unwrap();
    let settings = config::load(&path.join("settings.jsonc"), false).unwrap();
    fs::remove_dir_all(path).unwrap();
    KakiumeContext::with_settings(Arc::new(settings))
}
fn event(ctx: &mut KakiumeContext, kind: u32, codepoint: u32) -> Output {
    ctx.handle(&KakiumeKeyEvent {
        kind,
        codepoint,
        modifiers: 0,
    })
}
fn tap(ctx: &mut KakiumeContext, key: u32) -> Output {
    event(ctx, KEY_DOWN, key);
    event(ctx, KEY_UP, key)
}
#[test]
fn romaji_is_required_and_replaces_the_entire_table() {
    let mut c = configured("KA\tカ\nN1\t一\n", "function keyevent() default() end");
    assert_eq!(c.settings.romaji.len(), 2);
    for ch in "kashi".chars() {
        event(&mut c, TEXT, ch as u32);
    }
    assert_eq!(c.preedit(), "カshi");
    assert_eq!(config::key_name(b'1' as u32), "N1");
    assert!(config::defaults().unwrap().romaji.is_empty());
}
#[test]
fn a_longer_rule_never_replaces_a_rule_whose_keys_are_typed() {
    let mut c = configured(
        "TH\tちょう\nTHI\tてぃ\nI\tい\nKK\tっ\tK\nKA\tか\nKU\tく\nCM\t動\tうご\t\\0\tk\n[[final]]\nN\tん\nTHN\tの\n",
        "function keyevent() default() end",
    );
    let mut typed = |keys: &str, preedits: &[&str], commit: &str| {
        for (key, preedit) in keys.bytes().zip(preedits) {
            assert_eq!(tap(&mut c, u32::from(key)).preedit, *preedit, "{keys}");
        }
        assert_eq!(tap(&mut c, config::ENTER_KEY).commit, commit, "{keys}");
    };
    typed("THI", &["t", "ちょう", "ちょうい"], "ちょうい");
    // The same for a rule of the end of the input: it does not take TH back.
    typed("THN", &["t", "ちょう", "ちょうn"], "ちょうん");
    // Input to keep and confirmed text still combine with the next key.
    typed("KKA", &["k", "っk", "っか"], "っか");
    typed("CMU", &["c", "動k", "動く"], "動く");
}
#[test]
fn named_sequential_keys_and_digits_are_unambiguous() {
    let mut c = configured_keys(
        "EnterA\tあ\nF12\t十二\nF1N2\t一と二\n",
        "",
        "function keyevent() default() end",
    );
    assert!(tap(&mut c, config::ENTER_KEY).preedit.is_empty());
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "あ");
    assert!(c.keyboard.forward.is_empty());
    assert_eq!(tap(&mut c, config::F1_KEY + 11).preedit, "あ十二");
    tap(&mut c, config::F1_KEY);
    assert_eq!(tap(&mut c, b'2' as u32).preedit, "あ十二一と二");
}
#[test]
fn failed_named_sequence_replays_once_and_focus_loss_discards_it() {
    let mut c = configured_keys(
        "EnterA\tあ\n",
        "",
        "function keyevent() default(); default() end",
    );
    tap(&mut c, config::ENTER_KEY);
    assert_eq!(tap(&mut c, b'B' as u32).preedit, "b");
    assert_eq!(
        c.keyboard
            .forward
            .iter()
            .map(|e| (e.kind, e.codepoint))
            .collect::<Vec<_>>(),
        vec![
            (KEY_DOWN, config::ENTER_KEY),
            (KEY_UP, config::ENTER_KEY),
        ]
    );
    c.keyboard.forward.clear();
    tap(&mut c, config::ENTER_KEY);
    unsafe {
        kakiume_suspend(&mut c);
    }
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "ba");
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn imeoff_uses_its_own_binding_table_without_a_command_whitelist() {
    let mut c = configured_keys("# empty\n", "input Muhenkan ime_off\nimeoff F1 delete_all\nimeoff Henkan ime_on", "function keyevent() if key=='F2' then assert(context=='imeoff'); insert('x') else default() end end");
    tap(&mut c, config::MUHENKAN_KEY);
    assert_eq!(c.context(), Context::ImeOff);
    assert!(tap(&mut c, config::F1_KEY + 1).preedit.is_empty());
    // Explicit core input can still be cleared through an off-state binding.
    c.kana.push_str("x");
    let out = tap(&mut c, config::F1_KEY);
    assert!(out.consumed && out.preedit.is_empty());
    tap(&mut c, config::HENKAN_KEY);
    assert_eq!(c.context(), Context::Input);
}
#[test]
fn modifier_sets_are_empty_tables_and_numeric_key_globals_use_n_names() {
    let mut c = configured_keys("# empty\n", "", "function keyevent() assert(type(modifiers)=='table' and next(modifiers)==nil); assert(type(modifierslr)=='table' and next(modifierslr)==nil); assert(key=='N0') end");
    tap(&mut c, b'0' as u32);
    assert!(LAST_ERROR.with(|e| e.borrow().as_bytes().is_empty()));
}
#[test]
fn os_modifiers_preserve_stage_order_and_symbol_bindings_have_explicit_priority() {
    let mut c = configured_keys(
        "# empty\n",
        "input Ctrl>Shift>A delete_all",
        "function keyevent() insert('x') end",
    );
    // Wrong OS-modifier order does not match, even though both are held.
    event(&mut c, KEY_DOWN, config::LSHIFT_KEY);
    event(&mut c, KEY_DOWN, config::LCTRL_KEY);
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "x");
    event(&mut c, KEY_UP, config::LCTRL_KEY);
    event(&mut c, KEY_UP, config::LSHIFT_KEY);
    event(&mut c, KEY_DOWN, config::LCTRL_KEY);
    event(&mut c, KEY_DOWN, config::LSHIFT_KEY);
    assert!(tap(&mut c, b'A' as u32).preedit.is_empty());
    let mut c = configured_keys("# empty\n", "input Exclam delete_all\ninput Shift>Exclam ime_off", "function keyevent() insert('x') end");
    tap(&mut c, b'A' as u32);
    event(&mut c, KEY_DOWN, config::LSHIFT_KEY);
    tap(&mut c, b'!' as u32);
    assert!(!c.ime_enabled);
}
#[test]
fn unified_token_matching_handles_mixed_and_held_sequences() {
    // Letter followed by special key (AEnter) and special key followed by letter (EnterA)
    let mut c = configured_keys(
        "AEnter\tあ\nEnterA\tい\nKA\tか\n",
        "",
        "function keyevent() default() end",
    );
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "a");
    assert_eq!(tap(&mut c, config::ENTER_KEY).preedit, "あ");
    assert!(c.keyboard.forward.is_empty());

    // Prefix letter (K) stays visible while Enter waits silently for A
    assert_eq!(tap(&mut c, b'K' as u32).preedit, "あk");
    assert_eq!(tap(&mut c, config::ENTER_KEY).preedit, "あk");
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "あkい");
    assert!(c.keyboard.forward.is_empty());

    // Holding Enter while tapping B forwards Enter to host and handles B as text
    let mut c = configured_keys(
        "EnterA\tい\n",
        "",
        "function keyevent() default() end",
    );
    event(&mut c, KEY_DOWN, config::ENTER_KEY);
    assert_eq!(tap(&mut c, b'B' as u32).preedit, "b");
    event(&mut c, KEY_UP, config::ENTER_KEY);
    assert_eq!(
        c.keyboard
            .forward
            .iter()
            .map(|e| (e.kind, e.codepoint))
            .collect::<Vec<_>>(),
        vec![
            (KEY_DOWN, config::ENTER_KEY),
            (KEY_UP, config::ENTER_KEY),
        ]
    );
}
