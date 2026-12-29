//! Cancelling conversion must not consume subsequent input-state deletion.
use super::*;

#[test]
fn backspace_deletes_after_either_cancel_key_before_or_after_live_reply() {
    for cancel_key in [config::ESCAPE_KEY, config::BACKSPACE_KEY] {
        for settle_live in [false, true] {
            let (mut ctx, _) = context(None, false);
            text(&mut ctx, "hashiwowataru");
            drain(&mut ctx);
            command(&mut ctx, b' ' as u32, 0);
            drain(&mut ctx);
            let original = ctx.live_input().0.text();
            command(&mut ctx, cancel_key, 0);
            assert!(!ctx.in_conversion());
            assert_eq!(ctx.context(), Context::Input);
            if settle_live {
                drain(&mut ctx);
            }
            let mut reading = original;
            while reading.pop().is_some() {
                let out = command(&mut ctx, config::BACKSPACE_KEY, 0);
                assert!(out.consumed && out.commit.is_empty());
                assert_eq!(ctx.live_input().0.text(), reading);
                assert!(ctx.pending_conversion.is_none() && ctx.conversion_layout.is_none());
                drain(&mut ctx);
                assert_eq!(ctx.live_input().0.text(), reading);
                assert!(!ctx.in_conversion() && ctx.candidates().is_empty());
                assert!(ctx.keyboard.forward.is_empty());
            }
            assert!(ctx.preedit().is_empty());
        }
    }
}

#[test]
fn held_backspace_can_cancel_then_a_new_press_repeats_deletion_to_empty() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    command(&mut ctx, b' ' as u32, 0);
    drain(&mut ctx);
    let event = |kind| KakiumeKeyEvent {
        kind,
        codepoint: config::BACKSPACE_KEY,
        modifiers: 0,
    };
    // The press cancels at once; the rest of the same hold deletes nothing.
    ctx.handle(&event(KEY_DOWN));
    assert!(!ctx.in_conversion());
    let reading = ctx.live_input().0.text();
    for _ in 0..3 {
        ctx.handle(&event(KEY_DOWN));
        assert!(!ctx.in_conversion());
        assert_eq!(ctx.live_input().0.text(), reading);
    }
    ctx.handle(&event(KEY_UP));
    assert!(!ctx.in_conversion());
    // A new press deletes when pressed, and its repeats delete on to the end.
    let mut reading = ctx.live_input().0.text();
    ctx.handle(&event(KEY_DOWN));
    reading.pop();
    assert_eq!(ctx.live_input().0.text(), reading);
    while reading.pop().is_some() {
        let out = ctx.handle(&event(KEY_DOWN));
        assert!(out.consumed && out.commit.is_empty());
        assert_eq!(ctx.live_input().0.text(), reading);
    }
    for _ in 0..3 {
        ctx.handle(&event(KEY_DOWN));
    }
    ctx.handle(&event(KEY_UP));
    drain(&mut ctx);
    assert!(ctx.preedit().is_empty() && ctx.keyboard.forward.is_empty());
    text(&mut ctx, "ka");
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert!(ctx.preedit().is_empty());
}

#[test]
fn deletion_after_cancel_invalidates_waiting_reconversion_and_late_live_reply() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    command(&mut ctx, b' ' as u32, 0);
    drain(&mut ctx);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    ctx.neural = neural::Client::with_evaluator(
        ctx.settings.clone(),
        Box::new(Mock {
            calls: Calls::default(),
            gate: Some((started_tx, release_rx)),
            fail: false,
        }),
    );
    command(&mut ctx, config::ESCAPE_KEY, 0);
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(ctx.live_input().0.text(), "はしをわた");
    command(&mut ctx, b' ' as u32, 0);
    assert!(ctx.pending_conversion.is_some());
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(ctx.live_input().0.text(), "はしをわ");
    assert!(ctx.pending_conversion.is_none() && ctx.conversion_layout.is_none());
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert!(!ctx.in_conversion());
    assert_eq!(ctx.live_input().0.text(), "はしをわ");
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    drain(&mut ctx);
    assert_eq!(ctx.live_input().0.text(), "はしを");
}

#[test]
fn deletion_after_cancel_preserves_fixed_attributes_and_removes_or_atomically() {
    let settings = config::test_settings().unwrap();
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    ctx.kana = InputText(vec![
        InputRun {
            text: "はし".into(),
            fixed: false,
            split: true,
            merge: true,
            reading: None,
            alternatives: vec![],
            romaji: None,
            closed: false,
        },
        InputRun {
            text: "ない".into(),
            fixed: true,
            split: true,
            merge: true,
            reading: Some("ない".into()),
            alternatives: vec![],
            romaji: None,
            closed: false,
        },
        InputRun {
            text: "かえり".into(),
            fixed: false,
            split: false,
            merge: false,
            reading: None,
            alternatives: vec!["かえり".into(), "かえ".into()],
            romaji: None,
            closed: false,
        },
    ]);
    command(&mut ctx, b' ' as u32, 0);
    assert!(ctx.in_conversion());
    command(&mut ctx, config::ESCAPE_KEY, 0);
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(ctx.kana.text(), "はしない");
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(ctx.kana.text(), "はしな");
    assert!(
        ctx.kana.0[1].fixed
            && ctx.kana.0[1].split
            && ctx.kana.0[1].merge
            && ctx.kana.0[1].reading.is_none()
    );
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(ctx.kana.text(), "は");
    assert!(ctx.keyboard.forward.is_empty());
}

#[test]
fn deleting_a_kana_keeps_the_romaji_left_before_it() {
    let mut c = KakiumeContext::default();
    for key in "gta".chars() {
        c.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: key as u32,
            modifiers: 0,
        });
    }
    assert_eq!(c.preedit(), "gた");
    assert!(c.execute_command(config::Command::DeleteChar, &mut String::new()));
    assert_eq!(c.preedit(), "g");
    assert_eq!(config::Chord::tokens_to_string(&c.raw), "g");
    c.handle(&KakiumeKeyEvent {
        kind: TEXT,
        codepoint: 'a' as u32,
        modifiers: 0,
    });
    assert_eq!(c.preedit(), "が");
}

#[test]
fn deleting_romaji_shortens_by_one_displayed_character() {
    for (typed, shown_after) in [
        ("ka", ""),
        ("kak", "か"),
        ("kka", "っ"),
        ("nn", ""),
        ("n", ""),
    ] {
        let mut c = KakiumeContext::default();
        for key in typed.chars() {
            c.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: key as u32,
                modifiers: 0,
            });
        }
        assert!(
            c.execute_command(config::Command::DeleteChar, &mut String::new()),
            "{typed}"
        );
        assert_eq!(c.preedit(), shown_after, "{typed}");
    }
}
