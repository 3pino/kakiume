use super::*;
use std::fs;

fn configured(romaji: &str, script: &str) -> KakiumeContext {
    let path = std::env::temp_dir().join(format!(
        "kakiume-revision-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir_all(&path).unwrap();
    fs::write(
        path.join("settings.lua"),
        "return {romaji='romaji.lua',keyevent='keys.lua'}",
    )
    .unwrap();
    fs::write(
        path.join("romaji.lua"),
        format!("return {{romaji={romaji}}}"),
    )
    .unwrap();
    fs::write(path.join("keys.lua"), script).unwrap();
    let settings = config::load(&path.join("settings.lua"), false).unwrap();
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
    let mut c = configured("{KA='カ',N1='一'}", "function keyevent() default() end");
    assert_eq!(c.settings.romaji.len(), 2);
    for ch in "kashi".chars() {
        event(&mut c, TEXT, ch as u32);
    }
    assert_eq!(c.preedit(), "カshi");
    assert_eq!(config::key_name(b'1' as u32), "N1");
    assert!(config::defaults().unwrap().romaji.is_empty());
}
#[test]
fn named_sequential_keys_and_digits_are_unambiguous() {
    let mut c = configured(
        "{EnterA='あ',F12='十二',F1N2='一と二'}",
        "bindings={}; function keyevent() default() end",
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
    let mut c = configured(
        "{EnterA='あ'}",
        "bindings={}; function keyevent() default(); default() end",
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
    let mut c=configured("{}", "bindings={input={Muhenkan='ime_off'},imeoff={F1='delete_all',Henkan='ime_on'}}; function keyevent() if key=='F2' then assert(context=='imeoff'); insert('x') else default() end end");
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
    let mut c=configured("{}", "bindings={}; function keyevent() assert(type(modifiers)=='table' and next(modifiers)==nil); assert(type(modifierslr)=='table' and next(modifierslr)==nil); assert(key=='N0') end");
    tap(&mut c, b'0' as u32);
    assert!(LAST_ERROR.with(|e| e.borrow().as_bytes().is_empty()));
}
#[test]
fn os_modifiers_preserve_stage_order_and_symbol_bindings_have_explicit_priority() {
    let mut c = configured(
        "{}",
        "bindings={input={['Ctrl>Shift>A']='delete_all'}}; function keyevent() insert('x') end",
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
    let mut c=configured("{}", "bindings={input={Exclam='delete_all',['Shift>Exclam']='ime_off'}}; function keyevent() insert('x') end");
    tap(&mut c, b'A' as u32);
    event(&mut c, KEY_DOWN, config::LSHIFT_KEY);
    tap(&mut c, b'!' as u32);
    assert!(!c.ime_enabled);
}
#[test]
fn unified_token_matching_handles_mixed_and_held_sequences() {
    // Letter followed by special key (AEnter) and special key followed by letter (EnterA)
    let mut c = configured(
        "{AEnter='あ',EnterA='い',KA='か'}",
        "bindings={}; function keyevent() default() end",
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
    let mut c = configured(
        "{EnterA='い'}",
        "bindings={}; function keyevent() default() end",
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
