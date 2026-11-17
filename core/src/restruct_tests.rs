use super::*;
use crate::{
    dictionary::Word,
    input::{InputRun, InputText},
    restructure::Prepared,
};

fn run(text: &str, fixed: bool, restruct: bool, reading: Option<&str>) -> InputRun {
    InputRun {
        text: text.into(),
        fixed,
        split: restruct,
        merge: restruct,
        reading: reading.map(str::to_owned),
        alternatives: vec![],
        romaji: None,
    }
}
fn dictionary() -> Dictionary {
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    for (reading, surfaces) in [
        ("かか", vec!["書か", "描か"]),
        ("かかない", vec!["書か無い", "書かない", "描かない"]),
        ("ない", vec!["無い", "ない"]),
        ("と", vec!["と"]),
        ("いけ", vec!["行け", "いけ"]),
        ("いけない", vec!["行けない", "いけない"]),
        ("いく", vec!["行く"]),
        ("まで", vec!["まで"]),
    ] {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.insert(
            reading.into(),
            surfaces
                .into_iter()
                .enumerate()
                .map(|(i, s)| Word {
                    surface: s.into(),
                    left: 1,
                    right: 1,
                    cost: i as i32,
                })
                .collect(),
        );
    }
    dict
}
fn context(input: InputText) -> KakiumeContext {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dictionary());
    settings.conversion.backend = neural::Backend::Dictionary;
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    ctx.kana = input;
    ctx
}
fn command(ctx: &mut KakiumeContext, cmd: Command) -> String {
    let mut commit = String::new();
    assert!(ctx.execute_command(cmd, &mut commit));
    settle_conversion(ctx);
    commit
}
fn readings(ctx: &KakiumeContext) -> Vec<&str> {
    ctx.segments.iter().map(|s| s.reading.as_str()).collect()
}

#[test]
fn parsing_restruct_is_orthogonal_to_conversion_and_defaults_follow_convert() {
    let lua = mlua::Lua::new();
    for (fields, convert, split, merge) in [
        ("text='ない'", false, false, false),
        ("text='ない',reading='ない'", false, false, false),
        ("text='ない',convert=false", false, false, false),
        ("text='ない',restruct=true", false, true, true),
        ("text='ない',convert=false,restruct=true", false, true, true),
        ("text='ない',convert=true", true, true, true),
        (
            "text='ない',convert=true,restruct=false",
            true,
            false,
            false,
        ),
        // split / merge refine restruct.
        ("text='ない',convert=true,split=false", true, false, true),
        ("text='ない',convert=true,merge=false", true, true, false),
        ("text='ない',restruct=true,split=false", false, false, true),
        (
            "text='ない',convert=true,restruct=false,merge=true",
            true,
            false,
            true,
        ),
    ] {
        let value = lua.load(format!("return {{{fields}}}")).eval().unwrap();
        let config::RomajiRule::Text(output) = config::parse_rule(value, "test", "A").unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (output.convert, output.split, output.merge),
            (convert, split, merge),
            "{fields}"
        );
    }
    for fields in [
        "text='ない',restruct=1",
        "alternatives={'ない','な'},restruct=true",
        "text='ない',reading='ない',convert=true,restruct=true",
    ] {
        let value = lua.load(format!("return {{{fields}}}")).eval().unwrap();
        assert!(config::parse_rule(value, "test", "A").is_err(), "{fields}");
    }
}

#[test]
fn text_tables_default_to_fixed_while_strings_remain_convertible() {
    for (value, fixed, restruct) in [
        ("{text='ない'}", true, false),
        ("{text='ない',reading='ない',restruct=true}", true, true),
        ("{text='ない',convert=true}", false, true),
        ("'ない'", false, true),
    ] {
        let mut settings = config::test_settings().unwrap();
        settings.bindings.clear();
        let script = format!("bindings={{}}; function keyevent() insert({value}) end");
        settings.key_script = Some(config::KeyScript {
            source_name: "default convert".into(),
            source: Arc::from(script.into_bytes()),
        });
        let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
        let output = ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: b'A' as u32,
            modifiers: 0,
        });
        assert_eq!(output.preedit, "ない", "{value}");
        assert!(
            LAST_ERROR.with(|e| e.borrow().as_bytes().is_empty()),
            "{value}"
        );
        assert_eq!(
            (
                ctx.kana.0[0].fixed,
                ctx.kana.0[0].split,
                ctx.kana.0[0].merge
            ),
            (fixed, restruct, restruct),
            "{value}"
        );
    }
}

#[test]
fn fixed_phrase_can_split_and_join_a_preceding_dictionary_word() {
    let original = InputText(vec![
        run("かか", false, true, None),
        run("ないといけない", true, true, Some("ないといけない")),
    ]);
    let mut ctx = context(original.clone());
    command(&mut ctx, Command::Convert);
    assert_eq!(readings(&ctx), ["かかない", "と", "いけない"]);
    assert_eq!(ctx.preedit(), "書かないといけない");
    assert!(!ctx.segments[0].fixed);
    assert!(ctx.segments[1].fixed && ctx.segments[2].fixed);
    assert!(ctx
        .candidates()
        .iter()
        .all(|c| c.ends_with("ない") && !c.contains("無い")));
    assert!(ctx.candidates().contains(&"描かない".into()));
    command(&mut ctx, Command::Katakana);
    assert_eq!(ctx.preedit(), "カカないといけない");
    command(&mut ctx, Command::Hiragana);
    assert_eq!(ctx.preedit(), "かかないといけない");
    command(&mut ctx, Command::Cancel);
    assert_eq!(ctx.kana, original);
    command(&mut ctx, Command::Convert);
    assert_eq!(readings(&ctx), ["かかない", "と", "いけない"]);
    assert_eq!(command(&mut ctx, Command::Commit), "書かないといけない");
}

#[test]
fn two_insertions_keep_the_second_fixed_part_atomic() {
    let mut ctx = context(InputText(vec![
        run("かか", false, true, None),
        run("ない", true, true, Some("ない")),
        run("といけない", true, false, Some("といけない")),
    ]));
    command(&mut ctx, Command::Convert);
    assert_eq!(readings(&ctx), ["かかない", "といけない"]);
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(readings(&ctx), ["かかない", "といけない"]);
    command(&mut ctx, Command::FocusNext);
    assert_eq!(ctx.focused_segment, 0); // A rigid fixed part is skipped.
}

#[test]
fn fixed_only_flexible_input_is_navigable_and_resizable_without_surface_changes() {
    let mut ctx = context(InputText(vec![run(
        "ないといけない",
        true,
        true,
        Some("ないといけない"),
    )]));
    command(&mut ctx, Command::Convert);
    assert_eq!(readings(&ctx), ["ない", "と", "いけない"]);
    assert!(ctx.candidates().is_empty());
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(readings(&ctx), ["ないと", "いけない"]);
    command(&mut ctx, Command::SegmentShorter);
    assert_eq!(readings(&ctx), ["ない", "といけない"]);
    command(&mut ctx, Command::FocusNext);
    assert_eq!(ctx.focused_segment, 1);
    command(&mut ctx, Command::CandidateNext);
    assert_eq!(command(&mut ctx, Command::Commit), "ないといけない");
}

#[test]
fn mixed_clause_resize_preserves_only_the_protected_fragments() {
    let mut ctx = context(InputText(vec![
        run("かか", false, true, None),
        run("ない", true, true, None),
        run("と", false, true, None),
    ]));
    command(&mut ctx, Command::Convert);
    command(&mut ctx, Command::SegmentShorter);
    assert_eq!(readings(&ctx), ["かかな", "いと"]);
    assert_eq!(ctx.preedit(), "書かないと");
    command(&mut ctx, Command::Katakana);
    assert_eq!(ctx.preedit(), "カカないと"); // Only normal かか changes.
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(readings(&ctx), ["かかない", "と"]);
    assert!(ctx.candidates().iter().all(|c| c.ends_with("ない")));
}

#[test]
fn normal_atomic_input_converts_without_creating_or_moving_internal_clauses() {
    let mut ctx = context(InputText(vec![run("ないといけない", false, false, None)]));
    command(&mut ctx, Command::Convert);
    assert_eq!(ctx.segments.len(), 1);
    command(&mut ctx, Command::SegmentShorter);
    assert_eq!(ctx.segments.len(), 1);
    assert!(ctx.candidates().iter().any(|c| c.contains("無い")));
}

#[test]
fn dictionary_alignment_splits_mixed_script_but_unknown_alignment_is_indivisible() {
    let dict = dictionary();
    let input = InputText(vec![run("行くまで", true, true, Some("いくまで"))]);
    let prepared = Prepared::new(&input, Some(&dict));
    assert!(!prepared.boundary(1)); // No invented correspondence inside 行く / いく.
    assert!(prepared.boundary(2));
    assert_eq!(prepared.slice(0, 2).unwrap().text(), "行く");
    assert_eq!(prepared.slice(2, 4).unwrap().text(), "まで");
    let mut ctx = context(input);
    command(&mut ctx, Command::Convert);
    assert_eq!(readings(&ctx), ["いく", "まで"]);
    assert_eq!(command(&mut ctx, Command::Commit), "行くまで");
    let input = InputText(vec![run("𠮷Rust", true, true, Some("よしらすと"))]);
    let prepared = Prepared::new(&input, Some(&dict));
    assert!((1..prepared.len()).all(|at| !prepared.boundary(at)));
    assert_eq!(prepared.paths(&dict, 9, None)[0].text, "𠮷Rust");
}

#[test]
fn protected_paths_filter_before_n_best_and_prefix_repair() {
    let mut dict = dictionary();
    let words = dict.words.get_mut("かかない").unwrap();
    for i in 0..100 {
        words.push(Word {
            surface: format!("偽{i}無い"),
            left: 1,
            right: 1,
            cost: -100,
        });
    }
    let source = InputText(vec![
        run("かか", false, true, None),
        run("ない", true, true, None),
    ]);
    let prepared = Prepared::new(&source, Some(&dict));
    assert_eq!(prepared.paths(&dict, 9, None)[0].text, "書かない");
    assert!(prepared
        .paths(&dict, 2, Some("書か無い".as_bytes()))
        .is_empty());
    assert_eq!(
        prepared.paths(&dict, 2, Some("描か".as_bytes()))[0].text,
        "描かない"
    );
    assert!(!prepared.accepts(0, prepared.len(), "書か無い"));
}

#[test]
fn long_input_and_missing_dictionary_preserve_the_fixed_surface() {
    let source = InputText(vec![
        run(&"あ".repeat(257), false, true, None),
        run("固定", true, true, Some("こてい")),
    ]);
    let prepared = Prepared::new(&source, Some(&dictionary()));
    let path = prepared.paths(&dictionary(), 9, None).remove(0);
    assert_eq!(path.text, source.text());
    assert_eq!(path.pieces[0].end, 260);
    let mut settings = config::test_settings().unwrap();
    settings.conversion.backend = neural::Backend::Dictionary;
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    ctx.kana = source.clone();
    command(&mut ctx, Command::Convert);
    assert_eq!(command(&mut ctx, Command::Commit), source.text());
}

struct Repair {
    prefix: String,
}
impl neural::Evaluator for Repair {
    fn evaluate(
        &mut self,
        _reading: &str,
        _left: &str,
        _right: &str,
        text: &str,
    ) -> Result<neural::Evaluation, String> {
        assert!(
            !text.contains("無い"),
            "unprotected draft reached zenz: {text}"
        );
        Ok(neural::Evaluation::repair(Some(
            self.prefix.as_bytes().to_vec(),
        )))
    }
}

#[test]
fn live_and_focus_prefix_repairs_obey_the_same_fixed_fragment_constraints() {
    for prefix in ["描か無い", "描か"] {
        let mut dict = dictionary();
        // The repair must discover this legitimate path beyond the first N-best.
        dict.words.get_mut("かかない").unwrap()[2].cost = 100;
        for i in 0..12 {
            dict.words.get_mut("かかない").unwrap().push(Word {
                surface: format!("書か{i}ない"),
                left: 1,
                right: 1,
                cost: i + 2,
            });
        }
        dict.words.get_mut("かか").unwrap()[1].cost = 100;
        let mut settings = config::test_settings().unwrap();
        settings.dictionary = Some(dict);
        let settings = Arc::new(settings);
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        ctx.neural = neural::Client::with_evaluator(
            settings,
            Box::new(Repair {
                prefix: prefix.into(),
            }),
        );
        ctx.kana = InputText(vec![
            run("かか", false, true, None),
            run("ない", true, true, None),
        ]);
        settle_conversion(&mut ctx);
        assert!(ctx.preedit().ends_with("ない") && !ctx.preedit().contains("無い"));
        command(&mut ctx, Command::Convert);
        assert!(ctx
            .candidates()
            .iter()
            .all(|s| s.ends_with("ない") && !s.contains("無い")));
        if prefix == "描か" {
            assert_eq!(ctx.preedit(), "描かない");
        } else {
            assert_ne!(ctx.preedit(), "描か無い");
        }
        assert_eq!(
            ctx.segments[0]
                .source
                .as_ref()
                .unwrap()
                .0
                .iter()
                .filter(|r| r.fixed)
                .map(|r| r.text.as_str())
                .collect::<String>(),
            "ない"
        );
    }
}

#[test]
#[ignore = "set KAKIUME_TEST_DICTIONARY and, for zenz, KAKIUME_ZENZ_MODEL"]
fn real_dictionary_and_zenz_preserve_restructured_fixed_phrases() {
    let path = std::path::PathBuf::from(
        std::env::var_os("KAKIUME_TEST_DICTIONARY").expect("set KAKIUME_TEST_DICTIONARY"),
    );
    let backends = if cfg!(feature = "zenz") {
        vec![neural::Backend::Dictionary, neural::Backend::Zenz]
    } else {
        vec![neural::Backend::Dictionary]
    };
    for backend in backends {
        let mut settings = config::test_settings().unwrap();
        settings.dictionary = Some(Dictionary::load_compiled(&path).unwrap());
        settings.conversion.backend = backend;
        if backend == neural::Backend::Zenz {
            settings.conversion.model = std::env::var_os("KAKIUME_ZENZ_MODEL")
                .expect("set KAKIUME_ZENZ_MODEL")
                .into();
        }
        let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
        let source = InputText(vec![
            run("かか", false, true, None),
            run("ないといけない", true, true, Some("ないといけない")),
        ]);
        ctx.kana = source.clone();
        settle_conversion(&mut ctx);
        assert!(
            ctx.preedit().ends_with("ないといけない"),
            "{}",
            ctx.preedit()
        );
        command(&mut ctx, Command::Convert);
        for action in [
            Command::CandidateNext,
            Command::SegmentShorter,
            Command::SegmentLonger,
            Command::Katakana,
            Command::Hiragana,
        ] {
            command(&mut ctx, action);
            assert!(
                ctx.preedit().ends_with("ないといけない"),
                "{action:?}: {}",
                ctx.preedit()
            );
        }
        command(&mut ctx, Command::Cancel);
        assert_eq!(ctx.kana, source);
        command(&mut ctx, Command::Convert);
        assert!(command(&mut ctx, Command::Commit).ends_with("ないといけない"));
        assert_eq!(ctx.neural.error, "");
    }
}

#[test]
fn lua_failure_rolls_back_new_structure_attributes() {
    let mut settings = config::test_settings().unwrap();
    settings.bindings.clear();
    settings.key_script=Some(config::KeyScript {source_name:"restruct rollback".into(),source:Arc::from("bindings={}; function before_bindings() insert{text='ない',convert=false,restruct=true} end; function after_bindings() error('rollback') end; function keyevent() default() end".as_bytes())});
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    ctx.kana.push_str("かか");
    let original = ctx.kana.clone();
    let out = ctx.handle(&KakiumeKeyEvent {
        kind: TEXT,
        codepoint: b'A' as u32,
        modifiers: 0,
    });
    assert_eq!(out.status, 0);
    assert_eq!(ctx.kana, original);
    assert!(out.commit.is_empty() && ctx.segments.is_empty());
}

#[test]
fn lua_insert_and_romaji_tables_share_the_attribute_and_keep_source_deletion() {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dictionary());
    settings.bindings.clear();
    settings.key_script=Some(config::KeyScript {source_name:"restruct test".into(),source:Arc::from(b"bindings={}; function keyevent() insert {text='\xe3\x81\xaa\xe3\x81\x84', reading='\xe3\x81\xaa\xe3\x81\x84', restruct=true} end".as_slice())});
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    ctx.handle(&KakiumeKeyEvent {
        kind: TEXT,
        codepoint: b'A' as u32,
        modifiers: 0,
    });
    assert!(ctx.kana.0[0].fixed && ctx.kana.0[0].split && ctx.kana.0[0].merge);
    command(&mut ctx, Command::DeleteChar);
    assert_eq!(ctx.kana.text(), "な");
    assert!(ctx.kana.0[0].fixed && ctx.kana.0[0].split && ctx.kana.0[0].merge);
    assert!(ctx.kana.0[0].reading.is_none());
}

fn flagged(text: &str, split: bool, merge: bool) -> InputRun {
    InputRun {
        split,
        merge,
        ..run(text, false, true, None)
    }
}

#[test]
fn split_and_merge_are_independent_flags() {
    // merge without split: ない may share a clause with かか, but no clause
    // ends between な and い.
    let mut ctx = context(InputText(vec![
        run("かか", false, true, None),
        flagged("ない", false, true),
    ]));
    command(&mut ctx, Command::Convert);
    assert_eq!(readings(&ctx), ["かかない"], "one group, one clause");
    assert!(ctx.candidates().iter().any(|c| c == "書か無い"));
    command(&mut ctx, Command::SegmentShorter);
    assert_eq!(
        readings(&ctx),
        ["かか", "ない"],
        "the boundary between the runs is allowed"
    );
    command(&mut ctx, Command::FocusNext);
    let mut commit = String::new();
    ctx.execute_command(Command::SegmentShorter, &mut commit);
    assert_eq!(readings(&ctx), ["かか", "ない"], "no boundary inside ない");

    // split without merge: ない is its own clause, but can be cut inside.
    let mut ctx = context(InputText(vec![
        run("かか", false, true, None),
        flagged("ない", true, false),
    ]));
    command(&mut ctx, Command::Convert);
    assert_eq!(readings(&ctx), ["かか", "ない"]);
    assert!(ctx
        .candidates()
        .iter()
        .all(|c| !c.contains("ない") && !c.contains("無い")));
    command(&mut ctx, Command::SegmentLonger);
    assert_eq!(readings(&ctx), ["かか", "ない"], "cannot take ない in");
    command(&mut ctx, Command::FocusNext);
    command(&mut ctx, Command::SegmentShorter);
    assert_eq!(readings(&ctx), ["かか", "な", "い"]);
}
