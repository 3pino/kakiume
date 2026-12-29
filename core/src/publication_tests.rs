//! Regression tests for publication timing, mode changes and cancellation.
use super::*;

struct DisagreeingFocus {
    gate: Option<(mpsc::SyncSender<()>, mpsc::Receiver<()>)>,
    calls: Calls,
}
impl Evaluator for DisagreeingFocus {
    fn evaluate(
        &mut self,
        reading: &str,
        left: &str,
        right: &str,
        candidate: &str,
    ) -> Result<Evaluation, String> {
        self.calls.lock().unwrap().push((
            reading.into(),
            left.into(),
            right.into(),
            candidate.into(),
        ));
        if reading == "かんじが" {
            if let Some((started, release)) = self.gate.take() {
                started.send(()).unwrap();
                release.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            return Ok(Evaluation::repair(
                (candidate == "幹事が").then(|| "感じが".as_bytes().to_vec()),
            ));
        }
        Ok(Evaluation::repair(
            reading
                .starts_with("かんじが")
                .then(|| "漢字が".as_bytes().to_vec()),
        ))
    }
}

#[test]
fn conversion_keeps_live_selection_and_publishes_only_the_final_pinned_list() {
    let mut settings = config::test_settings().unwrap();
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    for (reading, surfaces) in [
        ("かんじが", vec!["幹事が", "漢字が", "監事が", "感じが"]),
        ("かけない", vec!["かけない"]),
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
    settings.dictionary = Some(dict);
    let settings = Arc::new(settings);
    let calls = Calls::default();
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(
        settings,
        Box::new(DisagreeingFocus {
            gate: None,
            calls: calls.clone(),
        }),
    );
    text(&mut ctx, "kanjigakakenai");
    drain(&mut ctx);
    let live = ctx.preedit();
    assert_eq!(live, "漢字がかけない");
    let evaluations = calls.lock().unwrap().len();
    // The live conversion already chose the head, so the list is shown at once and
    // nothing is evaluated for it.
    let started = command(&mut ctx, b' ' as u32, 0);
    assert_eq!(started.preedit, live);
    assert_eq!(started.candidates[0], "漢字が");
    assert!(started.candidates.contains(&"感じが".into()));
    assert_eq!(started.selected, 0);
    assert!(!ctx.neural.pending());
    assert_eq!(calls.lock().unwrap().len(), evaluations);
    let stable = ctx.candidates().to_vec();
    for _ in 0..4 {
        ctx.sync_neural();
        drain(&mut ctx);
        assert_eq!(ctx.candidates(), stable);
    }
    command(&mut ctx, config::RIGHT_KEY, 0);
    drain(&mut ctx);
    command(&mut ctx, config::LEFT_KEY, 0);
    assert_eq!(ctx.candidates(), stable);
    drain(&mut ctx);
    assert_eq!(calls.lock().unwrap().len(), evaluations);
    assert_eq!(ctx.preedit(), live);
    let chosen = command(&mut ctx, b' ' as u32, 0).preedit;
    assert_ne!(chosen, live);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), chosen);
}

#[test]
fn pinned_choice_keeps_the_reading_fallback_at_capacity() {
    let limit = 50;
    let mut settings = config::test_settings().unwrap();
    settings.conversion.candidates = limit;
    let (mut ctx, _) = context_with_settings(settings, None, false);
    text(&mut ctx, "hashi");
    command(&mut ctx, b' ' as u32, 0);
    drain(&mut ctx);
    ctx.segments[0].candidates = (0..limit).map(|i| format!("候補{i}")).collect();
    ctx.segments[0].candidates[limit - 2] = "はし".into();
    ctx.prefer(0, "橋".into());
    assert_eq!(ctx.candidates().len(), limit);
    assert_eq!(ctx.candidates()[0], "橋");
    assert!(ctx.candidates().contains(&"はし".into()));
}

#[test]
fn adopted_clauses_list_candidates_at_once_and_a_resized_one_waits_for_the_model() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    let calls = Calls::default();
    ctx.neural = neural::Client::with_evaluator(
        ctx.settings.clone(),
        Box::new(Mock {
            calls: calls.clone(),
            gate: Some((started_tx, release_rx)),
            fail: false,
        }),
    );
    // Clauses taken from the live conversion need no evaluation.
    let out = command(&mut ctx, b' ' as u32, 0);
    assert_eq!(out.candidates[0], "橋");
    assert_eq!(out.selected, 0);
    assert!(started_rx.recv_timeout(Duration::from_millis(100)).is_err());
    assert!(calls.lock().unwrap().is_empty());
    let first = ctx.candidates().to_vec();
    for _ in 0..4 {
        ctx.sync_neural();
        assert_eq!(ctx.candidates(), first);
    }
    let out = command(&mut ctx, config::RIGHT_KEY, 0);
    assert!(!out.candidates.is_empty());
    command(&mut ctx, config::LEFT_KEY, 0);
    assert_eq!(ctx.candidates(), first);
    // A clause made by resizing has no live choice: the model decides its head, and
    // the list is published once, after that.
    let out = command(&mut ctx, config::RIGHT_KEY, config::SHIFT);
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(ctx.segments[0].reading, "はしを");
    assert!(out.candidates.is_empty());
    assert!(ctx.poll_neural().is_none());
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert_eq!(ctx.candidates()[0], "橋を");
    let published = ctx.candidates().to_vec();
    // The cost is bounded by the repair limit, not by the number of candidates.
    let evaluations = calls.lock().unwrap().len();
    assert!((1..=ctx.settings.conversion.inference_limit).contains(&evaluations));
    for _ in 0..4 {
        ctx.sync_neural();
        drain(&mut ctx);
        assert_eq!(ctx.candidates(), published);
    }
    assert_eq!(calls.lock().unwrap().len(), evaluations);
}

#[cfg(feature = "zenz")]
#[test]
#[ignore = "set KAKIUME_ZENZ_MODEL and KAKIUME_TEST_DICTIONARY"]
fn real_kanji_conversion_preserves_every_visible_frame() {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(
        Dictionary::load_compiled(&std::path::PathBuf::from(
            std::env::var_os("KAKIUME_TEST_DICTIONARY").expect("set KAKIUME_TEST_DICTIONARY"),
        ))
        .unwrap(),
    );
    settings.conversion.model = std::env::var_os("KAKIUME_ZENZ_MODEL")
        .expect("set KAKIUME_ZENZ_MODEL")
        .into();
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    for _ in 0..3 {
        text(&mut ctx, "kanjigakakenai");
        drain(&mut ctx);
        let live = ctx.preedit();
        assert_eq!(live, "漢字がかけない");
        let head = ctx.live_preview.as_ref().unwrap().segments[0].candidates[0].clone();
        // The live conversion chose the head with the model: no evaluation is awaited.
        let started = command(&mut ctx, b' ' as u32, 0);
        assert_eq!(started.preedit, live);
        assert_eq!(started.candidates[0], head);
        assert_eq!(started.selected, 0);
        assert!(!ctx.neural.pending());
        let list = ctx.candidates().to_vec();
        for _ in 0..4 {
            ctx.sync_neural();
            drain(&mut ctx);
            assert_eq!(ctx.candidates(), list);
            assert_eq!(ctx.preedit(), live);
        }
        assert_eq!(ctx.neural.error, "");
        assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, live);
    }
}

#[test]
fn cancel_resumes_live_and_reconversion_restores_edited_clause_boundaries() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    command(&mut ctx, b' ' as u32, 0);
    drain(&mut ctx);
    command(&mut ctx, config::LEFT_KEY, config::SHIFT);
    drain(&mut ctx);
    let shape: Vec<_> = ctx.segments.iter().map(|s| s.reading.clone()).collect();
    assert_eq!(shape, ["は", "しを", "わたる"]);
    for _ in 0..3 {
        let out = command(&mut ctx, config::ESCAPE_KEY, 0);
        assert_eq!(out.preedit, "はしをわたる");
        drain(&mut ctx);
        assert_eq!(ctx.preedit(), "橋を渡る");
        command(&mut ctx, b' ' as u32, 0);
        drain(&mut ctx);
        assert_eq!(
            ctx.segments
                .iter()
                .map(|s| s.reading.clone())
                .collect::<Vec<_>>(),
            shape
        );
    }
    command(&mut ctx, config::ESCAPE_KEY, 0);
    text(&mut ctx, "a");
    assert!(ctx.conversion_layout.is_none());
    drain(&mut ctx);
    command(&mut ctx, b' ' as u32, 0);
    drain(&mut ctx);
    assert_eq!(
        ctx.segments
            .iter()
            .map(|s| s.reading.as_str())
            .collect::<String>(),
        "はしをわたるあ"
    );
}

#[test]
fn ime_off_discards_all_input_and_inflight_replies_without_committing() {
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    let (mut ctx, _) = context(Some((started_tx, release_rx)), false);
    text(&mut ctx, "hashin");
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    command(&mut ctx, b' ' as u32, 0);
    assert!(ctx.pending_conversion.is_some());
    let out = command(&mut ctx, config::MUHENKAN_KEY, 0);
    assert!(out.commit.is_empty() && out.preedit.is_empty() && out.candidates.is_empty());
    assert!(!ctx.ime_enabled);
    assert!(ctx.raw.is_empty() && ctx.kana.is_empty() && ctx.segments.is_empty());
    assert!(
        ctx.pending_conversion.is_none()
            && ctx.live_preview.is_none()
            && ctx.conversion_layout.is_none()
    );
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert!(ctx.preedit().is_empty());
    command(&mut ctx, config::HENKAN_KEY, 0);
    assert!(ctx.ime_enabled && ctx.preedit().is_empty());
}

#[test]
fn zenhan_toggles_ime_and_discards_active_input_and_conversion() {
    let mut ctx = KakiumeContext::with_settings(Arc::new(config::test_settings().unwrap()));
    text(&mut ctx, "ka");
    assert_eq!(ctx.preedit(), "か");
    let off = command(&mut ctx, config::ZENHAN_KEY, 0);
    assert!(off.consumed && off.commit.is_empty() && off.preedit.is_empty());
    assert!(!ctx.ime_enabled);

    let on = command(&mut ctx, config::ZENHAN_KEY, 0);
    assert!(on.consumed && ctx.ime_enabled && on.preedit.is_empty());

    // Also discards and switches off when conversion is active.
    text(&mut ctx, "koko");
    let conv = command(&mut ctx, b' ' as u32, 0);
    assert!(!conv.candidates.is_empty() && ctx.in_conversion());
    let off_conv = command(&mut ctx, config::ZENHAN_KEY, 0);
    assert!(off_conv.consumed && off_conv.commit.is_empty() && off_conv.preedit.is_empty());
    assert!(!ctx.ime_enabled && !ctx.in_conversion());

    let back_on = command(&mut ctx, config::ZENHAN_KEY, 0);
    assert!(back_on.consumed && ctx.ime_enabled);
}

#[test]
fn off_state_skips_all_lua_callbacks_including_the_activation_stroke() {
    let mut settings = config::test_settings().unwrap();
    settings.key_script = Some(config::KeyScript {
        source_name: "mode callbacks".into(),
        source: Arc::from(b"before=0; after=0; keys=0; function before_bindings() before=before+1 end; function after_bindings() after=after+1 end; function keyevent() keys=keys+1; default() end".as_slice()),
    });
    let (mut ctx, _) = context_with_settings(settings, None, false);
    command(&mut ctx, config::MUHENKAN_KEY, 0);
    let counts = |ctx: &KakiumeContext| {
        let globals = ctx.key_runtime.as_ref().unwrap().lua().globals();
        ["before", "after", "keys"].map(|key| globals.get::<i32>(key).unwrap())
    };
    assert_eq!(counts(&ctx), [1, 1, 0]);
    assert!(!command(&mut ctx, b'A' as u32, 0).consumed);
    assert!(!command(&mut ctx, config::MUHENKAN_KEY, 0).consumed);
    command(&mut ctx, config::HENKAN_KEY, 0);
    assert!(ctx.ime_enabled);
    assert_eq!(counts(&ctx), [1, 1, 0]);
    command(&mut ctx, b'A' as u32, 0);
    assert_eq!(counts(&ctx), [2, 2, 1]);
}

#[test]
fn hiragana_and_katakana_are_manual_reading_choices() {
    let mut ctx = KakiumeContext::with_settings(Arc::new(config::test_settings().unwrap()));
    ctx.kana = InputText(vec![
        InputRun {
            text: "固定".into(),
            fixed: true,
            split: false,
            merge: false,
            reading: Some("こてい".into()),
            alternatives: vec![],
            romaji: None,
            closed: false,
        },
        InputRun {
            text: "ヴヷヽー".into(),
            fixed: false,
            split: false,
            merge: false,
            reading: None,
            alternatives: vec!["ヴヷヽー".into(), "かな".into()],
            romaji: None,
            closed: false,
        },
    ]);
    assert!(ctx.execute_command(Command::Convert, &mut String::new()));
    assert_eq!(ctx.focused_segment, 1);
    assert!(ctx.execute_command(Command::Hiragana, &mut String::new()));
    assert_eq!(ctx.preedit(), "固定ゔわ\u{3099}ゝー");
    assert!(ctx.segments[1].manual);
    let len = ctx.candidates().len();
    assert!(ctx.execute_command(Command::Hiragana, &mut String::new()));
    assert_eq!(ctx.candidates().len(), len);
    assert!(ctx.execute_command(Command::Katakana, &mut String::new()));
    assert_eq!(ctx.preedit(), "固定ヴヷヽー");
    ctx.focused_segment = 0;
    assert!(!ctx.execute_command(Command::Hiragana, &mut String::new()));
}

#[test]
fn hiragana_selection_survives_a_late_focus_evaluation() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    command(&mut ctx, b' ' as u32, 0);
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
    command(&mut ctx, config::RIGHT_KEY, config::SHIFT);
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(ctx.execute_command(Command::Hiragana, &mut String::new()));
    ctx.sync_neural();
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "はしを渡る");
    assert!(ctx.segments[0].manual && !ctx.segments[0].ranked);
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "はしを渡る");
}

#[test]
fn ime_off_discards_a_captured_named_sequence_without_host_replay() {
    let mut settings = config::test_settings().unwrap();
    settings.romaji.insert(
        vec![
            config::Chord::single(config::ENTER_KEY),
            config::Chord::single(b'A' as u32),
        ],
        config::RomajiRule::Output("あ".into()),
    );
    settings.max_key_len = settings.max_key_len.max(2);
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    command(&mut ctx, config::ENTER_KEY, 0);
    command(&mut ctx, config::MUHENKAN_KEY, 0);
    assert!(!ctx.ime_enabled);
    assert!(ctx.keyboard.forward.is_empty());
    command(&mut ctx, config::HENKAN_KEY, 0);
    assert_eq!(command(&mut ctx, b'A' as u32, 0).preedit, "あ");
    assert!(ctx.keyboard.forward.is_empty());
}

#[test]
fn command_names_use_noun_then_direction_without_old_aliases() {
    for name in [
        "candidate_next",
        "candidate_prev",
        "focus_next",
        "focus_prev",
        "hiragana",
    ] {
        assert_eq!(Command::parse(name).unwrap().name(), name);
    }
    for name in ["next_candidate", "prev_candidate", "focus_previous", "ime_toggle"] {
        assert!(Command::parse(name).is_err());
    }
    let mut ctx = KakiumeContext::with_settings(Arc::new(config::test_settings().unwrap()));
    assert!(ctx.ime_enabled);
    command(&mut ctx, config::ZENHAN_KEY, 0);
    assert!(!ctx.ime_enabled);
    command(&mut ctx, config::ZENHAN_KEY, 0);
    assert!(ctx.ime_enabled);
}

#[cfg(feature = "zenz")]
#[test]
#[ignore = "set KAKIUME_ZENZ_MODEL and KAKIUME_TEST_DICTIONARY"]
fn real_model_keeps_kana_words_unless_it_is_sure() {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(
        Dictionary::load_compiled(&std::path::PathBuf::from(
            std::env::var_os("KAKIUME_TEST_DICTIONARY").expect("set KAKIUME_TEST_DICTIONARY"),
        ))
        .unwrap(),
    );
    settings.conversion.model = std::env::var_os("KAKIUME_ZENZ_MODEL")
        .expect("set KAKIUME_ZENZ_MODEL")
        .into();
    let settings = Arc::new(settings);
    // The dictionary's cheapest path for these is kana; the model's preference
    // for kanji is a near tie (0.03 to 0.7 logits) and must not win.
    for (typed, expected) in [
        ("somosomo", "そもそも"),
        ("arigatou", "ありがとう"),
        ("toki", "とき"),
        ("tokoro", "ところ"),
        ("iru", "いる"),
        // A confident correction (over 4 logits) still applies.
        ("hasiwowataru", "橋を渡る"),
    ] {
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        text(&mut ctx, typed);
        drain(&mut ctx);
        assert_eq!(ctx.neural.error, "");
        assert_eq!(ctx.preedit(), expected, "{typed}");
    }
}
