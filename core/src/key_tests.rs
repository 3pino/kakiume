use super::*;
use crate::config::{self, KeyScript};
use std::sync::atomic::{AtomicUsize, Ordering};

fn script(source: &str) -> KakiumeContext {
    script_with(source, None)
}
// The same with these key assignments (the text of a bindings.tsv; empty for none) instead of the standard ones.
fn keyed(keys: &str, source: &str) -> KakiumeContext {
    build(Some(keys), source, None, false)
}
// `"modifiers_policy": "pass"` in settings.jsonc.
fn keyed_pass(keys: &str, source: &str) -> KakiumeContext {
    build(Some(keys), source, None, true)
}
fn script_with(source: &str, dictionary: Option<crate::dictionary::Dictionary>) -> KakiumeContext {
    build(None, source, dictionary, false)
}
fn build(
    keys: Option<&str>,
    source: &str,
    dictionary: Option<crate::dictionary::Dictionary>,
    modifiers_pass: bool,
) -> KakiumeContext {
    let mut s = config::test_settings().unwrap();
    s.modifiers_pass = modifiers_pass;
    if let Some(keys) = keys {
        s.bindings = crate::bindings_tsv::parse(keys, "test bindings").unwrap();
    }
    s.dictionary = dictionary;
    s.conversion.backend = crate::neural::Backend::Dictionary;
    let def = KeyScript {
        source: Arc::from(source.as_bytes()),
        source_name: "test-keyevent.lua".into(),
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
fn event(c: &mut KakiumeContext, kind: u32, key: u32, mods: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind,
        codepoint: key,
        modifiers: mods,
    })
}
fn down(c: &mut KakiumeContext, key: u32) -> Output {
    event(c, KEY_DOWN, key, 0)
}
fn up(c: &mut KakiumeContext, key: u32) -> Output {
    event(c, KEY_UP, key, 0)
}
// A key may act when pressed or when released: report both.
fn both(first: Output, second: Output) -> Output {
    Output {
        commit: first.commit + &second.commit,
        consumed: first.consumed || second.consumed,
        ..second
    }
}
fn tap(c: &mut KakiumeContext, key: u32) -> Output {
    let pressed = down(c, key);
    both(pressed, up(c, key))
}
fn text(c: &mut KakiumeContext, s: &str) {
    for ch in s.chars() {
        event(c, TEXT, ch as u32, 0);
    }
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
const LOGGER: &str = r#"log={}
function keyevent()
  local a={}; for k in pairs(modifiers) do a[#a+1]=k end; table.sort(a)
  log[#log+1]=key..':'..table.concat(a,',')
  default()
end"#;

#[test]
fn release_orders_and_three_keys() {
    let a = b'A' as u32;
    let b = b'B' as u32;
    let d = b'C' as u32;
    let mut c = keyed("", LOGGER);
    assert_eq!(down(&mut c, a).preedit, "");
    down(&mut c, b);
    assert!(log(&c).is_empty());
    assert_eq!(up(&mut c, a).preedit, "あ");
    up(&mut c, b);
    assert_eq!(log(&c), ["A:", "B:"]);
    let mut c = keyed("", LOGGER);
    down(&mut c, a);
    down(&mut c, b);
    up(&mut c, b);
    up(&mut c, a);
    assert_eq!(log(&c), ["B:A"]);
    assert_eq!(c.preedit(), "あb");
    let mut c = keyed("", LOGGER);
    down(&mut c, a);
    down(&mut c, b);
    down(&mut c, d);
    up(&mut c, d);
    up(&mut c, b);
    up(&mut c, a);
    assert_eq!(log(&c), ["C:A,B"]);
    assert_eq!(c.preedit(), "あbc");
}
#[test]
fn held_modifiers_can_be_reused_without_reemitting_them() {
    let mut c = keyed("", LOGGER);
    down(&mut c, b'L' as u32);
    tap(&mut c, b'C' as u32);
    tap(&mut c, b'D' as u32);
    up(&mut c, b'L' as u32);
    assert_eq!(log(&c), ["C:L", "D:L"]);
    assert_eq!(c.preedit(), "lcd");
    let mut c = keyed(
        "",
        r#"function keyevent()
      if key=='C' and modifiers.L then insert{text='行く',reading='いく',convert=false}
      else default() end
    end"#,
    );
    down(&mut c, b'L' as u32);
    tap(&mut c, b'C' as u32);
    tap(&mut c, b'D' as u32);
    up(&mut c, b'L' as u32);
    assert_eq!(c.preedit(), "行くd");
    assert!(c.kana.0[0].fixed);
}
#[test]
fn space_modifier_suppresses_its_single_binding() {
    let mut c = script(
        r#"function keyevent()
      if key=='C' and modifiers.Space then insert{text='行く',reading='いく',convert=false}
      else default() end
    end"#,
    );
    text(&mut c, "ka");
    down(&mut c, 32);
    tap(&mut c, b'C' as u32);
    up(&mut c, 32);
    assert_eq!(c.preedit(), "か行く");
    assert!(!c.in_conversion());
}
#[test]
fn before_after_lookup_order_and_inapplicable_fallback() {
    let mut c = script(
        r#"log={}
function before_bindings()
 log[#log+1]='before:'..tostring(binding_command)
 if binding_command=='commit' then insert('前') end
end
function after_bindings()
 log[#log+1]='after:'..tostring(binding_command)..':'..tostring(binding_executed)
 if binding_command=='commit' then insert('後') end
end
function keyevent() log[#log+1]='key'; default() end"#,
    );
    let out = tap(&mut c, config::ENTER_KEY);
    assert_eq!(out.commit, "前");
    assert_eq!(out.preedit, "後");
    assert_eq!(log(&c), ["before:commit", "after:commit:true"]);
    let mut c = script(
        r#"log={}; function after_bindings()
      log[#log+1]=tostring(binding_command)..':'..tostring(binding_executed)
    end
    function keyevent() error('must not run for an inapplicable binding') end"#,
    );
    let out = tap(&mut c, 32);
    assert_eq!(out.commit, " ");
    assert_eq!(log(&c), ["convert:false"]);
    let out = tap(&mut c, config::ENTER_KEY);
    assert_eq!(out.commit, "");
    assert_eq!(
        c.keyboard
            .forward
            .iter()
            .map(|e| e.kind)
            .collect::<Vec<_>>(),
        [KEY_DOWN, KEY_UP]
    );
}
#[test]
fn binding_has_priority_and_exact_modifiers() {
    let mut c = keyed(
        "input L>C delete_char",
        r#"
      function keyevent() insert('custom') end"#,
    );
    text(&mut c, "ka"); // custom twice, because TEXT also enters keyevent
    c.raw.clear();
    c.kana.clear();
    c.raw.extend(config::Chord::tokens_from_str("ka"));
    down(&mut c, b'L' as u32);
    tap(&mut c, b'C' as u32);
    up(&mut c, b'L' as u32);
    assert_eq!(c.preedit(), "");
    let mut c = keyed(
        "input Space delete_all",
        r#"
      function keyevent() insert('custom') end"#,
    );
    down(&mut c, b'L' as u32);
    tap(&mut c, 32);
    up(&mut c, b'L' as u32);
    assert_eq!(c.preedit(), "custom");
}
#[test]
fn mode_locals_are_persistent_and_context_local() {
    let source = r#"local mode=''
    function keyevent()
      if key=='F1' then mode='p'
      elseif mode=='p' and key=='P' then insert{text='たい',convert=false}
      else mode=''; default() end
    end"#;
    let mut a = keyed("", source);
    let mut b = keyed("", source);
    tap(&mut a, config::F1_KEY);
    tap(&mut a, b'P' as u32);
    assert_eq!(a.preedit(), "たい");
    tap(&mut b, b'P' as u32);
    assert_eq!(b.preedit(), "p");
}
#[test]
fn default_and_text_keep_romaji_and_symbols() {
    for (keys, expected) in [
        ("kka", "っか"),
        ("konnnichiha", "こんにちは"),
        ("nka", "んか"),
        ("nn", "ん"),
        ("k", "k"),
    ] {
        let mut c = KakiumeContext::default();
        for ch in keys.chars() {
            tap(&mut c, ch.to_ascii_uppercase() as u32);
        }
        assert_eq!(c.preedit(), expected, "{keys}");
    }
    let mut c = KakiumeContext::default();
    tap(&mut c, b'!' as u32);
    tap(&mut c, b'?' as u32);
    assert_eq!(c.preedit(), "！？");
    tap(&mut c, 32);
    // Pairs restrict multi-symbol candidates to compatible sets.
    assert_eq!(c.candidates(), ["！？", "❗❓", "!?"]);
    assert!(!c.candidates().contains(&"⁉".into()));
    tap(&mut c, 32);
    assert_eq!(tap(&mut c, config::ENTER_KEY).commit, "❗❓");
    let mut c = KakiumeContext::default();
    tap(&mut c, b'[' as u32);
    tap(&mut c, b']' as u32);
    tap(&mut c, 32);
    assert!(c.candidates().contains(&"【】".into()));
    // Autocursor moves the caret left into matched brackets on commit.
    assert_eq!(tap(&mut c, config::ENTER_KEY).commit, "「」");
    assert_eq!(
        c.keyboard.forward.iter().map(|e| (e.kind, e.codepoint, e.physical)).collect::<Vec<_>>(),
        vec![
            (KEY_DOWN, config::LEFT_KEY, 0),
            (KEY_UP, config::LEFT_KEY, 0),
        ]
    );
    // Input with Japanese leaves "ー", "-", "～" for normal conversion.
    let mut c = KakiumeContext::default();
    tap(&mut c, b'A' as u32);
    tap(&mut c, b'-' as u32);
    assert_eq!(c.preedit(), "あー");
    tap(&mut c, 32);
    assert!(!c.candidates().contains(&"あ－".into()));
}
#[test]
fn intrinsic_repeat_and_no_extra_release() {
    let mut c = script(
        r#"log={}
      function before_bindings() log[#log+1]=tostring(binding_command)..':'..tostring(is_repeat) end
      function keyevent() default() end"#,
    );
    text(&mut c, "kakaka");
    down(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "かかか");
    down(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "かか");
    down(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "か");
    up(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "か");
    assert!(log(&c).ends_with(&["delete_char:true".into(), "delete_char:true".into()]));
    assert!(c.keyboard.forward.is_empty());
    assert_eq!(tap(&mut c, config::BACKSPACE_KEY).preedit, "");
}
#[test]
fn repeatable_key_used_as_modifier_does_not_delete() {
    let mut c = script(
        r#"function keyevent()
      if key=='C' and modifiers.Backspace then insert('後') else default() end
    end"#,
    );
    text(&mut c, "ka");
    down(&mut c, config::BACKSPACE_KEY);
    tap(&mut c, b'C' as u32);
    down(&mut c, config::BACKSPACE_KEY);
    up(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "か後");
}
#[test]
fn repeat_stops_when_context_changes_and_never_switches_command() {
    let mut c = keyed(
        "input Backspace delete_char",
        r#"
      function after_bindings() if is_repeat then command('convert') end end
      function keyevent() default() end"#,
    );
    text(&mut c, "kaka");
    down(&mut c, config::BACKSPACE_KEY);
    down(&mut c, config::BACKSPACE_KEY);
    assert!(c.in_conversion());
    let before = c.preedit();
    down(&mut c, config::BACKSPACE_KEY);
    up(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), before);
    assert!(c.in_conversion());
}
#[test]
fn lua_command_calls_do_not_start_repeat() {
    let mut c = script(
        r#"function keyevent()
      if key=='Q' then command('delete_char') else default() end
    end"#,
    );
    text(&mut c, "kaka");
    down(&mut c, b'Q' as u32);
    down(&mut c, b'Q' as u32);
    down(&mut c, b'Q' as u32);
    assert_eq!(c.preedit(), "かか");
    up(&mut c, b'Q' as u32);
    assert_eq!(c.preedit(), "か");
}
#[test]
fn command_prefix_is_locked_after_repeat_starts() {
    let mut c = script(
        r#"log={}; function keyevent()
      log[#log+1]=tostring(modifiers.Backspace); default() end"#,
    );
    text(&mut c, "kaka");
    down(&mut c, config::BACKSPACE_KEY);
    down(&mut c, config::BACKSPACE_KEY);
    tap(&mut c, b'A' as u32);
    up(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "かあ");
    assert_eq!(log(&c).last().unwrap(), "nil");
}
#[test]
fn injected_ctrl_shortcut_has_ordered_forwarding_and_balanced_release() {
    let mut c = KakiumeContext::default();
    assert!(down(&mut c, config::LCTRL_KEY).consumed);
    assert!(event(&mut c, KEY_DOWN, b'C' as u32, config::CTRL).consumed);
    assert!(event(&mut c, KEY_UP, b'C' as u32, config::CTRL).consumed);
    let forwarded = c.keyboard.forward.drain(..).collect::<Vec<_>>();
    assert_eq!(
        forwarded
            .iter()
            .map(|e| (e.kind, e.codepoint))
            .collect::<Vec<_>>(),
        [
            (KEY_DOWN, config::LCTRL_KEY),
            (KEY_DOWN, b'C' as u32),
            (KEY_UP, b'C' as u32)
        ]
    );
    assert!(up(&mut c, config::LCTRL_KEY).consumed);
    assert_eq!(c.keyboard.forward.pop_front().unwrap().kind, KEY_UP);
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn modifier_policy_is_global_and_not_automatically_linked_to_ime() {
    let mut c = keyed(
        "input F1 modifiers_pass\ninput F2 modifiers_hold\ninput Muhenkan ime_off\nimeoff F>G ime_on",
        r#"
      function keyevent() default() end"#,
    );
    assert!(c.keyboard.hold_modifiers);
    tap(&mut c, config::F1_KEY);
    assert!(!c.keyboard.hold_modifiers);
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!c.ime_enabled);
    assert!(!c.keyboard.hold_modifiers);
    assert!(!down(&mut c, b'W' as u32).consumed);
    assert!(!down(&mut c, b'W' as u32).consumed); // Game-style repeat stays native.
    assert!(!up(&mut c, b'W' as u32).consumed);
    assert!(!down(&mut c, b'F' as u32).consumed);
    tap(&mut c, b'G' as u32);
    assert!(c.ime_enabled);
    assert!(!up(&mut c, b'F' as u32).consumed);
    assert!(c.keyboard.forward.is_empty());
    tap(&mut c, config::F1_KEY + 1);
    assert!(c.keyboard.hold_modifiers);
}
#[test]
fn initial_hold_allows_off_state_ordinary_activation_without_leaking_prefix() {
    let mut c = keyed(
        "input Muhenkan ime_off\nimeoff F>G ime_on",
        r#"
      function keyevent() default() end"#,
    );
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!c.ime_enabled);
    assert!(down(&mut c, b'F' as u32).consumed);
    assert!(down(&mut c, b'G' as u32).consumed);
    up(&mut c, b'G' as u32);
    assert!(c.ime_enabled);
    up(&mut c, b'F' as u32);
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn passed_ctrl_is_not_replayed_and_policy_changes_do_not_steal_its_release() {
    let mut c = keyed(
        "input F1 modifiers_pass\ninput Muhenkan ime_off\nimeoff Ctrl>Space ime_on",
        r#"
      function after_bindings() if binding_command=='ime_on' then command('modifiers_hold') end end
      function keyevent() default() end"#,
    );
    tap(&mut c, config::F1_KEY);
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!down(&mut c, config::LCTRL_KEY).consumed);
    event(&mut c, KEY_DOWN, 32, config::CTRL);
    event(&mut c, KEY_UP, 32, config::CTRL);
    assert!(c.ime_enabled);
    assert!(!c.keyboard.hold_modifiers); // Activation does not run after_bindings.
    assert!(c.execute_command(Command::ModifiersHold, &mut String::new()));
    assert!(c.keyboard.hold_modifiers);
    assert!(!up(&mut c, config::LCTRL_KEY).consumed);
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn left_right_modifiers_and_release_order_are_distinct() {
    let mut c = keyed(
        "",
        r#"log={}; function keyevent()
      if key=='A' then log[#log+1]=tostring(modifiers.Shift)..':'..tostring(modifierslr.LShift)..':'..tostring(modifierslr.RShift) end
    end"#,
    );
    down(&mut c, config::LSHIFT_KEY);
    down(&mut c, config::RSHIFT_KEY);
    event(&mut c, KEY_DOWN, b'A' as u32, config::SHIFT);
    event(&mut c, KEY_UP, b'A' as u32, config::SHIFT);
    up(&mut c, config::LSHIFT_KEY);
    event(&mut c, KEY_DOWN, b'A' as u32, config::SHIFT);
    event(&mut c, KEY_UP, b'A' as u32, config::SHIFT);
    up(&mut c, config::RSHIFT_KEY);
    assert_eq!(log(&c), ["true:true:true", "true:nil:true"]);
}
#[test]
fn all_phases_roll_back_editor_commit_forwarding_and_routing_on_error() {
    let mut c = script(
        r#"local first=true
      function before_bindings()
        if key=='Q' and first then first=false; command('commit'); insert('bad'); command('modifiers_pass'); error('test failure') end
      end
      function keyevent() default() end"#,
    );
    text(&mut c, "ka");
    let failed = tap(&mut c, b'Q' as u32);
    assert_eq!(failed.preedit, "か");
    assert!(failed.commit.is_empty());
    assert!(c.keyboard.hold_modifiers);
    assert!(c.keyboard.forward.is_empty());
    assert!(unsafe { CStr::from_ptr(kakiume_last_error()) }
        .to_str()
        .unwrap()
        .contains("test failure"));
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "かあ");
    let mut c = script(
        r#"function after_bindings() if binding_command=='commit' then error('after') end end
      function keyevent() default() end"#,
    );
    text(&mut c, "ka");
    let out = tap(&mut c, config::ENTER_KEY);
    assert_eq!(out.preedit, "か");
    assert!(out.commit.is_empty());
}
#[test]
fn operation_validation_limits_and_instruction_budget_reset() {
    for body in [
        "while true do end",
        "for i=1,33 do insert('x') end",
        "insert{text='x',reading='a',convert=true}",
        "command('modifiers_hold','F')",
        "return {text='old'}",
    ] {
        let src=format!("local first=true; function keyevent() if key=='Q' and first then first=false; {body} else default() end end");
        let mut c = script(&src);
        text(&mut c, "ka");
        assert_eq!(tap(&mut c, b'Q' as u32).preedit, "か");
        assert_eq!(tap(&mut c, b'A' as u32).preedit, "かあ");
    }
}
#[test]
fn preflight_and_poll_never_call_lua() {
    let mut c=script("log={}; function before_bindings() log[#log+1]='called' end; function keyevent() default() end");
    let e = KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: b'A' as u32,
        modifiers: 0,
    };
    for _ in 0..20 {
        assert!(c.wants(&e));
        assert!(c.poll_neural().is_none());
    }
    assert!(log(&c).is_empty());
    c.handle(&e);
    assert!(log(&c).is_empty());
    up(&mut c, b'A' as u32);
    assert_eq!(log(&c), ["called"]);
}
#[test]
fn focus_loss_and_lost_release_do_not_finish_a_chord() {
    let mut c = keyed("", LOGGER);
    down(&mut c, b'A' as u32);
    unsafe {
        kakiume_suspend(&mut c);
    }
    up(&mut c, b'A' as u32);
    assert!(log(&c).is_empty());
    assert_eq!(c.preedit(), "");
    let e = ForwardEvent {
        kind: KEY_DOWN,
        codepoint: b'A' as u32,
        modifiers: 0,
        physical: 123,
        base: 0,
    };
    c.handle_physical(e);
    unsafe {
        kakiume_cancel_physical_key(&mut c, 123);
    }
    c.handle_physical(ForwardEvent { kind: KEY_UP, ..e });
    assert!(log(&c).is_empty());
}
#[test]
fn physical_identity_survives_shift_and_layout_changes() {
    let mut c = keyed("", LOGGER);
    c.handle_physical(ForwardEvent {
        kind: KEY_DOWN,
        codepoint: b'!' as u32,
        modifiers: config::SHIFT,
        physical: 42,
        base: 0,
    });
    c.handle_physical(ForwardEvent {
        kind: KEY_UP,
        codepoint: b'1' as u32,
        modifiers: 0,
        physical: 42,
        base: 0,
    });
    assert_eq!(log(&c), ["Exclam:"]);
    assert_eq!(c.preedit(), "！");
}
#[test]
fn multiple_inserts_keep_or_and_fixed_metadata_in_the_same_editor() {
    let mut c = script(
        r#"function keyevent()
      insert{alternatives={'かえり','かえ'}}; insert{text='たい',convert=false}
    end"#,
    );
    tap(&mut c, b'Q' as u32);
    assert_eq!(c.preedit(), "かえりたい");
    assert_eq!(c.kana.0[0].alternatives, ["かえり", "かえ"]);
    assert!(c.kana.0[1].fixed);
    let mut commit = String::new();
    c.execute_command(Command::Convert, &mut commit);
    c.execute_command(Command::CandidateNext, &mut commit);
    c.execute_command(Command::Commit, &mut commit);
    assert_eq!(commit, "かえたい");
}
#[test]
fn script_files_are_relative_validated_and_legacy_syntax_is_rejected() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "kakiume-keyscript-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.jsonc");
    std::fs::write(dir.join("romaji.tsv"), "# empty\n").unwrap();
    std::fs::write(&path, "{\"romaji\": \"romaji.tsv\", \"keyevent\": \"keys.lua\"}").unwrap();
    for source in [
        "function keyevent() end",
        "local x=1; function keyevent() insert(tostring(x)); x=x+1 end",
    ] {
        std::fs::write(dir.join("keys.lua"), source).unwrap();
        assert!(config::load(&path, false).is_ok());
    }
    for source in [
        "function keyevent(",
        "function keyevent() end; before_bindings=3",
        "bindings={input={Space='convert'}}; function keyevent() end",
        "bindings={}; function keyevent() end",
        "macros={}; function keyevent() end",
        "function keyevent() end; insert('startup')",
        "function keyevent() end; while true do end",
    ] {
        std::fs::write(dir.join("keys.lua"), source).unwrap();
        assert!(config::load(&path, false).is_err(), "{source}");
    }
    for source in ["{\"romaji\": \"romaji.tsv\", \"macros\": {}}", "{\"romaji\": \"old.lua\"}"] {
        std::fs::write(dir.join("old.lua"), "return {romaji={Q={macro='old'}}}").unwrap();
        std::fs::write(&path, source).unwrap();
        assert!(config::load(&path, false).is_err(), "{source}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn null_ffi_and_invalid_events_remain_safe() {
    unsafe {
        assert!(kakiume_handle_key(std::ptr::null_mut(), std::ptr::null()).is_null());
        assert!(kakiume_handle_physical_key(std::ptr::null_mut(), std::ptr::null()).is_null());
        assert_eq!(
            kakiume_take_forward_event(std::ptr::null_mut(), std::ptr::null_mut()),
            0
        );
    }
    let mut c = KakiumeContext::default();
    assert_eq!(event(&mut c, 1, b'A' as u32, 0).status, 1);
    assert_eq!(event(&mut c, KEY_DOWN, 0x120000, 0).status, 1);
}

#[test]
fn unordered_off_activation_captures_main_even_with_prefix_passthrough() {
    let mut c=keyed("input F1 modifiers_pass\ninput Muhenkan ime_off\nimeoff F+G ime_on", "function keyevent() default() end");
    tap(&mut c, config::F1_KEY);
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!down(&mut c, b'F' as u32).consumed);
    assert!(down(&mut c, b'G' as u32).consumed);
    up(&mut c, b'G' as u32);
    assert!(c.ime_enabled);
    assert!(!up(&mut c, b'F' as u32).consumed);
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn physical_release_needs_no_second_layout_translation() {
    let mut c = keyed("", LOGGER);
    c.handle_physical(ForwardEvent {
        kind: KEY_DOWN,
        codepoint: b'A' as u32,
        modifiers: 0,
        physical: 12,
        base: 0,
    });
    let out = c.handle_physical(ForwardEvent {
        kind: KEY_UP,
        codepoint: 0,
        modifiers: 0,
        physical: 12,
        base: 0,
    });
    assert_eq!(out.status, 0);
    assert_eq!(out.preedit, "あ");
    assert_eq!(log(&c), ["A:"]);
}
#[test]
fn shipped_scripts_load_and_the_user_mode_example_runs() {
    let mut c = script(include_str!("../../examples/macros2.lua"));
    tap(&mut c, config::F1_KEY);
    assert_eq!(tap(&mut c, b'P' as u32).preedit, "たい");
    assert!(c.kana.0[0].fixed);
    let mut c = script(include_str!("../../examples/keyevent.lua"));
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "あ");
}
#[test]
fn pipeline_errors_undo_queued_native_effects_and_delivery_ownership() {
    let mut c=script("function before_bindings() if key=='C' then default() end end; function after_bindings() if key=='C' then error('after replay') end end; function keyevent() default() end");
    down(&mut c, config::LCTRL_KEY);
    event(&mut c, KEY_DOWN, b'C' as u32, config::CTRL);
    event(&mut c, KEY_UP, b'C' as u32, config::CTRL);
    assert!(c.keyboard.forward.is_empty());
    assert!(up(&mut c, config::LCTRL_KEY).consumed);
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn repeat_exhaustion_never_deletes_host_text() {
    let mut c = KakiumeContext::default();
    text(&mut c, "ka");
    down(&mut c, config::BACKSPACE_KEY);
    for _ in 0..20 {
        down(&mut c, config::BACKSPACE_KEY);
    }
    up(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "");
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn operation_budget_spans_all_callbacks_and_lua_memory_is_bounded() {
    let mut c=script("local first=true; function before_bindings() if key=='Q' and first then for i=1,31 do insert('x') end end end; function keyevent() if key=='Q' and first then first=false; insert('y'); insert('z') else default() end end");
    text(&mut c, "ka");
    assert_eq!(tap(&mut c, b'Q' as u32).preedit, "か");
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "かあ");
    let mut c=script("local first=true; function keyevent() if key=='Q' and first then first=false; local s=string.rep('x',9*1024*1024) else default() end end");
    text(&mut c, "ka");
    assert_eq!(tap(&mut c, b'Q' as u32).preedit, "か");
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "かあ");
}
#[test]
fn text_api_passes_through_while_ime_is_off() {
    let mut c = KakiumeContext::default();
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!event(&mut c, TEXT, b'A' as u32, 0).consumed);
    assert_eq!(c.preedit(), "");
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn empty_binding_repeat_delegates_to_host_but_keeps_ordered_release() {
    let mut c = KakiumeContext::default();
    down(&mut c, config::BACKSPACE_KEY);
    down(&mut c, config::BACKSPACE_KEY);
    down(&mut c, config::BACKSPACE_KEY);
    assert!(up(&mut c, config::BACKSPACE_KEY).consumed);
    assert_eq!(
        c.keyboard
            .forward
            .iter()
            .map(|e| e.kind)
            .collect::<Vec<_>>(),
        [KEY_DOWN, KEY_DOWN, KEY_UP]
    );
    let mut c = KakiumeContext::default();
    down(&mut c, config::BACKSPACE_KEY);
    down(&mut c, config::BACKSPACE_KEY);
    tap(&mut c, b'A' as u32);
    down(&mut c, config::BACKSPACE_KEY);
    up(&mut c, config::BACKSPACE_KEY);
    assert_eq!(c.preedit(), "あ");
    assert_eq!(
        c.keyboard
            .forward
            .iter()
            .map(|e| e.kind)
            .collect::<Vec<_>>(),
        [KEY_DOWN, KEY_UP]
    );
}
fn native_tap(key: u32) -> [(u32, u32); 2] {
    [(KEY_DOWN, key), (KEY_UP, key)]
}
// The bundled settings with something typed, converted if asked.
fn typed(text_typed: &str, convert: bool) -> KakiumeContext {
    let mut c = KakiumeContext::default();
    text(&mut c, text_typed);
    if convert {
        tap(&mut c, b' ' as u32);
    }
    assert_eq!(c.in_conversion(), convert);
    c
}

#[test]
fn a_held_key_keeps_reaching_the_application() {
    use config::{DELETE_KEY, END_KEY, ENTER_KEY, HOME_KEY, PAGEDOWN_KEY, PAGEUP_KEY, TAB_KEY};
    // With nothing typed, while typing, and while converting.
    let states: [(&str, bool, &[u32]); 3] = [
        (
            "",
            false,
            &[DELETE_KEY, HOME_KEY, END_KEY, PAGEUP_KEY, PAGEDOWN_KEY, TAB_KEY, ENTER_KEY],
        ),
        (
            "ka",
            false,
            &[DELETE_KEY, HOME_KEY, END_KEY, PAGEUP_KEY, PAGEDOWN_KEY, TAB_KEY],
        ),
        ("ka", true, &[DELETE_KEY, HOME_KEY, END_KEY]),
    ];
    for (text_typed, convert, keys) in states {
        for &key in keys {
            let mut c = typed(text_typed, convert);
            let preedit = c.preedit();
            // The press and three OS repeats.
            for _ in 0..4 {
                let out = down(&mut c, key);
                assert!(out.consumed && out.commit.is_empty());
                assert_eq!(forwarded(&mut c), native_tap(key), "{key:#x} {text_typed} {convert}");
            }
            assert!(up(&mut c, key).consumed);
            assert!(forwarded(&mut c).is_empty());
            assert_eq!(c.preedit(), preedit);
            assert_eq!(c.in_conversion(), convert);
        }
    }
}

#[test]
fn a_held_space_with_nothing_typed_keeps_inserting_spaces() {
    let mut c = KakiumeContext::default();
    for _ in 0..4 {
        assert_eq!(down(&mut c, b' ' as u32).commit, " ");
    }
    assert_eq!(up(&mut c, b' ' as u32).commit, "");
    assert!(forwarded(&mut c).is_empty());
}

#[test]
fn a_held_enter_or_space_the_ime_used_sends_nothing() {
    // Enter commits what is typed or converted, and the hold adds no line break.
    for convert in [false, true] {
        let mut c = typed("ka", convert);
        assert_eq!(down(&mut c, config::ENTER_KEY).commit, "か");
        for _ in 0..3 {
            let out = down(&mut c, config::ENTER_KEY);
            assert!(out.consumed && out.commit.is_empty());
        }
        up(&mut c, config::ENTER_KEY);
        assert!(forwarded(&mut c).is_empty());
    }
    // Space converts; its hold inserts no space and moves no candidate.
    let mut c = typed("ka", false);
    let shown = down(&mut c, b' ' as u32).preedit;
    for _ in 0..3 {
        let out = down(&mut c, b' ' as u32);
        assert!(out.commit.is_empty());
        assert_eq!(out.preedit, shown);
    }
    assert!(c.in_conversion() && forwarded(&mut c).is_empty());
}

#[test]
fn keys_of_the_candidate_list_and_keys_the_ime_passes_on_while_typing_are_sent_once() {
    let sent_once = |c: &mut KakiumeContext, key: u32| {
        down(c, key);
        assert_eq!(forwarded(c), native_tap(key), "{key:#x}");
        for _ in 0..3 {
            assert!(down(c, key).commit.is_empty());
        }
        up(c, key);
        assert!(forwarded(c).is_empty(), "{key:#x}");
    };
    for key in [config::TAB_KEY, config::PAGEUP_KEY, config::PAGEDOWN_KEY] {
        let mut c = typed("ka", true);
        sent_once(&mut c, key);
        assert!(c.in_conversion());
    }
    // Without a binding Enter goes to the application while typing, once.
    let mut c = keyed("", "trigger='press'; function keyevent() default() end");
    text(&mut c, "ka");
    sent_once(&mut c, config::ENTER_KEY);
}

#[test]
fn a_hold_ends_when_the_input_changes() {
    for key in [config::HOME_KEY, config::ENTER_KEY] {
        let mut c = KakiumeContext::default();
        down(&mut c, key);
        assert_eq!(forwarded(&mut c), native_tap(key));
        text(&mut c, "ka");
        down(&mut c, key);
        assert!(forwarded(&mut c).is_empty());
        assert_eq!(c.preedit(), "か");
        // Back to nothing typed, the same hold stays ended.
        tap(&mut c, config::ESCAPE_KEY);
        assert_eq!(c.preedit(), "");
        down(&mut c, key);
        assert!(forwarded(&mut c).is_empty());
    }
}

// A key event with a physical key, as the adapters send it.
fn physical(c: &mut KakiumeContext, kind: u32, key: u32) -> Output {
    c.handle_physical(ForwardEvent {
        kind,
        codepoint: key,
        modifiers: 0,
        physical: key,
        base: 0,
    })
}
// What an adapter does with a held key when the application resets the input.
fn reset_holding(c: &mut KakiumeContext, key: u32) {
    c.keyboard.cancel(key);
    c.keyboard.suspend();
}

#[test]
fn a_reset_never_turns_an_enter_the_ime_used_into_a_run_of_line_breaks() {
    // The next repeat looks like a new press: it acts once, as a press does, and no more.
    let enter = config::ENTER_KEY;
    let mut c = typed("ka", false);
    assert_eq!(physical(&mut c, KEY_DOWN, enter).commit, "か");
    reset_holding(&mut c, enter);
    for _ in 0..3 {
        physical(&mut c, KEY_DOWN, enter);
    }
    assert_eq!(forwarded(&mut c), native_tap(enter));
    // After the release the key is followed again.
    physical(&mut c, KEY_UP, enter);
    for _ in 0..3 {
        physical(&mut c, KEY_DOWN, enter);
    }
    assert_eq!(forwarded(&mut c).len(), 6);
}

#[test]
fn a_hold_the_application_follows_goes_on_after_it_resets_the_input() {
    for key in [config::DELETE_KEY, config::TAB_KEY, config::ENTER_KEY] {
        let mut c = KakiumeContext::default();
        physical(&mut c, KEY_DOWN, key);
        assert_eq!(forwarded(&mut c), native_tap(key));
        reset_holding(&mut c, key);
        for _ in 0..3 {
            physical(&mut c, KEY_DOWN, key);
            assert_eq!(forwarded(&mut c), native_tap(key), "{key:#x}");
        }
    }
}

#[test]
fn a_held_key_with_a_modifier_is_sent_once() {
    for key in [
        config::DELETE_KEY,
        config::HOME_KEY,
        config::TAB_KEY,
        config::ENTER_KEY,
    ] {
        for (held, mods) in [
            (config::LSHIFT_KEY, config::SHIFT),
            (config::LCTRL_KEY, config::CTRL),
        ] {
            let mut c = KakiumeContext::default();
            down(&mut c, held);
            event(&mut c, KEY_DOWN, key, mods);
            let mut expected = vec![(KEY_DOWN, held)];
            expected.extend(native_tap(key));
            assert_eq!(forwarded(&mut c), expected, "{key:#x}");
            event(&mut c, KEY_DOWN, key, mods);
            assert!(forwarded(&mut c).is_empty(), "{key:#x}");
        }
        // Shift pressed during the hold: the repeats would be another shortcut.
        let mut c = KakiumeContext::default();
        down(&mut c, key);
        down(&mut c, config::LSHIFT_KEY);
        forwarded(&mut c);
        event(&mut c, KEY_DOWN, key, config::SHIFT);
        assert!(forwarded(&mut c).is_empty(), "{key:#x}");
    }
    let mut c = KakiumeContext::default();
    down(&mut c, config::LSHIFT_KEY);
    assert_eq!(event(&mut c, KEY_DOWN, b' ' as u32, config::SHIFT).commit, " ");
    assert_eq!(event(&mut c, KEY_DOWN, b' ' as u32, config::SHIFT).commit, "");
}

// Used the way a script types hiragana under Space and katakana under Escape.
const SPACE_AS_MODIFIER: &str = r#"trigger = "press"
passthrough = {"Left", "Right", "Up", "Down", "Backspace"}
function keyevent()
    if key == "Q" and modifiers.Shift then
        insert {text = "っ"}
    elseif modifiers.Space then
        default {script = "hiragana"}
    elseif modifiers.Escape then
        default {script = "katakana"}
    else
        default()
    end
end"#;

#[test]
fn a_held_key_the_script_reads_as_a_modifier_is_not_repeated() {
    let space = b' ' as u32;
    let mut c = script(SPACE_AS_MODIFIER);
    assert_eq!(down(&mut c, space).commit, " ");
    // Space stays down while the next key is chosen.
    for _ in 0..5 {
        assert_eq!(down(&mut c, space).commit, "");
    }
    assert!(forwarded(&mut c).is_empty());
    assert_eq!(tap(&mut c, b'A' as u32).preedit, "あ");
    up(&mut c, space);
    tap(&mut c, config::ESCAPE_KEY);
    // The keys it does not read still repeat.
    for key in [
        config::DELETE_KEY,
        config::HOME_KEY,
        config::TAB_KEY,
        config::ENTER_KEY,
    ] {
        for _ in 0..3 {
            down(&mut c, key);
            assert_eq!(forwarded(&mut c), native_tap(key), "{key:#x}");
        }
        up(&mut c, key);
    }

    // Enter read as a modifier: it is the one sent once, and Space repeats.
    let mut c = script(
        "trigger='press'; function keyevent() if modifiers.Enter then insert('x') else default() end end",
    );
    down(&mut c, config::ENTER_KEY);
    assert_eq!(forwarded(&mut c), native_tap(config::ENTER_KEY));
    down(&mut c, config::ENTER_KEY);
    assert!(forwarded(&mut c).is_empty());
    up(&mut c, config::ENTER_KEY);
    assert_eq!(down(&mut c, space).commit, " ");
    assert_eq!(down(&mut c, space).commit, " ");
}

#[test]
fn nothing_repeats_when_the_script_does_not_tell_which_keys_it_reads() {
    let mut c = script(
        "trigger='press'; function keyevent() for name in pairs(modifiers) do end; default() end",
    );
    assert_eq!(down(&mut c, b' ' as u32).commit, " ");
    assert_eq!(down(&mut c, b' ' as u32).commit, "");
    up(&mut c, b' ' as u32);
    for key in [config::DELETE_KEY, config::HOME_KEY, config::ENTER_KEY] {
        down(&mut c, key);
        assert_eq!(forwarded(&mut c), native_tap(key));
        down(&mut c, key);
        assert!(forwarded(&mut c).is_empty(), "{key:#x}");
        up(&mut c, key);
    }
}

#[test]
fn the_keys_a_script_reads_as_held_are_told_only_from_constant_names() {
    let read = |source: &str| {
        keyscript::held_names(source.as_bytes()).map(|names| {
            let mut names: Vec<_> = names.into_iter().map(str::to_owned).collect();
            names.sort();
            names
        })
    };
    let names = |list: &[&str]| Some(list.iter().map(|n| n.to_string()).collect::<Vec<_>>());
    // The bundled script reads none. Comments, strings and fields of other tables do not count.
    assert_eq!(read(include_str!("../../examples/keyevent.lua")), names(&[]));
    assert_eq!(
        read("-- modifiers\n--[[ pressed\n_G ]] x = 'modifiers' .. [==[ load ]==] .. \"\\\" pressed\""),
        names(&[])
    );
    assert_eq!(read("state.pressed = 1; obj:load()"), names(&[]));
    assert_eq!(
        read("if modifiers.Space or modifierslr['LShift'] or pressed . Enter then end"),
        names(&["Enter", "LShift", "Space"])
    );
    for source in [
        "for name in pairs(modifiers) do end",
        "local m = pressed",
        "local x = modifiers[key]",
        "local x = modifiers['Sp\\x61ce']",
        "local x = modifiers and modifiers.Space",
        "_G['modi' .. 'fiers'].Space = true",
        "local e = _ENV",
        "load('return modifiers')()",
        "::top:: pressed = nil",
        "x = a..pressed",
    ] {
        assert_eq!(read(source), None, "{source}");
    }
}

#[test]
fn a_held_character_is_typed_once() {
    let mut c = KakiumeContext::default();
    for _ in 0..4 {
        down(&mut c, b'A' as u32);
    }
    up(&mut c, b'A' as u32);
    assert_eq!(c.preedit(), "あ");
}

#[test]
fn a_held_delete_the_script_takes_never_reaches_the_application() {
    let mut c = script(
        "trigger='press'; function keyevent() if key=='Delete' then insert('x') else default() end end",
    );
    down(&mut c, config::DELETE_KEY);
    down(&mut c, config::DELETE_KEY);
    up(&mut c, config::DELETE_KEY);
    assert_eq!(c.preedit(), "x");
    assert!(forwarded(&mut c).is_empty());
}

#[test]
fn native_shift_enter_keeps_shift_and_explicit_side_bindings_match() {
    let mut c = KakiumeContext::default();
    down(&mut c, config::LSHIFT_KEY);
    event(&mut c, KEY_DOWN, config::ENTER_KEY, config::SHIFT);
    event(&mut c, KEY_UP, config::ENTER_KEY, config::SHIFT);
    assert_eq!(
        c.keyboard
            .forward
            .iter()
            .map(|e| e.codepoint)
            .collect::<Vec<_>>(),
        [config::LSHIFT_KEY, config::ENTER_KEY, config::ENTER_KEY]
    );
    assert!(up(&mut c, config::LSHIFT_KEY).consumed);
    assert_eq!(c.keyboard.forward.back().unwrap().kind, KEY_UP);
    let mut c=keyed("input LShift>Left delete_char\ninput RShift>Left delete_all", "function keyevent() default() end");
    text(&mut c, "kaka");
    down(&mut c, config::LSHIFT_KEY);
    event(&mut c, KEY_DOWN, config::LEFT_KEY, config::SHIFT);
    event(&mut c, KEY_UP, config::LEFT_KEY, config::SHIFT);
    up(&mut c, config::LSHIFT_KEY);
    assert_eq!(c.preedit(), "か");
    down(&mut c, config::RSHIFT_KEY);
    event(&mut c, KEY_DOWN, config::LEFT_KEY, config::SHIFT);
    event(&mut c, KEY_UP, config::LEFT_KEY, config::SHIFT);
    up(&mut c, config::RSHIFT_KEY);
    assert_eq!(c.preedit(), "");
    assert!(c.keyboard.forward.is_empty());
}

const PASSTHROUGH_KEYS: &str = "input Backspace delete_char\ninput Enter commit\ninput Space convert\nconversion Left focus_prev\nconversion Space candidate_next";
const PASSTHROUGH: &str = r#"passthrough={'Left','Backspace'}; log={}
function before_bindings() log[#log+1]='before' end
function keyevent() log[#log+1]='keyevent:'..key; default() end"#;
// Hook calls made after the typing that set the test up.
fn log_after(c: &KakiumeContext, typed: usize) -> Vec<String> {
    log(c)[typed..].to_vec()
}
fn forwarded(c: &mut KakiumeContext) -> Vec<(u32, u32)> {
    c.keyboard
        .forward
        .drain(..)
        .map(|e| (e.kind, e.codepoint))
        .collect()
}

#[test]
fn passthrough_key_is_native_from_the_press_and_runs_no_hooks() {
    let mut c = keyed(PASSTHROUGH_KEYS, PASSTHROUGH);
    text(&mut c, "ka");
    let typed = log(&c).len();
    assert!(!down(&mut c, config::LEFT_KEY).consumed);
    assert!(!down(&mut c, config::LEFT_KEY).consumed); // OS repeat stays native.
    assert!(!down(&mut c, config::LEFT_KEY).consumed);
    assert!(!up(&mut c, config::LEFT_KEY).consumed);
    assert!(c.keyboard.forward.is_empty());
    assert!(log_after(&c, typed).is_empty());
    // Other keys keep the ordinary path, including the hooks.
    tap(&mut c, config::RIGHT_KEY);
    assert_eq!(log_after(&c, typed), ["before", "keyevent:Right"]);
}

#[test]
fn binding_wins_over_passthrough_so_only_other_modifier_states_pass() {
    let mut c = keyed(PASSTHROUGH_KEYS, PASSTHROUGH);
    text(&mut c, "kaki");
    let typed = log(&c).len();
    // Plain Backspace is the input binding.
    assert!(down(&mut c, config::BACKSPACE_KEY).consumed);
    assert!(up(&mut c, config::BACKSPACE_KEY).consumed);
    assert_eq!(c.preedit(), "か");
    assert!(c.keyboard.forward.is_empty());
    assert_eq!(log_after(&c, typed), ["before"]);
    // Ctrl+Backspace is not bound: the held Ctrl is delivered first, then the
    // key, and the OS repeats and the release follow in order.
    assert!(down(&mut c, config::LCTRL_KEY).consumed);
    assert!(forwarded(&mut c).is_empty());
    assert!(event(&mut c, KEY_DOWN, config::BACKSPACE_KEY, config::CTRL).consumed);
    assert_eq!(
        forwarded(&mut c),
        [
            (KEY_DOWN, config::LCTRL_KEY),
            (KEY_DOWN, config::BACKSPACE_KEY)
        ]
    );
    assert!(event(&mut c, KEY_DOWN, config::BACKSPACE_KEY, config::CTRL).consumed);
    assert!(event(&mut c, KEY_DOWN, config::BACKSPACE_KEY, config::CTRL).consumed);
    assert_eq!(
        forwarded(&mut c),
        [
            (KEY_DOWN, config::BACKSPACE_KEY),
            (KEY_DOWN, config::BACKSPACE_KEY)
        ]
    );
    assert!(event(&mut c, KEY_UP, config::BACKSPACE_KEY, config::CTRL).consumed);
    assert!(up(&mut c, config::LCTRL_KEY).consumed);
    assert_eq!(
        forwarded(&mut c),
        [(KEY_UP, config::BACKSPACE_KEY), (KEY_UP, config::LCTRL_KEY)]
    );
    assert_eq!(c.preedit(), "か"); // The core text is untouched.
    assert_eq!(log_after(&c, typed), ["before"]); // No hook ran for the passthrough stroke.
}

#[test]
fn passthrough_after_a_passed_modifier_is_native_and_shift_is_kept() {
    let mut c = keyed(PASSTHROUGH_KEYS, PASSTHROUGH);
    command_pass(&mut c);
    text(&mut c, "ka");
    let typed = log(&c).len();
    assert!(!down(&mut c, config::LCTRL_KEY).consumed); // Delivered natively.
    assert!(!event(&mut c, KEY_DOWN, config::LEFT_KEY, config::CTRL).consumed);
    assert!(!event(&mut c, KEY_UP, config::LEFT_KEY, config::CTRL).consumed);
    assert!(!up(&mut c, config::LCTRL_KEY).consumed);
    assert!(c.keyboard.forward.is_empty());
    assert!(log_after(&c, typed).is_empty());
    // Held Shift: delivered behind-the-scenes in order with the key.
    let mut c = keyed(PASSTHROUGH_KEYS, PASSTHROUGH);
    text(&mut c, "ka");
    let typed = log(&c).len();
    assert!(down(&mut c, config::LSHIFT_KEY).consumed);
    assert!(event(&mut c, KEY_DOWN, config::LEFT_KEY, config::SHIFT).consumed);
    assert_eq!(
        forwarded(&mut c),
        [(KEY_DOWN, config::LSHIFT_KEY), (KEY_DOWN, config::LEFT_KEY)]
    );
    assert!(event(&mut c, KEY_UP, config::LEFT_KEY, config::SHIFT).consumed);
    assert!(up(&mut c, config::LSHIFT_KEY).consumed);
    assert_eq!(
        forwarded(&mut c),
        [(KEY_UP, config::LEFT_KEY), (KEY_UP, config::LSHIFT_KEY)]
    );
    assert!(log_after(&c, typed).is_empty());
}
fn command_pass(c: &mut KakiumeContext) {
    c.execute_command(config::Command::ModifiersPass, &mut String::new());
}

#[test]
fn passthrough_applies_only_to_the_input_context() {
    let mut c = keyed(PASSTHROUGH_KEYS, PASSTHROUGH);
    text(&mut c, "ka");
    tap(&mut c, b' ' as u32);
    assert!(c.in_conversion());
    // Left is bound in conversion: it still moves the clause focus.
    assert!(down(&mut c, config::LEFT_KEY).consumed);
    assert!(up(&mut c, config::LEFT_KEY).consumed);
    // IME off has its own table; passthrough names nothing extra there.
    let mut c = keyed(PASSTHROUGH_KEYS, PASSTHROUGH);
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!down(&mut c, config::LEFT_KEY).consumed);
}

#[test]
fn passthrough_setting_is_a_list_of_single_non_modifier_keys() {
    for bad in [
        "passthrough={'Ctrl>Left'}",
        "passthrough={'A+B'}",
        "passthrough={'Shift'}",
        "passthrough={'Left','Left'}",
        "passthrough='Left'",
        "passthrough={'NoSuchKey'}",
    ] {
        let source = format!("{bad}; function keyevent() default() end");
        let def = KeyScript {
            source: Arc::from(source.as_bytes()),
            source_name: "bad.lua".into(),
        };
        assert!(keyscript::Runtime::load(&def).is_err(), "{bad}");
    }
    let empty = KeyScript {
        source: Arc::from(b"passthrough={}; function keyevent() default() end".as_slice()),
        source_name: "empty.lua".into(),
    };
    assert_eq!(
        keyscript::Runtime::load(&empty).unwrap().passthrough(),
        Some(&Vec::new())
    );
}

#[test]
fn default_with_a_script_writes_the_key_in_that_script() {
    // Muhenkan held: katakana; L held: half-width alphabet following Shift.
    let mut c = script(
        r#"
function keyevent()
    if modifiers.Muhenkan then default {script = "katakana"}
    elseif modifiers.L and modifiers.Shift then default {script = "half_alphabet"}
    elseif modifiers.L then default {script = "alphabet", capital = true}
    else default() end
end
"#,
    );
    // Text typed before the script keeps its own script, even when it is
    // still in the romaji buffer (ka) or incomplete (k).
    for key in [b'K', b'A', b'K'] {
        tap(&mut c, u32::from(key));
    }
    assert_eq!(c.preedit(), "かk");
    down(&mut c, config::MUHENKAN_KEY);
    for key in [b'I', b'T', b'T', b'E'] {
        event(&mut c, KEY_DOWN, u32::from(key), 0);
        event(&mut c, KEY_UP, u32::from(key), 0);
    }
    up(&mut c, config::MUHENKAN_KEY);
    assert_eq!(c.preedit(), "かキッテ");
    assert_eq!(
        forwarded(&mut c),
        vec![],
        "the held key is the script's modifier, not input"
    );
    tap(&mut c, b'N' as u32);
    tap(&mut c, b'O' as u32);
    assert_eq!(c.preedit(), "かキッテの");
    // Alphabet scripts write the letter itself, without the romaji table.
    down(&mut c, b'L' as u32);
    for key in [b'A', b'B'] {
        event(&mut c, KEY_DOWN, u32::from(key), 0);
        event(&mut c, KEY_UP, u32::from(key), 0);
    }
    event(&mut c, KEY_DOWN, config::SHIFT_KEY, config::SHIFT);
    event(&mut c, KEY_DOWN, b'C' as u32, config::SHIFT);
    event(&mut c, KEY_UP, b'C' as u32, config::SHIFT);
    event(&mut c, KEY_DOWN, b'D' as u32, config::SHIFT);
    event(&mut c, KEY_UP, b'D' as u32, config::SHIFT);
    event(&mut c, KEY_UP, config::SHIFT_KEY, 0);
    up(&mut c, b'L' as u32);
    assert_eq!(c.preedit(), "かキッテのＡＢCD");
    assert!(
        c.kana.0.iter().all(|run| run.romaji.is_some()),
        "typed text stays convertible to alphabet"
    );
    assert_eq!(tap(&mut c, config::ENTER_KEY).commit, "かキッテのＡＢCD");
    // Arguments are validated when the script runs.
    let mut c = script(r#"function keyevent() default {script = "kanji"} end"#);
    tap(&mut c, b'A' as u32);
    assert!(LAST_ERROR.with(|e| e.borrow().to_str().unwrap().contains("script must be")));
    assert_eq!(c.preedit(), "");
}

#[test]
fn hiragana_script_is_fixed_and_never_converted() {
    let mut dict = crate::dictionary::Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    dict.max_reading = 4;
    for (reading, surface) in [("か", "蚊"), ("ふ", "札")] {
        dict.words
            .entry(reading.into())
            .or_default()
            .push(crate::dictionary::Word {
                surface: surface.into(),
                left: 1,
                right: 1,
                cost: 1,
            });
    }
    let mut c = script_with(
        r#"
function keyevent()
    if modifiers.Muhenkan then default {script = "hiragana"} else default() end
end
"#,
        Some(dict),
    );
    // Typed normally, "か" converts; typed with the key held it stays hiragana.
    tap(&mut c, b'K' as u32);
    tap(&mut c, b'A' as u32);
    drain_live(&mut c);
    assert_eq!(c.preedit(), "蚊");
    down(&mut c, config::MUHENKAN_KEY);
    tap(&mut c, b'H' as u32);
    tap(&mut c, b'U' as u32);
    up(&mut c, config::MUHENKAN_KEY);
    drain_live(&mut c);
    assert_eq!(c.preedit(), "蚊ふ");
    assert_eq!(tap(&mut c, config::ENTER_KEY).commit, "蚊ふ");
}

#[test]
fn katakana_script_is_fixed_and_never_converted() {
    let mut dict = crate::dictionary::Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    dict.max_reading = 4;
    for (reading, surface) in [("か", "蚊"), ("ふ", "札")] {
        dict.words
            .entry(reading.into())
            .or_default()
            .push(crate::dictionary::Word {
                surface: surface.into(),
                left: 1,
                right: 1,
                cost: 1,
            });
    }
    let mut c = script_with(
        r#"
function keyevent()
    if modifiers.Muhenkan then default {script = "katakana"} else default() end
end
"#,
        Some(dict),
    );
    tap(&mut c, b'K' as u32);
    tap(&mut c, b'A' as u32);
    down(&mut c, config::MUHENKAN_KEY);
    tap(&mut c, b'H' as u32);
    tap(&mut c, b'U' as u32);
    up(&mut c, config::MUHENKAN_KEY);
    drain_live(&mut c);
    assert_eq!(c.preedit(), "蚊フ");
    assert_eq!(tap(&mut c, config::ENTER_KEY).commit, "蚊フ");
}
fn drain_live(c: &mut KakiumeContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while c.neural.pending() {
        assert!(std::time::Instant::now() < deadline, "worker timed out");
        c.poll_neural();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
#[test]
fn script_modifiers_policy_pass_hands_ctrl_shortcuts_to_the_host_without_a_replay() {
    // Ctrl>Delete makes Ctrl a possible prefix. Held back, Ctrl+W is replayed behind the
    // modifier, which some hosts (fcitx5 on Wayland) turn into a bare W.
    for (pass, replayed) in [(false, true), (true, false)] {
        let script = "function keyevent() default() end";
        let keys = "input Ctrl>Delete forget_last";
        let mut c = if pass { keyed_pass(keys, script) } else { keyed(keys, script) };
        assert_eq!(c.keyboard.hold_modifiers, replayed);
        down(&mut c, config::LCTRL_KEY);
        let w = event(&mut c, KEY_DOWN, b'W' as u32, config::CTRL);
        assert_eq!(w.consumed, replayed, "consumed (hold={})", c.keyboard.hold_modifiers);
        event(&mut c, KEY_UP, b'W' as u32, config::CTRL);
        assert_eq!(!c.keyboard.forward.is_empty(), replayed, "forwarded");
        c.keyboard.forward.clear();
        // The binding still takes its own stroke.
        assert!(event(&mut c, KEY_DOWN, config::DELETE_KEY, config::CTRL).consumed);
        event(&mut c, KEY_UP, config::DELETE_KEY, config::CTRL);
        up(&mut c, config::LCTRL_KEY);
    }
}
#[test]
fn two_plain_keys_in_order_fire_when_the_second_is_released_not_the_first() {
    // Enter↓ Space↓ Space↑ (Enter still held): the command runs at Space↑.
    for off_by_key in [false, true] {
        let mut c = keyed(
            "input F1 modifiers_pass\ninput Muhenkan ime_off\nimeoff Enter>Space ime_on",
            r#"
      function keyevent() default() end"#,
        );
        if !off_by_key {
            tap(&mut c, config::F1_KEY + 1);
        } else {
            tap(&mut c, config::F1_KEY);
        }
        tap(&mut c, config::MUHENKAN_KEY);
        assert!(!c.ime_enabled);
        assert!(down(&mut c, config::ENTER_KEY).consumed || off_by_key);
        // Held long enough for the OS to repeat it.
        down(&mut c, config::ENTER_KEY);
        down(&mut c, config::ENTER_KEY);
        down(&mut c, 32);
        assert!(!c.ime_enabled, "not at Space↓");
        up(&mut c, 32);
        assert!(c.ime_enabled, "at Space↑, while Enter is still held (off_by_key={off_by_key})");
        up(&mut c, config::ENTER_KEY);
        assert!(c.ime_enabled);
    }
}
#[test]
fn prefix_key_with_os_modifier_is_not_held_back_or_replayed() {
    // Enter is half of Enter>Space, so it is a possible prefix, but Alt+Enter is no combination.
    for (key, mods) in [
        (config::LALT_KEY, config::ALT),
        (config::LSHIFT_KEY, config::SHIFT),
        (config::LCTRL_KEY, config::CTRL),
    ] {
        for off in [false, true] {
            let mut c = keyed(
                "input Muhenkan ime_off\ninput Enter>Space ime_off\nimeoff Enter>Space ime_on",
                r#"
      function keyevent() default() end"#,
            );
            if off {
                tap(&mut c, config::MUHENKAN_KEY);
            }
            assert!(down(&mut c, key).consumed);
            assert!(!event(&mut c, KEY_DOWN, config::ENTER_KEY, mods).consumed);
            assert!(!event(&mut c, KEY_UP, config::ENTER_KEY, mods).consumed);
            // Like any other shortcut key typed with a modifier, Enter itself is never replayed.
            assert!(c.keyboard.forward.iter().all(|e| e.codepoint != config::ENTER_KEY));
            up(&mut c, key);
            // Plain Enter is still held for Enter>Space.
            assert!(down(&mut c, config::ENTER_KEY).consumed);
        }
    }
}

#[test]
fn symbol_pairs_sync_across_clauses_and_ignore_unrelated_symbols() {
    let make_dict = || {
        let mut dict = crate::dictionary::Dictionary::default();
        dict.left_count = 2;
        dict.matrix = vec![0; 4];
        dict.max_reading = 4;
        for (reading, surface) in [("か", "蚊"), ("と", "と")] {
            dict.words
                .entry(reading.into())
                .or_default()
                .push(crate::dictionary::Word {
                    surface: surface.into(),
                    left: 1,
                    right: 1,
                    cost: 1,
                });
        }
        dict
    };

    // 1. Paired brackets sync across segments while an unrelated "。" stays untouched.
    let mut c = script_with("function keyevent() default() end", Some(make_dict()));
    for ch in b"[ka.]" {
        tap(&mut c, *ch as u32);
    }
    assert_eq!(c.preedit(), "「か。」");
    tap(&mut c, 32);
    drain_live(&mut c);
    tap(&mut c, 32);
    assert_eq!(c.focused_segment, 0);
    while c.candidates()[c.selected()] != "『" {
        tap(&mut c, 32);
    }
    assert_eq!(c.preedit(), "『蚊。』");
    while c.segments[c.focused_segment].reading != "」" {
        c.execute_command(config::Command::FocusNext, &mut String::new());
    }
    while c.candidates()[c.selected()] != "】" {
        tap(&mut c, 32);
    }
    assert_eq!(c.preedit(), "【蚊。】");
    assert_eq!(tap(&mut c, config::ENTER_KEY).commit, "【蚊。】");

    // 2. Repeated pairs in one composition all stay in [[pairs]] together.
    let mut c = script_with("function keyevent() default() end", Some(make_dict()));
    for ch in b"[ka]to[ka]" {
        tap(&mut c, *ch as u32);
    }
    tap(&mut c, 32);
    drain_live(&mut c);
    tap(&mut c, 32);
    while c.candidates()[c.selected()] != "『" {
        tap(&mut c, 32);
    }
    assert_eq!(c.preedit(), "『蚊』と『蚊』");

    // 3. Non-bracket punctuation sharing a [[pairs]] row also syncs across segments.
    let mut c = script_with("function keyevent() default() end", Some(make_dict()));
    for ch in b"ka,ka." {
        tap(&mut c, *ch as u32);
    }
    tap(&mut c, 32);
    drain_live(&mut c);
    while c.segments[c.focused_segment].reading != "、" {
        c.execute_command(config::Command::FocusNext, &mut String::new());
    }
    while c.candidates()[c.selected()] != "，" {
        tap(&mut c, 32);
    }
    assert_eq!(c.preedit(), "蚊，蚊．");
    while c.candidates()[c.selected()] != "," {
        tap(&mut c, 32);
    }
    assert_eq!(c.preedit(), "蚊,蚊.");
}

#[test]
fn win_v_with_swallowed_v_never_replays_win_in_either_ime_mode() {
    for source in [
        include_str!("../../examples/keyevent.lua"),
        "function keyevent() default() end",
    ] {
        for win in [config::LWIN_KEY, config::RWIN_KEY] {
            for off in [false, true] {
                for v_up_before_win_up in [false, true] {
                    let mut c = script(source);
                    if off {
                        tap(&mut c, config::MUHENKAN_KEY);
                        assert!(!c.ime_enabled);
                    }
                    // Windows consumes V down for Clipboard History before WH_GETMESSAGE sees it.
                    let w_down = event(&mut c, KEY_DOWN, win, config::WIN);
                    assert!(!w_down.consumed, "win={win} off={off}");
                    assert!(c.keyboard.forward.is_empty());
                    if v_up_before_win_up {
                        let v_up = event(&mut c, KEY_UP, b'V' as u32, config::WIN);
                        assert!(!v_up.consumed);
                    }
                    let w_up = event(&mut c, KEY_UP, win, 0);
                    assert!(!w_up.consumed, "win={win} off={off}");
                    assert!(
                        c.keyboard.forward.is_empty(),
                        "standalone Win replay must not be queued (win={win} off={off})"
                    );
                    if !v_up_before_win_up {
                        let v_up = event(&mut c, KEY_UP, b'V' as u32, 0);
                        assert!(!v_up.consumed);
                    }
                    assert_eq!(c.keyboard.pressed_count(), 0);
                    // Subsequent standalone Win tap also passes natively, and typing works.
                    assert!(!event(&mut c, KEY_DOWN, win, config::WIN).consumed);
                    assert!(!event(&mut c, KEY_UP, win, 0).consumed);
                    assert!(c.keyboard.forward.is_empty());
                    assert_eq!(c.keyboard.pressed_count(), 0);
                    if !off {
                        tap(&mut c, b'K' as u32);
                        tap(&mut c, b'A' as u32);
                        assert_eq!(c.preedit(), "か");
                    }
                }
            }
        }
    }
}

#[test]
fn win_v_when_v_reaches_core_and_other_win_combos_pass_through() {
    for win in [config::LWIN_KEY, config::RWIN_KEY] {
        for off in [false, true] {
            for win_up_first in [false, true] {
                let mut c = script(include_str!("../../examples/keyevent.lua"));
                if off {
                    tap(&mut c, config::MUHENKAN_KEY);
                }
                assert!(!event(&mut c, KEY_DOWN, win, config::WIN).consumed);
                // Press V and repeat/hold it while Win is down.
                for _ in 0..3 {
                    assert!(!event(&mut c, KEY_DOWN, b'V' as u32, config::WIN).consumed);
                }
                if win_up_first {
                    assert!(!event(&mut c, KEY_UP, win, 0).consumed);
                    assert!(!event(&mut c, KEY_UP, b'V' as u32, 0).consumed);
                } else {
                    assert!(!event(&mut c, KEY_UP, b'V' as u32, config::WIN).consumed);
                    assert!(!event(&mut c, KEY_UP, win, 0).consumed);
                }
                assert!(c.keyboard.forward.is_empty());
                assert!(c.preedit().is_empty(), "win={win} off={off} win_up_first={win_up_first}");
                assert_eq!(c.keyboard.pressed_count(), 0);
            }
        }
    }
    // Win+Shift+S, Win+Alt+D, Win+Ctrl+Left (companion key swallowed by Windows):
    // neither Win nor the second modifier is held or replayed.
    for mod_key in [config::LSHIFT_KEY, config::RSHIFT_KEY, config::LALT_KEY, config::LCTRL_KEY] {
        for off in [false, true] {
            for win_up_first in [false, true] {
                let mut c = script(include_str!("../../examples/keyevent.lua"));
                if off {
                    tap(&mut c, config::MUHENKAN_KEY);
                }
                assert!(!event(&mut c, KEY_DOWN, config::LWIN_KEY, config::WIN).consumed);
                assert!(!event(&mut c, KEY_DOWN, mod_key, config::WIN | keyboard::modifier(mod_key)).consumed);
                if win_up_first {
                    assert!(!event(&mut c, KEY_UP, config::LWIN_KEY, keyboard::modifier(mod_key)).consumed);
                    assert!(!event(&mut c, KEY_UP, mod_key, 0).consumed);
                } else {
                    assert!(!event(&mut c, KEY_UP, mod_key, config::WIN).consumed);
                    assert!(!event(&mut c, KEY_UP, config::LWIN_KEY, 0).consumed);
                }
                assert!(c.keyboard.forward.is_empty(), "mod_key={mod_key} off={off}");
                assert_eq!(c.keyboard.pressed_count(), 0);
            }
        }
    }
    // Shift pressed before Win (e.g. Shift+Win+S with S swallowed): releasing Win
    // must neither replay Win nor prematurely emit Shift down.
    let mut c = script(include_str!("../../examples/keyevent.lua"));
    assert!(event(&mut c, KEY_DOWN, config::LSHIFT_KEY, config::SHIFT).consumed);
    assert!(!event(&mut c, KEY_DOWN, config::LWIN_KEY, config::SHIFT | config::WIN).consumed);
    assert!(!event(&mut c, KEY_UP, config::LWIN_KEY, config::SHIFT).consumed);
    assert!(c.keyboard.forward.is_empty());
    assert!(event(&mut c, KEY_UP, config::LSHIFT_KEY, 0).consumed);
    assert_eq!(
        forwarded(&mut c),
        [(KEY_DOWN, config::LSHIFT_KEY), (KEY_UP, config::LSHIFT_KEY)]
    );
    assert_eq!(c.keyboard.pressed_count(), 0);
    // Win+Left (Left is in passthrough) and Win+. (symbol) also pass through directly.
    let mut c = script(include_str!("../../examples/keyevent.lua"));
    assert!(!event(&mut c, KEY_DOWN, config::LWIN_KEY, config::WIN).consumed);
    assert!(!event(&mut c, KEY_DOWN, config::LEFT_KEY, config::WIN).consumed);
    assert!(!event(&mut c, KEY_UP, config::LEFT_KEY, config::WIN).consumed);
    assert!(!event(&mut c, KEY_DOWN, b'.' as u32, config::WIN).consumed);
    assert!(!event(&mut c, KEY_UP, b'.' as u32, config::WIN).consumed);
    assert!(!event(&mut c, KEY_UP, config::LWIN_KEY, 0).consumed);
    assert!(c.keyboard.forward.is_empty());
    assert_eq!(c.keyboard.pressed_count(), 0);
}

#[test]
fn explicit_win_bindings_keep_working_only_for_their_bound_key_and_mode() {
    let mut c = keyed(
        "input Win>Space convert\ninput Muhenkan ime_off\nimeoff LWin>Space ime_on",
        "function keyevent() default() end",
    );
    // In input mode, generic Win binding still captures LWin and RWin.
    assert!(event(&mut c, KEY_DOWN, config::LWIN_KEY, config::WIN).consumed);
    assert!(event(&mut c, KEY_UP, config::LWIN_KEY, 0).consumed);
    c.keyboard.forward.clear();
    assert!(event(&mut c, KEY_DOWN, config::RWIN_KEY, config::WIN).consumed);
    assert!(event(&mut c, KEY_UP, config::RWIN_KEY, 0).consumed);
    c.keyboard.forward.clear();
    // In imeoff mode, only LWin is bound: RWin passes straight through.
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!c.ime_enabled);
    assert!(event(&mut c, KEY_DOWN, config::LWIN_KEY, config::WIN).consumed);
    assert!(event(&mut c, KEY_UP, config::LWIN_KEY, 0).consumed);
    c.keyboard.forward.clear();
    assert!(!event(&mut c, KEY_DOWN, config::RWIN_KEY, config::WIN).consumed);
    assert!(!event(&mut c, KEY_UP, config::RWIN_KEY, 0).consumed);
    assert!(c.keyboard.forward.is_empty());
    assert_eq!(c.keyboard.pressed_count(), 0);
    // An input-only Win binding does not capture Win when IME is off.
    let mut c = keyed(
        "input Win>Space convert\ninput Muhenkan ime_off",
        "function keyevent() default() end",
    );
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!event(&mut c, KEY_DOWN, config::LWIN_KEY, config::WIN).consumed);
    assert!(!event(&mut c, KEY_UP, config::LWIN_KEY, 0).consumed);
    assert!(c.keyboard.forward.is_empty());
    assert_eq!(c.keyboard.pressed_count(), 0);
    // Ctrl+C / Shift+Enter remain unchanged without Win held.
    let mut c = script(include_str!("../../examples/keyevent.lua"));
    assert!(event(&mut c, KEY_DOWN, config::LCTRL_KEY, config::CTRL).consumed);
    assert!(event(&mut c, KEY_DOWN, b'C' as u32, config::CTRL).consumed);
    assert!(event(&mut c, KEY_UP, b'C' as u32, config::CTRL).consumed);
    assert_eq!(
        forwarded(&mut c),
        [
            (KEY_DOWN, config::LCTRL_KEY),
            (KEY_DOWN, b'C' as u32),
            (KEY_UP, b'C' as u32),
        ]
    );
    assert!(event(&mut c, KEY_UP, config::LCTRL_KEY, 0).consumed);
    assert_eq!(forwarded(&mut c), [(KEY_UP, config::LCTRL_KEY)]);
}
