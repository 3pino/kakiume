use super::*;

#[test]
fn subset_alias_macros_behave_like_explicit_chords() {
    let dir = std::env::temp_dir().join(format!("kakiume-subset-alias-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
    let load = |rules: &str| {
        std::fs::write(dir.join("romaji.lua"), format!("return {{romaji={{{rules}}},macros={{negative=function() return {{text='ない',convert=false}} end}}}}")).unwrap();
        Arc::new(config::load(&dir.join("settings.lua"), false).unwrap())
    };
    let alias = load("['Y>W|E|R']={macro='negative'}");
    let explicit = load(
        &["Y>W", "Y>E", "Y>R", "Y>W+E", "Y>W+R", "Y>E+R", "Y>W+E+R"]
            .iter()
            .map(|pattern| format!("['{pattern}']={{macro='negative'}}"))
            .collect::<Vec<_>>()
            .join(","),
    );
    assert_eq!(alias.chords, explicit.chords);
    assert_eq!(alias.user_chords, explicit.user_chords);
    for keys in [
        "W", "E", "R", "WE", "EW", "WR", "RW", "ER", "RE", "WER", "WRE", "EWR", "ERW", "RWE", "REW",
    ] {
        for reverse_release in [false, true] {
            let mut a = KakiumeContext::with_settings(alias.clone());
            let mut b = KakiumeContext::with_settings(explicit.clone());
            let presses: Vec<_> = format!("Y{keys}").bytes().map(u32::from).collect();
            let mut releases = presses.clone();
            if reverse_release {
                releases.reverse();
            }
            for event in presses
                .iter()
                .map(|key| down(*key))
                .chain(releases.into_iter().map(|codepoint| KakiumeKeyEvent {
                    kind: KEY_UP,
                    codepoint,
                    modifiers: 0,
                }))
            {
                let x = a.handle(&event);
                let y = b.handle(&event);
                assert_eq!(
                    (x.status, x.consumed, &x.preedit, &x.commit, &x.candidates),
                    (y.status, y.consumed, &y.preedit, &y.commit, &y.candidates),
                    "{keys}"
                );
                assert!(x.commit.is_empty());
            }
            assert_eq!(a.preedit(), "ない", "{keys}");
            assert_eq!(
                a.history.last().unwrap().keys,
                b.history.last().unwrap().keys
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn macros_merge_across_files_with_later_definitions_and_isolated_locals() {
    let dir = std::env::temp_dir().join(format!("kakiume-macro-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.lua");
    std::fs::write(&path, "return {romaji={'first.lua','second.lua'}}").unwrap();
    std::fs::write(dir.join("first.lua"), "local count=0; return {romaji={Q={macro='shared'},M={macro='later'},N={macro='first_only'},X={macro='unused'},Z='古'},macros={shared=function() return '旧' end,first_only=function() count=count+1; return '前'..count end}}").unwrap();
    std::fs::write(dir.join("second.lua"), "local count=0; return {romaji={X='新',Z={macro='shared'}},macros={shared=function() count=count+1; return '後'..count end,later=function() return '追加' end}}").unwrap();
    let settings = Arc::new(config::load(&path, false).unwrap());
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    for (key, expected) in [
        ('Q', "後1"),
        ('Z', "後2"),
        ('N', "前1"),
        ('M', "追加"),
        ('Q', "後3"),
        ('N', "前2"),
        ('X', "新"),
    ] {
        assert_eq!(ctx.handle(&down(key as u32)).preedit, expected);
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: key as u32,
            modifiers: 0,
        });
        ctx.finish();
    }
    let mut other = KakiumeContext::with_settings(settings);
    assert_eq!(other.handle(&down('Q' as u32)).preedit, "後1");
    std::fs::write(
        &path,
        "return {romaji={'first.lua','second.lua'},macros={shared=function() return '設定' end}}",
    )
    .unwrap();
    let mut final_override =
        KakiumeContext::with_settings(Arc::new(config::load(&path, false).unwrap()));
    assert_eq!(final_override.handle(&down('Q' as u32)).preedit, "設定");
    std::fs::remove_dir_all(dir).unwrap();
}

fn settings() -> Arc<Settings> {
    static SETTINGS: OnceLock<Arc<Settings>> = OnceLock::new();
    SETTINGS
        .get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("kakiume-macros-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
            std::fs::write(
                dir.join("romaji.lua"),
                r#"
assert(preedit_text == '' and raw_text == '' and pending_text == '')
assert(context == 'input' and #history == 0 and #held_keys == 0)
assert(input == nil and state == nil and previous_input == nil and matched_keys == nil)
local count = 0
return {
  romaji = {
    ["L>D"] = {macro='negative'},
    ["L>H"] = {macro='past'},
    ["Q>R"] = {macro='count'},
    ["Q>R>T"] = {macro='long'},
    ["Ctrl+J"] = {macro='count'},
    ["L>X"] = {macro='bad'},
    ["L>V"] = {macro='overflow'},
    ["L>B"] = {macro='loop'},
    ["L>C"] = {macro='throw'},
    ["L>F"] = {macro='fixed'},
  },
  macros = {
    negative = function(...)
      assert(select('#', ...) == 0)
      assert(input == nil and state == nil and previous_input == nil and matched_keys == nil)
      assert(context == 'input' or context == 'conversion')
      assert(held_keys[1] == 'L' and held_keys[2] == 'D')
      local previous = history[1]
      if previous and previous.kind == 'key'
          and previous.key == 'K' and pending_text == 'k' then
        assert(raw_text:sub(-1) == 'k' and preedit_text:sub(-1) == 'k')
        return {{delete=1}, {romaji='ka'}, {text='ない', convert=false}}
      end
      return {text='ない', convert=false}
    end,
    past = function()
      local prev = history[1]
      assert(prev.kind == 'chord' and prev.keys[1] == 'L' and prev.keys[2] == 'D')
      return {{delete=1}, {text='かった', convert=false}}
    end,
    count = function()
      assert(type(preedit_text) == 'string' and type(raw_text) == 'string' and type(pending_text) == 'string')
      assert(type(history) == 'table' and type(held_keys) == 'table')
      count = count + 1
      preedit_text = nil; raw_text = nil; pending_text = nil
      history = nil; held_keys = nil -- Snapshot globals are refreshed next call.
      return tostring(count)
    end,
    long = function() return {romaji='kanji'} end,
    bad = function() return {{delete=1}, {text='新', extra=true}} end,
    overflow = function() return {{delete=1}, {delete=256}, {text='新'}} end,
    loop = function() while true do end end,
    throw = function() error('intentional failure') end,
    fixed = function() return {text='漢字', reading='かんじ', convert=false} end,
  },
}
"#,
            )
            .unwrap();
            let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
            std::fs::remove_dir_all(dir).unwrap();
            settings
        })
        .clone()
}
fn context() -> KakiumeContext {
    KakiumeContext::with_settings(settings())
}
fn down(key: u32) -> KakiumeKeyEvent {
    KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: key,
        modifiers: 0,
    }
}
fn chord(ctx: &mut KakiumeContext, keys: &str) -> Output {
    for ch in keys.chars() {
        assert!(ctx.handle(&down(ch as u32)).consumed);
    }
    let mut out = ctx.output(false, String::new());
    for ch in keys.chars().rev() {
        out = ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: ch as u32,
            modifiers: 0,
        });
        assert!(out.commit.is_empty());
    }
    out
}
fn command(ctx: &mut KakiumeContext, command: Command) -> Output {
    let mut commit = String::new();
    assert!(ctx.execute_command(command, &mut commit));
    ctx.output(true, commit)
}

#[test]
fn argumentless_global_state_and_atomic_tail_edits() {
    let mut ctx = context();
    ctx.handle(&down(b'K' as u32));
    assert_eq!(chord(&mut ctx, "LD").preedit, "かない");
    assert_eq!(ctx.kana.0.len(), 2);
    assert!(!ctx.kana.0[0].fixed);
    assert!(ctx.kana.0[1].fixed);
    assert_eq!(chord(&mut ctx, "LH").preedit, "かなかった");
    assert_eq!(command(&mut ctx, Command::Commit).commit, "かなかった");
    assert!(ctx.history.is_empty());
    assert_eq!(chord(&mut ctx, "LF").preedit, "漢字");
    assert_eq!(ctx.kana.0[0].reading.as_deref(), Some("かんじ"));
    assert!(command(&mut ctx, Command::Convert).candidates.is_empty());
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "漢");
    assert!(ctx.kana.0[0].fixed);
}

#[test]
fn wants_never_executes_macros_and_vms_are_session_local() {
    let mut a = context();
    let mut b = context();
    for _ in 0..20 {
        assert!(a.wants(&down(b'Q' as u32)));
    }
    a.handle(&down(b'Q' as u32));
    for _ in 0..20 {
        assert!(a.wants(&down(b'R' as u32)));
    }
    assert_eq!(a.handle(&down(b'R' as u32)).preedit, ""); // Ambiguous short code.
    for _ in 0..20 {
        assert!(a.wants(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: b'R' as u32,
            modifiers: 0
        }));
    }
    a.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: b'R' as u32,
        modifiers: 0,
    });
    assert_eq!(a.preedit(), "1");
    a.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: b'Q' as u32,
        modifiers: 0,
    });
    assert_eq!(chord(&mut a, "QR").preedit, "12");
    assert_eq!(chord(&mut b, "QR").preedit, "1");
    assert_eq!(chord(&mut b, "QRT").preedit, "1かんじ");
    let modified = KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: b'J' as u32,
        modifiers: config::CTRL,
    };
    for _ in 0..20 {
        assert!(b.wants(&modified));
    }
    assert_eq!(b.handle(&modified).preedit, "1かんじ2");
}

#[test]
fn failures_do_not_delete_or_commit_existing_input_and_budget_resets() {
    let mut ctx = context();
    ctx.handle(&down(b'A' as u32));
    for code in ["LX", "LV", "LB", "LC"] {
        let out = chord(&mut ctx, code);
        assert_eq!(out.status, 0); // Must not trigger TSF's destructive edit recovery.
        assert_eq!(out.preedit, "あ");
        assert_eq!(out.commit, "");
        assert!(!unsafe { CStr::from_ptr(kakiume_last_error()) }
            .to_bytes()
            .is_empty());
    }
    assert_eq!(chord(&mut ctx, "LD").preedit, "あない");
    assert!(unsafe { CStr::from_ptr(kakiume_last_error()) }
        .to_bytes()
        .is_empty());
    for _ in 0..110 {
        chord(&mut ctx, "QR");
    } // Instruction budget is per invocation.
    assert!(unsafe { CStr::from_ptr(kakiume_last_error()) }
        .to_bytes()
        .is_empty());
}

#[test]
fn conversion_edits_are_rejected_without_losing_selected_text() {
    let mut ctx = context();
    ctx.handle(&down(b'A' as u32));
    command(&mut ctx, Command::Convert);
    let original = ctx.preedit();
    assert_eq!(chord(&mut ctx, "LD").preedit, original);
    assert!(ctx.in_conversion());
    assert_eq!(command(&mut ctx, Command::Commit).commit, original);
}
