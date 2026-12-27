use super::*;
use crate::input::render_input;

fn settings() -> Arc<Settings> {
    static SETTINGS: OnceLock<Arc<Settings>> = OnceLock::new();
    SETTINGS
        .get_or_init(|| {
            let dir =
                std::env::temp_dir().join(format!("kakiume-fixed-input-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("symbols.tsv"), crate::default_symbols()).unwrap();
            std::fs::copy("../examples/final.tsv", dir.join("final.tsv")).unwrap();
            std::fs::write(
                dir.join("settings.jsonc"),
                "{\"romaji\": \"romaji.tsv\", \"final\": \"final.tsv\", \"symbols\": \"symbols.tsv\"}",
            )
            .unwrap();
            std::fs::write(
                dir.join("romaji.tsv"),
                config::test_romaji_tsv(
                    "L>D\tない\t@fixed\n\
                     L>K\t感じ\t@fixed\t@reading=かんじ\n\
                     L>J\t漢字\t@fixed\t@reading=かんじ\n\
                     Ctrl>J\tない\t@fixed\n\
                     Q>R\tない\t@fixed\n\
                     Q>R>T\t漢字\t@fixed\t@reading=かんじ\n\
                     ZZ\tない\t@fixed\n\
                     ZX\t漢字\t@fixed\t@reading=かんじ\n\
                     ZV\t𠮷ない\t@fixed\n\
                     ZB\t「\t@fixed\n\
                     ZC\tか\t@convert=true",
                ),
            )
            .unwrap();
            let mut settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
            // Isolate from a model installed in the data folder.
            settings.conversion.backend = neural::Backend::Dictionary;
            std::fs::remove_dir_all(dir).unwrap();
            let mut dict = Dictionary::default();
            dict.left_count = 2;
            dict.matrix = vec![0; 4];
            dict.max_reading = 6;
            for (reading, surface, cost) in [
                ("か", "蚊", 1),
                ("あい", "愛", 1),
                ("あ", "亜", 1),
                ("い", "胃", 1),
                ("ない", "無い", 1),
                ("ない", "内", 2),
                ("かんじ", "感じ", 1),
                ("かんじ", "漢字", 2),
                ("かない", "叶い", 1),
            ] {
                dict.words
                    .entry(reading.into())
                    .or_default()
                    .push(dictionary::Word {
                        surface: surface.into(),
                        left: 1,
                        right: 1,
                        cost,
                    });
            }
            settings.dictionary = Some(dict);
            Arc::new(settings)
        })
        .clone()
}

fn context() -> KakiumeContext {
    KakiumeContext::with_settings(settings())
}
fn event(codepoint: u32) -> KakiumeKeyEvent {
    KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint,
        modifiers: 0,
    }
}
fn text(ctx: &mut KakiumeContext, text: &str) -> Output {
    let mut output = ctx.output(false, String::new());
    for ch in text.chars() {
        output = ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
        assert!(output.consumed);
        assert!(output.commit.is_empty());
    }
    output
}
fn chord(ctx: &mut KakiumeContext, keys: &[u32]) -> Output {
    for key in keys {
        assert!(ctx.handle(&event(*key)).consumed);
    }
    let mut output = ctx.output(false, String::new());
    for key in keys.iter().rev() {
        output = ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: *key,
            modifiers: 0,
        });
        assert!(output.commit.is_empty());
    }
    output
}
fn command(ctx: &mut KakiumeContext, cmd: Command) -> Output {
    let mut commit = String::new();
    assert!(ctx.execute_command(cmd, &mut commit));
    if cmd == Command::Convert || ctx.pending_conversion.is_some() {
        settle_conversion(ctx);
    }
    ctx.output(true, commit)
}

#[test]
fn sequential_and_ordered_chord_fixed_outputs_stay_editable() {
    for (keys, expected) in [(b"LD", "ない"), (b"LK", "感じ"), (b"LJ", "漢字")] {
        let mut ctx = context();
        assert_eq!(
            chord(
                &mut ctx,
                &keys.iter().map(|k| *k as u32).collect::<Vec<_>>()
            )
            .preedit,
            expected
        );
        let fixed = &ctx.kana.0[0];
        assert!(fixed.fixed);
        if expected != "ない" {
            assert_eq!(fixed.reading.as_deref(), Some("かんじ"));
        }
        assert!(command(&mut ctx, Command::Convert).candidates.is_empty());
        assert!(!ctx.in_conversion());
        assert_eq!(command(&mut ctx, Command::Commit).commit, expected);
        assert!(ctx.kana.is_empty());
    }
    for (input, expected) in [("zz", "ない"), ("zx", "漢字")] {
        let mut ctx = context();
        assert_eq!(text(&mut ctx, input).preedit, expected);
        assert!(command(&mut ctx, Command::Convert).candidates.is_empty());
        assert_eq!(command(&mut ctx, Command::Commit).commit, expected);
    }
    let mut ctx = context();
    ctx.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: b'J' as u32,
        modifiers: config::CTRL,
    });
    let out = ctx.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: b'J' as u32,
        modifiers: config::CTRL,
    });
    assert_eq!(out.preedit, "ない");
    assert!(out.commit.is_empty());
    assert!(ctx.kana.0[0].fixed);
}

#[test]
fn deferred_fixed_chords_keep_attributes_on_release_continuation_and_mismatch() {
    let mut ctx = context();
    ctx.handle(&event(b'Q' as u32));
    assert_eq!(ctx.handle(&event(b'R' as u32)).preedit, "");
    assert_eq!(
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: b'R' as u32,
            modifiers: 0
        })
        .preedit,
        "ない"
    );
    assert!(ctx.kana.0[0].fixed);

    let mut ctx = context();
    assert_eq!(
        chord(&mut ctx, &[b'Q' as u32, b'R' as u32, b'T' as u32]).preedit,
        "漢字"
    );
    assert_eq!(ctx.kana.0[0].reading.as_deref(), Some("かんじ"));
    assert!(ctx.kana.0[0].fixed);

    let mut ctx = context();
    ctx.handle(&event(b'Q' as u32));
    ctx.handle(&event(b'R' as u32));
    ctx.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: b'R' as u32,
        modifiers: 0,
    });
    ctx.handle(&event(b'E' as u32));
    assert_eq!(
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: b'E' as u32,
            modifiers: 0
        })
        .preedit,
        "ないえ"
    );
    assert!(ctx.kana.0[0].fixed);
    command(&mut ctx, Command::Convert);
    for _ in 0..12 {
        assert!(command(&mut ctx, Command::CandidateNext)
            .preedit
            .starts_with("ない"));
    }
}

#[test]
fn physical_sequential_input_and_identical_surfaces_keep_separate_policies() {
    let mut ctx = context();
    for ch in "naizznai".chars() {
        ctx.handle(&event(ch.to_ascii_uppercase() as u32));
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: ch.to_ascii_uppercase() as u32,
            modifiers: 0,
        });
    }
    assert_eq!(ctx.preedit(), "ないないない");
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "無いない無い");
    for _ in 0..12 {
        command(&mut ctx, Command::CandidateNext);
        assert_eq!(ctx.segments[1].candidates, vec!["ない"]);
    }
    command(&mut ctx, Command::Cancel);
    assert_eq!(ctx.preedit(), "ないないない");
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "無いない無い");
}

#[test]
fn ordinary_identical_surface_is_not_fixed_and_boundaries_are_enforced() {
    let mut ctx = context();
    text(&mut ctx, "nai");
    let out = command(&mut ctx, Command::Convert);
    assert!(out.candidates.contains(&"無い".to_owned()));
    assert!(out.candidates.contains(&"内".to_owned()));
    command(&mut ctx, Command::Commit);

    text(&mut ctx, "kazzai");
    let out = command(&mut ctx, Command::Convert);
    assert_eq!(out.preedit, "蚊ない愛");
    assert_eq!(ctx.segments.len(), 3);
    assert!(ctx.segments[1].fixed);
    assert!(!out.candidates.contains(&"叶い".to_owned()));
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(ctx.segments[0].reading, "か");
    let out = command(&mut ctx, Command::FocusNext);
    assert_eq!(ctx.focused_segment, 2); // Skip the fixed span.
    assert_eq!(
        (out.focus_start, out.focus_len),
        ("蚊ない".len(), "愛".len())
    );
    command(&mut ctx, Command::Katakana);
    assert_eq!(ctx.preedit(), "蚊ないアイ");
    command(&mut ctx, Command::FocusPrev);
    command(&mut ctx, Command::Katakana);
    assert_eq!(ctx.preedit(), "カないアイ");
    assert_eq!(command(&mut ctx, Command::Commit).commit, "カないアイ");
}

#[test]
fn cancellation_deletion_and_reconversion_keep_fixed_metadata() {
    let mut ctx = context();
    text(&mut ctx, "kazx");
    command(&mut ctx, Command::Convert);
    assert_eq!(ctx.preedit(), "蚊漢字");
    assert_eq!(command(&mut ctx, Command::Cancel).preedit, "か漢字");
    let mut rendered = ctx.kana.clone();
    rendered.extend(render_input(&ctx.raw, false, &ctx.settings));
    assert_eq!(rendered.0[1].reading.as_deref(), Some("かんじ"));
    assert_eq!(command(&mut ctx, Command::DeleteChar).preedit, "か漢");
    assert!(ctx.kana.0[1].fixed);
    assert_eq!(ctx.kana.0[1].reading, None);
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "蚊漢");
    command(&mut ctx, Command::Cancel);
    command(&mut ctx, Command::DeleteChar);
    text(&mut ctx, "nai");
    assert!(command(&mut ctx, Command::Convert).preedit.contains("無い"));
    command(&mut ctx, Command::Cancel);
    command(&mut ctx, Command::DeleteAll);
    assert!(ctx.kana.is_empty());
    assert!(ctx.raw.is_empty());
}

#[test]
fn fixed_runs_survive_raw_flush_adjacent_runs_and_unicode_deletion() {
    let mut ctx = context();
    text(&mut ctx, "zzn");
    assert_eq!(
        chord(&mut ctx, &[b'L' as u32, b'K' as u32]).preedit,
        "ないん感じ"
    );
    assert!(ctx.kana.0[0].fixed);
    assert!(!ctx.kana.0[1].fixed);
    assert!(ctx.kana.0[2].fixed);
    command(&mut ctx, Command::Convert);
    command(&mut ctx, Command::Cancel);
    let off = command(&mut ctx, Command::ImeOff);
    assert!(off.commit.is_empty() && off.preedit.is_empty());
    command(&mut ctx, Command::ImeOn);
    text(&mut ctx, "zzzxzv");
    assert_eq!(ctx.preedit(), "ない漢字𠮷ない");
    command(&mut ctx, Command::DeleteChar);
    command(&mut ctx, Command::DeleteChar);
    assert_eq!(ctx.preedit(), "ない漢字𠮷");
    command(&mut ctx, Command::DeleteChar);
    assert_eq!(ctx.kana.0.len(), 2);
    assert_eq!(ctx.kana.0[1].reading.as_deref(), Some("かんじ"));
    assert_eq!(command(&mut ctx, Command::Commit).commit, "ない漢字");
}

#[test]
fn splitting_before_fixed_span_inserts_normal_segment_without_absorbing_fixed() {
    let mut ctx = context();
    text(&mut ctx, "aizzka");
    command(&mut ctx, Command::Convert);
    let out = command(&mut ctx, Command::SegmentShorter);
    assert_eq!(out.preedit, "亜胃ない蚊");
    assert_eq!(ctx.segments.len(), 4);
    command(&mut ctx, Command::FocusNext);
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(ctx.segments[1].reading, "い");
    command(&mut ctx, Command::FocusNext);
    assert_eq!(ctx.focused_segment, 3);
    assert_eq!(command(&mut ctx, Command::Commit).commit, "亜胃ない蚊");
}

#[test]
fn typing_during_conversion_commits_fixed_surface_and_starts_fresh_input() {
    let mut ctx = context();
    text(&mut ctx, "kazx");
    command(&mut ctx, Command::Convert);
    let out = ctx.handle(&KakiumeKeyEvent {
        kind: TEXT,
        codepoint: b'a' as u32,
        modifiers: 0,
    });
    assert_eq!(out.commit, "蚊漢字");
    assert_eq!(out.preedit, "あ");
    assert!(ctx.kana.is_empty());
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "亜");
}

#[test]
fn fixed_bracket_boundaries_never_offer_a_mismatched_pair() {
    // Fixed opening bracket cannot change, so the closing bracket stays paired with it.
    let mut ctx = context();
    let original = text(&mut ctx, "zbka]").preedit;
    command(&mut ctx, Command::Convert);
    command(&mut ctx, Command::FocusNext);
    for candidate in ctx.candidates() {
        assert!(!candidate.ends_with('】'));
        assert!(!candidate.ends_with('』'));
    }
    command(&mut ctx, Command::Cancel);
    assert_eq!(ctx.preedit(), original);

    // Convertible brackets split by a fixed span stay paired by syncing both ends.
    let mut ctx = context();
    let original = text(&mut ctx, "[zz]").preedit;
    command(&mut ctx, Command::Convert);
    command(&mut ctx, Command::FocusNext);
    assert!(ctx.candidates().contains(&"】".to_owned()));
    while ctx.candidates()[ctx.selected()] != "】" {
        command(&mut ctx, Command::CandidateNext);
    }
    assert_eq!(ctx.preedit(), "【ない】");
    command(&mut ctx, Command::Cancel);
    assert_eq!(ctx.preedit(), original);

    let mut ctx = context();
    text(&mut ctx, "zc"); // Explicit convert=true is the ordinary output path.
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "蚊");
}

#[test]
fn readings_render_as_half_katakana_and_as_the_typed_alphabet() {
    // nai typed, then ない inserted by the ZZ rule: two clauses with different provenance.
    let mut ctx = context();
    for ch in "naizz".chars() {
        ctx.handle(&event(ch.to_ascii_uppercase() as u32));
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: ch.to_ascii_uppercase() as u32,
            modifiers: 0,
        });
    }
    assert_eq!(ctx.preedit(), "ないない");
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "無いない");
    assert_eq!(command(&mut ctx, Command::HalfKatakana).preedit, "ﾅｲない");
    // F9 cycles lower → UPPER → Capitalized, full-width; F10 half-width.
    assert_eq!(command(&mut ctx, Command::Alphabet).preedit, "ｎａｉない");
    assert_eq!(command(&mut ctx, Command::Alphabet).preedit, "ＮＡＩない");
    assert_eq!(command(&mut ctx, Command::Alphabet).preedit, "Ｎａｉない");
    assert_eq!(command(&mut ctx, Command::Alphabet).preedit, "ｎａｉない");
    assert_eq!(command(&mut ctx, Command::HalfAlphabet).preedit, "naiない");
    assert_eq!(command(&mut ctx, Command::HalfAlphabet).preedit, "NAIない");
    assert_eq!(command(&mut ctx, Command::Hiragana).preedit, "ないない");
    assert_eq!(command(&mut ctx, Command::Commit).commit, "ないない");

    // Inserted text (ZC: か, convertible) has no keystrokes: the alphabet
    // commands do not apply to its clause, half-width katakana does.
    let mut ctx = context();
    for ch in "naizc".chars() {
        ctx.handle(&event(ch.to_ascii_uppercase() as u32));
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: ch.to_ascii_uppercase() as u32,
            modifiers: 0,
        });
    }
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "無い蚊");
    command(&mut ctx, Command::FocusNext);
    assert_eq!(ctx.focused_segment, 1);
    let mut commit = String::new();
    assert!(!ctx.execute_command(Command::Alphabet, &mut commit));
    assert!(!ctx.execute_command(Command::HalfAlphabet, &mut commit));
    assert_eq!(command(&mut ctx, Command::HalfKatakana).preedit, "無いｶ");
    command(&mut ctx, Command::FocusPrev);
    assert_eq!(command(&mut ctx, Command::HalfAlphabet).preedit, "naiｶ");

    // A clause cut inside typed text takes the keystrokes of its own part;
    // ん belongs to the letters that produced it.
    let mut ctx = context();
    text(&mut ctx, "kannai");
    assert_eq!(command(&mut ctx, Command::Convert).preedit, "蚊ん愛");
    assert_eq!(command(&mut ctx, Command::HalfAlphabet).preedit, "kaん愛");
    command(&mut ctx, Command::FocusNext);
    assert_eq!(command(&mut ctx, Command::HalfAlphabet).preedit, "kann愛");
    command(&mut ctx, Command::FocusNext);
    assert_eq!(command(&mut ctx, Command::HalfAlphabet).preedit, "kannai");
    assert_eq!(
        command(&mut ctx, Command::SegmentShorter).preedit,
        "kann亜胃"
    );
    assert_eq!(command(&mut ctx, Command::HalfAlphabet).preedit, "kanna胃");
    command(&mut ctx, Command::FocusNext);
    assert_eq!(command(&mut ctx, Command::Alphabet).preedit, "kannaｉ");
    assert_eq!(ctx.segments.len(), 4);
    assert_eq!(
        crate::composition::half_katakana("パソコンヴァーｱ１"),
        "ﾊﾟｿｺﾝｳﾞｧｰｱ1"
    );
}

#[test]
fn script_commands_convert_the_whole_input_while_typing() {
    // The first key writes every clause; the conversion then goes on as usual.
    for (cmd, expected) in [
        (Command::Katakana, "カナイ"),
        (Command::HalfKatakana, "ｶﾅｲ"),
        (Command::Alphabet, "ｋａｎａｉ"),
        (Command::HalfAlphabet, "kanai"),
    ] {
        let mut ctx = context();
        text(&mut ctx, "kanai");
        assert_eq!(ctx.preedit(), "かない");
        assert_eq!(command(&mut ctx, cmd).preedit, expected, "{cmd:?}");
        assert!(ctx.in_conversion());
        assert_eq!(command(&mut ctx, Command::Commit).commit, expected);
    }
    let mut ctx = context();
    text(&mut ctx, "kanai");
    command(&mut ctx, Command::Katakana);
    assert_eq!(command(&mut ctx, Command::Hiragana).preedit, "かない");
    // F9 again moves the clause to its next form.
    let mut ctx = context();
    text(&mut ctx, "kanai");
    command(&mut ctx, Command::Alphabet);
    assert_eq!(command(&mut ctx, Command::Alphabet).preedit, "ＫＡＮＡＩ");

    // The whole input is one clause, however the conversion would have split it.
    let mut ctx = context();
    text(&mut ctx, "kannai");
    assert_eq!(command(&mut ctx, Command::Katakana).preedit, "カンアイ");
    assert_eq!(ctx.segments.len(), 1);
    // Once converting, a clause is rewritten on its own, as before.
    let mut ctx = context();
    text(&mut ctx, "kannai");
    command(&mut ctx, Command::Convert);
    assert!(ctx.segments.len() > 1);
    assert_eq!(command(&mut ctx, Command::Katakana).preedit, "カん愛");

    // Nothing typed: nothing to rewrite.
    let mut commit = String::new();
    let mut ctx = context();
    assert!(!ctx.execute_command(Command::Katakana, &mut commit));
}
