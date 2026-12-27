//! Opt-in checks against an existing compiled dictionary, never a generated fixture.
use super::*;
use crate::config::{RomajiRule, TextOutput};

#[test]
#[ignore = "set KAKIUME_TEST_DICTIONARY to an existing Mozc .kdict"]
fn or_readings_with_real_dictionary() {
    let path = std::env::var_os("KAKIUME_TEST_DICTIONARY")
        .expect("KAKIUME_TEST_DICTIONARY must point to an existing .kdict");
    let dict = Dictionary::load_compiled(Path::new(&path)).unwrap();
    let dir = std::env::temp_dir().join(format!("kakiume-real-or-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("settings.jsonc"),
        "{\"romaji\": \"romaji.tsv\", \"keyevent\": \"keys.lua\"}",
    )
    .unwrap();
    std::fs::write(dir.join("romaji.tsv"), "Q\tかえりたい|かえたい\n").unwrap();
    std::fs::write(dir.join("keys.lua"), "function keyevent() if key=='W' then insert{alternatives={'かえり','かえ'}}; insert{text='たい',convert=false} else default() end end").unwrap();
    let mut settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
    settings.dictionary = Some(dict);
    let settings = Arc::new(settings);
    for input in ['q', 'w'] {
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: input as u32,
            modifiers: 0,
        });
        assert_eq!(ctx.preedit(), "かえりたい");
        let mut commit = String::new();
        ctx.execute_command(Command::Convert, &mut commit);
        settle_conversion(&mut ctx);
        let suffix = if input == 'w' { "たい" } else { "" };
        let phrases: Vec<_> = ctx
            .candidates()
            .iter()
            .map(|choice| format!("{choice}{suffix}"))
            .collect();
        println!("OR {input}: {phrases:?}");
        for phrase in ["帰りたい", "変えたい"] {
            let selected = phrases
                .iter()
                .position(|choice| choice == phrase)
                .expect("both readings must offer the requested real-dictionary phrase");
            ctx.segments[0].selected = selected;
            assert_eq!(ctx.conversion_text(), phrase);
        }
        ctx.execute_command(Command::Cancel, &mut commit);
        assert_eq!(ctx.preedit(), "かえりたい");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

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
        // The reading is always offered, ranked by its cost like any other path.
        assert!(
            contextual.iter().any(|text| text == reading),
            "{contextual:?}"
        );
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

    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dict);
    settings.romaji.insert(
        config::Chord::tokens_from_str("zz"),
        RomajiRule::Text(TextOutput {
            text: "漢字".into(),
            reading: Some("かんじ".into()),
            convert: false,
            split: false,
            merge: false,
            alternatives: Vec::new(),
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
    settle_conversion(&mut ctx);
    assert!(commit.is_empty());
    let fixed = ctx.segments.iter().find(|s| s.fixed).unwrap();
    assert_eq!(fixed.reading, "漢字");
    assert_eq!(fixed.fixed_reading.as_deref(), Some("かんじ"));
    for cmd in [
        Command::CandidateNext,
        Command::CandidatePrev,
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

#[test]
#[ignore]
fn temporary_probe_kyuukaku() {
    let src = std::path::Path::new("/mnt/c/Users/san3p/.3pino-works/kakiume");
    let dir = std::env::temp_dir().join(format!("kk-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["romaji.tsv", "keyevent.lua", "user_dictionary.tsv"] {
        std::fs::copy(src.join(f), dir.join(f)).unwrap();
    }
    std::fs::write(dir.join("settings.jsonc"), "{\"romaji\":\"romaji.tsv\",\"keyevent\":\"keyevent.lua\",\"conversion\":{\"backend\":\"zenz\",\"model\":\"/mnt/c/Users/san3p/.3pino-works/kakiume/models/zenz-v3.2-small-Q5_K_M.gguf\",\"threads\":2,\"inference_limit\":2},\"dictionaries\":[{\"format\":\"kakiume-binary\",\"path\":\"/mnt/c/Users/san3p/.3pino-works/kakiume/mozc.kdict\"}],\"user_dictionary\":{\"enabled\":true}}").unwrap();
    let settings = Arc::new(config::load(&dir.join("settings.jsonc"), true).unwrap());
    let probe = KakiumeContext::with_settings(settings.clone());
    let w = settings.user_dictionary.as_ref().unwrap().words();
    let _ = &probe;
    println!(
        "USER きゅうかく={} いたばし={}",
        w.get("きゅうかく").len(),
        w.get("いたばし").len()
    );
    for reading in ["きゅうかく", "きゅうかくこうげき", "きゅうかくこうげきを"]
    {
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        for ch in reading_romaji(reading).chars() {
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        let mut commit = String::new();
        ctx.execute_command(Command::Convert, &mut commit);
        settle_conversion(&mut ctx);
        println!(
            "{reading}: {} | {:?}",
            ctx.conversion_text(),
            ctx.candidates()
        );
    }
}

fn reading_romaji(r: &str) -> String {
    match r {
        "きゅうかく" => "kyuukaku",
        "きゅうかくこうげき" => "kyuukakukougeki",
        _ => "kyuukakukougekio",
    }
    .into()
}

#[test]
#[ignore = "set KAKIUME_TEST_DICTIONARY to an existing Mozc .kdict"]
fn resegment_candidates_with_real_dictionary() {
    let path = std::env::var_os("KAKIUME_TEST_DICTIONARY")
        .expect("KAKIUME_TEST_DICTIONARY must point to an existing .kdict");
    let dict = Dictionary::load_compiled(Path::new(&path)).unwrap();
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dict);
    settings.conversion.backend = neural::Backend::Dictionary;
    let settings = Arc::new(settings);
    for romaji in [
        "kokodehakimonowo",
        "karehashitteiru",
        "kurumadematsu",
        "kinoukokodehakimonowokatta",
        "watashinonamaeha",
        "kyouhaiitenki",
        "hashi",
    ] {
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        for ch in romaji.chars() {
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        let mut commit = String::new();
        ctx.execute_command(Command::Convert, &mut commit);
        settle_conversion(&mut ctx);
        println!(
            "{romaji}: preedit={} | label={} | candidates={:?}",
            ctx.preedit(),
            ctx.segment_label(),
            &ctx.candidates()[..ctx.candidates().len().min(10)]
        );
        if romaji == "kurumadematsu" {
            let alt = ctx
                .candidates()
                .iter()
                .position(|c| c == "来る")
                .expect("expected 来る");
            while ctx.selected() != alt {
                ctx.execute_command(Command::CandidateNext, &mut commit);
            }
            assert_eq!(ctx.preedit(), "来るまで待つ");
            assert_eq!(ctx.focused_span(), (0, "来る".len()));
            assert_eq!(ctx.segment_label(), "【くる】｜まで｜まつ");
            ctx.execute_command(Command::FocusNext, &mut commit);
            assert_eq!(ctx.focused_segment, 1);
            assert_eq!(
                ctx.segments
                    .iter()
                    .map(|s| s.reading.as_str())
                    .collect::<Vec<_>>(),
                ["くる", "まで", "まつ"]
            );
        } else if romaji == "hashi" {
            assert!(ctx.candidates().iter().any(|c| c == "橋"));
        } else if romaji == "kokodehakimonowo" {
            let ha_idx = ctx
                .segments
                .iter()
                .position(|s| s.reading == "は")
                .expect("expected は segment");
            while ctx.focused_segment != ha_idx {
                ctx.execute_command(Command::FocusNext, &mut commit);
            }
            assert!(ctx.candidates().iter().any(|c| c == "履き物"));
            assert!(!ctx.candidates().iter().any(|c| c == "履き物を"));
        }
    }
}

#[test]
#[ignore]
fn temporary_has_pos() {
    println!(
        "HASPOS {:?}",
        Dictionary::compiled_has_pos(Path::new("/mnt/c/Users/san3p/.3pino-works/kakiume/mozc.kdict"))
    );
    println!(
        "HASPOS ipadic {:?}",
        Dictionary::compiled_has_pos(Path::new("/mnt/c/Users/san3p/.3pino-works/kakiume/ipadic.kdict"))
    );
}
