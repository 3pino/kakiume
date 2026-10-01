use super::*;

fn settings() -> Arc<Settings> {
    static SETTINGS: OnceLock<Arc<Settings>> = OnceLock::new();
    SETTINGS.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("kakiume-or-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.lua"), "return {romaji='romaji.lua'}").unwrap();
        std::fs::write(dir.join("romaji.lua"), r#"return {
          romaji={
            ZZ={alternatives={'かえりたい','かえたい'}},
            Q={parts={{alternatives={'かえり','かえ'}},{text='たい',convert=false}}},
            W={alternatives={'かえり','かえ'}},
            E={parts={'まえ',{alternatives={'かえり','かえ'}},'あと'}},
            ['L>D']={parts={{alternatives={'かえり','かえ'}},{text='たい',convert=false}}},
            R={macro='list'}, G={macro='parts'}, F={macro='delete'}, T={macro='bad'},
          },
          macros={
            list=function() return {{alternatives={'かえり','かえ'}},{text='たい',convert=false}} end,
            parts=function() return {parts={{alternatives={'かえり','かえ'}},{text='たい',convert=false}}} end,
            delete=function() return {delete=1} end,
            bad=function() return {{delete=1},{alternatives={'かえり','かえ'},text='bad'}} end,
          }
        }"#).unwrap();
        let settings = Arc::new(config::load(&dir.join("settings.lua"), false).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
        settings
    }).clone()
}

fn text(ctx: &mut KakiumeContext, keys: &str) {
    for ch in keys.chars() {
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
    }
}
fn command(ctx: &mut KakiumeContext, cmd: Command) -> Output {
    let mut commit = String::new();
    assert!(ctx.execute_command(cmd, &mut commit));
    ctx.output(true, commit)
}
fn key(ctx: &mut KakiumeContext, key: u32) -> Output {
    let out = ctx.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: key,
        modifiers: 0,
    });
    ctx.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: key,
        modifiers: 0,
    });
    out
}

#[test]
fn default_reading_commit_and_atomic_deletion() {
    let mut ctx = KakiumeContext::with_settings(settings());
    text(&mut ctx, "zz");
    assert_eq!(ctx.preedit(), "かえりたい");
    assert_eq!(command(&mut ctx, Command::Commit).commit, "かえりたい");
    text(&mut ctx, "zz");
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "");
    text(&mut ctx, "q");
    assert_eq!(ctx.preedit(), "かえりたい");
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "かえりた");
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "かえり");
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "");
    text(&mut ctx, "we");
    assert_eq!(ctx.preedit(), "かえりまえかえりあと");
    command(&mut ctx, Command::DeleteChar);
    command(&mut ctx, Command::DeleteChar);
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "かえりまえ");
    ctx.finish();
    text(&mut ctx, "ww");
    assert_eq!(ctx.preedit(), "かえりかえり");
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "かえり");
    let mut ordinary = KakiumeContext::with_settings(Arc::new(config::defaults().unwrap()));
    text(&mut ordinary, "kaeri");
    assert_eq!(ordinary.preedit(), "かえり");
    assert_eq!(command(&mut ordinary, Command::DeleteChar).preedit, "かえ");
}

#[test]
fn or_boundaries_fixed_suffix_and_cancel_preserve_provenance() {
    let mut ctx = KakiumeContext::with_settings(settings());
    text(&mut ctx, "e");
    command(&mut ctx, Command::Convert);
    assert_eq!(ctx.segments.len(), 3);
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(ctx.segments[0].reading, "まえ"); // Cannot absorb the OR atom.
    command(&mut ctx, Command::SegmentShorter);
    assert_eq!(ctx.segments.len(), 4);
    command(&mut ctx, Command::FocusNext);
    command(&mut ctx, Command::FocusNext);
    assert_eq!(ctx.segments[ctx.focused_segment].reading, "かえり");
    command(&mut ctx, Command::SegmentShorter);
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(ctx.segments[ctx.focused_segment].reading, "かえり");
    assert_eq!(ctx.candidates(), &["かえり", "かえ"]);
    let alt = command(&mut ctx, Command::NextCandidate);
    assert_eq!(alt.preedit, "まえかえあと");
    assert_eq!(
        (alt.focus_start, alt.focus_len),
        ("まえ".len(), "かえ".len())
    );
    command(&mut ctx, Command::Cancel);
    assert_eq!(ctx.preedit(), "まえかえりあと");
    command(&mut ctx, Command::DeleteChar);
    command(&mut ctx, Command::DeleteChar);
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "まえ");
    ctx.finish();
    text(&mut ctx, "q");
    command(&mut ctx, Command::Convert);
    assert!(ctx.segments[1].fixed);
    command(&mut ctx, Command::NextCandidate);
    assert_eq!(command(&mut ctx, Command::Commit).commit, "かえたい");
}

#[test]
fn chords_macro_actions_and_failures_keep_or_attributes() {
    let mut ctx = KakiumeContext::with_settings(settings());
    for trigger in [b'R', b'G'] {
        assert_eq!(key(&mut ctx, u32::from(trigger)).preedit, "かえりたい");
        command(&mut ctx, Command::Convert);
        command(&mut ctx, Command::NextCandidate);
        assert_eq!(command(&mut ctx, Command::Commit).commit, "かえたい");
    }
    ctx.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: u32::from(b'L'),
        modifiers: 0,
    });
    key(&mut ctx, u32::from(b'D'));
    ctx.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: u32::from(b'L'),
        modifiers: 0,
    });
    assert_eq!(ctx.preedit(), "かえりたい");
    ctx.finish();
    text(&mut ctx, "w");
    let failed = key(&mut ctx, u32::from(b'T'));
    assert_eq!(failed.status, 0);
    assert_eq!(failed.preedit, "かえり");
    command(&mut ctx, Command::Convert);
    assert_eq!(ctx.candidates(), &["かえり", "かえ"]);
    command(&mut ctx, Command::Cancel);
    assert_eq!(key(&mut ctx, u32::from(b'F')).preedit, "");
}

#[test]
fn invalid_alternatives_and_parts_are_rejected() {
    let dir = std::env::temp_dir().join(format!("kakiume-invalid-or-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.lua");
    std::fs::write(&path, "return {romaji='romaji.lua'}").unwrap();
    for rule in [
        "{alternatives={'かえり'}}",
        "{alternatives={}}",
        "{alternatives={'かえ','かえ'}}",
        "{alternatives={[1]='かえり',[3]='かえ'}}",
        "{alternatives={'かえり',''}}",
        "{alternatives={'かえり','かえ'},convert=false}",
        "{alternatives={'かえり','かえ'},reading='かえり'}",
        "{parts={{parts={'かえり','かえ'}}}}",
        "{parts={{macro='foo'}}}",
    ] {
        std::fs::write(
            dir.join("romaji.lua"),
            format!("return {{romaji={{Q={rule}}}}}"),
        )
        .unwrap();
        assert!(config::load(&path, false).is_err(), "{rule}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
