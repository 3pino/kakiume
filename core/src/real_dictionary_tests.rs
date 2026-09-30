//! Opt-in checks against an existing compiled dictionary, never a generated fixture.
use super::*;

#[test]
#[ignore = "set KAKIUME_TEST_DICTIONARY to an existing Mozc .kdict"]
fn fixed_context_with_real_dictionary() {
    let path = std::env::var_os("KAKIUME_TEST_DICTIONARY")
        .expect("KAKIUME_TEST_DICTIONARY must point to an existing .kdict");
    let dict = Dictionary::load_compiled(Path::new(&path)).unwrap();
    let mut changed = 0;
    for (reading, fixed_reading, surface) in [
        ("わから", "ない", "ない"),
        ("たかく", "ない", "ない"),
        ("おもしろく", "ない", "ない"),
        ("でき", "ない", "ない"),
        ("いか", "ない", "ない"),
        ("み", "ない", "ない"),
        ("いい", "かんじ", "感じ"),
        ("むずかしい", "かんじ", "漢字"),
    ] {
        let parts = [
            search::ContextPart {
                reading,
                fixed_surface: None,
            },
            search::ContextPart {
                reading: fixed_reading,
                fixed_surface: Some(surface),
            },
        ];
        let independent = dict.candidates(reading, 9);
        let contextual = search::contextual_candidates(&dict, &parts, 0, 9)
            .expect("real dictionary must contain this reading/surface pair");
        assert!(!contextual.is_empty());
        assert!(contextual.len() <= 9);
        assert_eq!(contextual.last().unwrap(), reading);
        if independent != contextual {
            changed += 1;
        }
        println!(
            "{reading} + fixed {surface}: independent={independent:?}, contextual={contextual:?}"
        );
    }
    assert!(
        changed > 0,
        "context should affect at least one real candidate list"
    );

    // Unsupported fixed words isolate the search rather than borrowing the POS
    // IDs of unrelated dictionary entries with the same reading.
    let unsupported = [
        search::ContextPart {
            reading: "かんじ",
            fixed_surface: None,
        },
        search::ContextPart {
            reading: "かんじ",
            fixed_surface: Some("存在しない固定表記XYZ"),
        },
    ];
    assert!(search::contextual_candidates(&dict, &unsupported, 0, 9).is_none());

    let mut settings = config::defaults().unwrap();
    settings.dictionary = Some(dict);
    settings.romaji.insert(
        "zz".into(),
        RomajiRule::Text(TextOutput {
            text: "漢字".into(),
            reading: Some("かんじ".into()),
            convert: false,
        }),
    );
    settings.max_key_len = settings.max_key_len.max(2);
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    for ch in "muzukashiizzwooboe".chars() {
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
    }
    let mut commit = String::new();
    assert!(ctx.execute_command(Command::Convert, &mut commit));
    assert!(commit.is_empty());
    assert_eq!(ctx.segments[1].reading, "漢字");
    assert_eq!(ctx.segments[1].fixed_reading.as_deref(), Some("かんじ"));
    for cmd in [
        Command::NextCandidate,
        Command::PrevCandidate,
        Command::FocusNext,
        Command::Katakana,
        Command::SegmentShorter,
        Command::SegmentLonger,
    ] {
        assert!(ctx.execute_command(cmd, &mut commit));
        let fixed = ctx.segments.iter().find(|s| s.fixed).unwrap();
        assert_eq!(fixed.candidates, vec!["漢字"]);
        assert!(ctx.preedit().contains("漢字"));
    }
    assert!(ctx.execute_command(Command::Cancel, &mut commit));
    assert_eq!(ctx.preedit(), "むずかしい漢字をおぼえ");
    assert!(ctx.execute_command(Command::Convert, &mut commit));
    assert!(ctx.execute_command(Command::Commit, &mut commit));
    assert!(commit.contains("漢字"));
}
