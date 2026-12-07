use super::*;
use crate::dictionary::Word;
use crate::input::InputRun;
use crate::neural::{Evaluation, Evaluator};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

type Calls = Arc<Mutex<Vec<(String, String, String, String)>>>;
struct Mock {
    calls: Calls,
    gate: Option<(mpsc::SyncSender<()>, mpsc::Receiver<()>)>,
    fail: bool,
}
impl Evaluator for Mock {
    fn evaluate(
        &mut self,
        reading: &str,
        left: &str,
        right: &str,
        text: &str,
    ) -> Result<Evaluation, String> {
        self.calls
            .lock()
            .unwrap()
            .push((reading.into(), left.into(), right.into(), text.into()));
        if let Some((started, release)) = self.gate.take() {
            started.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        if self.fail {
            return Err("test backend unavailable".into());
        }
        Ok(Evaluation::repair(
            (reading.starts_with("はし") && !text.starts_with('橋'))
                .then(|| "橋".as_bytes().to_vec()),
        ))
    }
}
fn dictionary() -> Dictionary {
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    for (reading, surfaces) in [
        ("はし", vec!["箸", "橋"]),
        ("を", vec!["を"]),
        ("わたる", vec!["渡る"]),
    ] {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.insert(
            reading.into(),
            surfaces
                .into_iter()
                .enumerate()
                .map(|(cost, text)| Word {
                    surface: text.into(),
                    left: 1,
                    right: 1,
                    cost: cost as i32,
                })
                .collect(),
        );
    }
    dict
}
fn context(
    gate: Option<(mpsc::SyncSender<()>, mpsc::Receiver<()>)>,
    fail: bool,
) -> (KakiumeContext, Calls) {
    context_with_settings(config::test_settings().unwrap(), gate, fail)
}
fn context_with_settings(
    mut settings: Settings,
    gate: Option<(mpsc::SyncSender<()>, mpsc::Receiver<()>)>,
    fail: bool,
) -> (KakiumeContext, Calls) {
    let calls = Calls::default();
    settings.dictionary = Some(dictionary());
    let settings = Arc::new(settings);
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(
        settings,
        Box::new(Mock {
            calls: calls.clone(),
            gate,
            fail,
        }),
    );
    (ctx, calls)
}
fn text(ctx: &mut KakiumeContext, input: &str) {
    for ch in input.chars() {
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
    }
}
// A key may act when pressed or when released: report both.
fn command(ctx: &mut KakiumeContext, codepoint: u32, modifiers: u32) -> Output {
    let pressed = ctx.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint,
        modifiers,
    });
    let released = ctx.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint,
        modifiers,
    });
    Output {
        commit: pressed.commit + &released.commit,
        consumed: pressed.consumed || released.consumed,
        ..released
    }
}
fn drain(ctx: &mut KakiumeContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while ctx.neural.pending() {
        assert!(Instant::now() < deadline, "worker timed out");
        if let Some(update) = ctx.poll_neural() {
            assert!(!update.consumed);
            assert!(update.commit.is_empty());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn live_preview_and_commit_keep_pending_romaji_out_of_model() {
    let (mut ctx, calls) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を渡る");
    assert!(ctx.segments.is_empty());
    assert!(ctx.candidates().is_empty());
    let count = calls.lock().unwrap().len();
    text(&mut ctx, "k");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を渡るk");
    assert_eq!(calls.lock().unwrap().len(), count);
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|entry| !entry.0.contains('k')));
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "橋を渡るk");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "");
}

#[test]
fn space_adopts_aligned_segments_and_manual_choice_survives_late_reply() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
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
    let out = command(&mut ctx, b' ' as u32, 0);
    assert_eq!(out.preedit, "橋を渡る");
    // The live choice is already the model's: its list needs no evaluation.
    assert_eq!(out.candidates[0], "橋");
    assert!(started_rx.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(
        ctx.segments
            .iter()
            .map(|part| part.reading.as_str())
            .collect::<Vec<_>>(),
        ["はし", "を", "わたる"]
    );
    assert_eq!((out.focus_start, out.focus_len), (0, "橋".len()));
    let neighbours = ctx.segments[2..]
        .iter()
        .map(|part| part.candidates[part.selected].clone())
        .collect::<Vec<_>>();
    // A resized clause waits for the model; a manual choice made meanwhile wins.
    let out = command(&mut ctx, config::LEFT_KEY, config::SHIFT);
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        out.candidates.is_empty(),
        "do not publish an unevaluated list"
    );
    assert_eq!(ctx.segments[0].reading, "は");
    assert_eq!(ctx.segments[1].reading, "しを");
    command(&mut ctx, b' ' as u32, 0);
    let selected = ctx.preedit();
    assert!(ctx.segments[0].manual);
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), selected);
    assert!(!ctx.segments[0].ranked);
    assert_eq!(
        ctx.segments[2..]
            .iter()
            .map(|part| part.candidates[part.selected].clone())
            .collect::<Vec<_>>(),
        neighbours
    );
    command(&mut ctx, config::ESCAPE_KEY, 0);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を渡る");
    assert!(!ctx.neural.pending());
}

#[test]
fn every_commit_route_keeps_the_selection_and_discards_old_inference() {
    for route in 0..5 {
        let mut settings = config::test_settings().unwrap();
        settings.romaji.insert(
            vec![config::parse_chord("Ctrl>B").unwrap()],
            config::RomajiRule::Output("後".into()),
        );
        settings.max_key_len = settings.max_key_len.max(1);
        let (mut ctx, _) = context_with_settings(settings, None, false);
        text(&mut ctx, "hashiwowataru");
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
        command(&mut ctx, b' ' as u32, 0);
        command(&mut ctx, config::LEFT_KEY, config::SHIFT);
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut commit = String::new();
        assert!(ctx.execute_command(Command::CandidateNext, &mut commit));
        let selected = ctx.preedit();
        let next = match route {
            0 => {
                assert!(ctx.emit_key(b'K' as u32, 0, &mut commit));
                "k"
            }
            1 => {
                ctx.append_output(&KeyOutput::from("後"), &mut commit);
                "後"
            }
            2 => {
                ctx.append_output(&KeyOutput::from("後"), &mut commit);
                "後"
            }
            3 => {
                assert!(ctx.execute_command(Command::Commit, &mut commit));
                ""
            }
            _ => {
                commit = ctx.finish();
                ""
            }
        };
        assert_eq!(commit, selected, "route {route}");
        assert!(!ctx.in_conversion());
        assert!(ctx.live_preview.is_none());
        assert!(ctx.conversion_layout.is_none());
        release_tx.send(()).unwrap();
        drain(&mut ctx);
        assert_eq!(ctx.preedit(), next, "route {route}");
        assert!(ctx.poll_neural().is_none());
    }
}

#[test]
fn revisions_coalesce_and_commit_suspend_delete_discard_old_work() {
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    let (mut ctx, calls) = context(Some((started_tx, release_rx)), false);
    text(&mut ctx, "ha");
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    text(&mut ctx, "shiwowataru");
    assert!(ctx.poll_neural().is_none());
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を渡る");
    assert!(
        calls.lock().unwrap().len() <= 2,
        "waiting inputs must be coalesced"
    );

    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    let (mut ctx, _) = context(Some((started_tx, release_rx)), false);
    text(&mut ctx, "hashi");
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "はし");
    unsafe {
        kakiume_suspend(&mut ctx);
    }
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert!(ctx.preedit().is_empty());
    assert!(ctx.live_preview.is_none());
}

#[test]
fn fixed_and_or_provenance_survive_live_conversion_and_cancel() {
    let (mut ctx, calls) = context(None, false);
    ctx.kana = InputText(vec![
        InputRun {
            text: "Rust".into(),
            fixed: true,
            split: false,
            merge: false,
            reading: None,
            alternatives: vec![],
            romaji: None,
        },
        InputRun {
            text: "はし".into(),
            fixed: false,
            split: false,
            merge: false,
            reading: None,
            alternatives: vec!["はし".into(), "ばし".into()],
            romaji: None,
        },
        InputRun {
            text: "はし".into(),
            fixed: false,
            split: false,
            merge: false,
            reading: None,
            alternatives: vec![],
            romaji: None,
        },
    ]);
    let original = ctx.kana.clone();
    ctx.sync_neural();
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "Rustはし橋");
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|call| call.1 == "Rustはし"));
    command(&mut ctx, b' ' as u32, 0);
    assert!(ctx.segments[0].fixed);
    assert_eq!(ctx.segments[1].alternatives, ["はし", "ばし"]);
    command(&mut ctx, config::ESCAPE_KEY, 0);
    drain(&mut ctx);
    assert_eq!(ctx.kana, original);
    assert_eq!(ctx.preedit(), "Rustはし橋");
}

#[test]
fn unavailable_backend_is_dictionary_fallback_not_input_failure() {
    let (mut ctx, _) = context(None, true);
    text(&mut ctx, "hashi");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "箸");
    assert_eq!(ctx.neural.error, "test backend unavailable");
    command(&mut ctx, b' ' as u32, 0);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "箸");
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "箸");
}

#[test]
fn suspend_without_commit_invalidates_a_running_reply() {
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    let (mut ctx, _) = context(Some((started_tx, release_rx)), false);
    text(&mut ctx, "hashi");
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    unsafe {
        kakiume_suspend(&mut ctx);
    }
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "はし");
    assert!(ctx.live_preview.is_none());
    text(&mut ctx, "wo");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を");
}

#[test]
fn live_cancel_and_delete_restore_reading_and_final_n_is_lossless() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashi");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋");
    let mut commit = String::new();
    assert!(ctx.execute_command(Command::Cancel, &mut commit));
    ctx.sync_neural();
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋");
    text(&mut ctx, "n");
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "橋ん");
    text(&mut ctx, "hashi");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋");
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "は");
    command(&mut ctx, config::ESCAPE_KEY, 0);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "");
    assert!(ctx.live_preview.is_none());
}

#[cfg(feature = "zenz")]
#[test]
#[ignore = "set KAKIUME_ZENZ_MODEL to an explicitly downloaded zenz-v3-small GGUF"]
fn real_zenz_model_live_and_partial_conversion() {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dictionary());
    settings.conversion.model = std::env::var_os("KAKIUME_ZENZ_MODEL")
        .expect("set KAKIUME_ZENZ_MODEL")
        .into();
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    assert_eq!(
        ctx.neural.error, "",
        "real inference must not silently fall back"
    );
    assert!(ctx.live_preview.is_some());
    assert_eq!(ctx.preedit(), "橋を渡る");
    assert_eq!(ctx.live_input().0.text(), "はしをわたる");
    command(&mut ctx, b' ' as u32, 0);
    drain(&mut ctx);
    assert_eq!(ctx.neural.error, "");
    let before = ctx.preedit();
    command(&mut ctx, b' ' as u32, 0);
    let chosen = ctx.preedit();
    assert_ne!(before, chosen);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), chosen);
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, chosen);
}

#[test]
fn prefix_repair_can_find_candidates_outside_n_best_and_partial_utf8() {
    let mut dict = dictionary();
    let words = dict.words.get_mut("はし").unwrap();
    words[1].cost = 100;
    for i in 0..12 {
        words.push(Word {
            surface: format!("箸{i}"),
            left: 1,
            right: 1,
            cost: i,
        });
    }
    assert!(!dict.candidates("はし", 9).contains(&"橋".to_owned()));
    let path = search::with_prefix(&dict, "はしをわたる", "橋".as_bytes()).unwrap();
    assert_eq!(path.text, "橋を渡る");
    assert_eq!(
        path.pieces
            .iter()
            .map(|piece| (piece.start, piece.end))
            .collect::<Vec<_>>(),
        [(0, 2), (2, 3), (3, 6)]
    );
    assert_eq!(
        search::with_prefix(&dict, "はし", &"橋".as_bytes()[..2])
            .unwrap()
            .text,
        "橋"
    );
    assert!(search::with_prefix(&dict, "はし", "東京".as_bytes()).is_none());

    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dict);
    let settings = Arc::new(settings);
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(
        settings,
        Box::new(Mock {
            calls: Calls::default(),
            gate: None,
            fail: false,
        }),
    );
    text(&mut ctx, "hashi");
    command(&mut ctx, b' ' as u32, 0);
    assert!(!ctx.candidates().contains(&"橋".to_owned()));
    drain(&mut ctx);
    assert_eq!(ctx.candidates()[0], "橋");
    // Everything the dictionary has, not the first nine.
    assert_eq!(ctx.candidates().len(), 15);
    assert!(ctx.candidates().contains(&"はし".to_owned()));
}

#[test]
fn convert_waits_for_the_exact_live_result_without_blocking_input() {
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    let (mut ctx, _) = context(Some((started_tx, release_rx)), false);
    text(&mut ctx, "hashiwowataru");
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let start = Instant::now();
    command(&mut ctx, b' ' as u32, 0);
    assert!(start.elapsed() < Duration::from_millis(200));
    assert!(!ctx.in_conversion());
    assert!(ctx.candidates().is_empty());
    assert!(ctx.pending_conversion.is_some());
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert!(ctx.in_conversion());
    assert!(ctx.pending_conversion.is_none());
    assert_eq!(ctx.conversion_text(), "橋を渡る");
    assert_eq!(
        ctx.segments
            .iter()
            .map(|s| s.reading.as_str())
            .collect::<Vec<_>>(),
        ["はし", "を", "わたる"]
    );
}

#[test]
fn edits_commit_cancel_and_focus_loss_invalidate_conversion_waiting() {
    for action in ["edit", "commit", "cancel", "suspend"] {
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::channel();
        let (mut ctx, _) = context(Some((started_tx, release_rx)), false);
        text(&mut ctx, "hashin");
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        command(&mut ctx, b' ' as u32, 0);
        assert_eq!(ctx.pending_conversion.as_ref().unwrap().text(), "はしん");
        match action {
            "edit" => text(&mut ctx, "a"),
            "commit" => {
                assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "はしん");
            }
            "cancel" => {
                assert!(ctx.execute_command(Command::Cancel, &mut String::new()));
                ctx.sync_neural();
            }
            "suspend" => unsafe { kakiume_suspend(&mut ctx) },
            _ => unreachable!(),
        }
        assert!(ctx.pending_conversion.is_none(), "{action}");
        release_tx.send(()).unwrap();
        drain(&mut ctx);
        assert!(!ctx.in_conversion(), "{action}");
    }
}

#[path = "cancel_backspace_tests.rs"]
mod cancel_backspace_tests;
#[path = "publication_tests.rs"]
mod publication_tests;

// Mejiro undo removes the reading, not the displayed text: with live conversion
// the preedit shows kanji, which the typed kana no longer match.
#[test]
fn mejiro_undo_works_while_live_conversion_shows_kanji() {
    let mut settings = config::test_settings().unwrap();
    let def = config::KeyScript {
        source: Arc::from(include_bytes!("../../examples/mejiro.lua").as_slice()),
        source_name: "examples/mejiro.lua".into(),
    };
    let vm = keyscript::Runtime::load(&def).unwrap();
    settings.bindings = vm.bindings().unwrap().clone();
    settings.passthrough = vm.passthrough().unwrap().clone();
    settings.ignore = vm.ignore().unwrap().clone();
    settings.trigger_on_press = false;
    settings.key_script = Some(def);
    let (mut ctx, _) = context_with_settings(settings, None, false);
    // は = TK+A (W S T), し = S+I (L R), undo = right U (H).
    for keys in [&['W', 'S', 'T'][..], &['L', 'R'][..]] {
        for key in keys {
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_DOWN,
                codepoint: *key as u32,
                modifiers: 0,
            });
        }
        for key in keys {
            ctx.handle(&KakiumeKeyEvent {
                kind: KEY_UP,
                codepoint: *key as u32,
                modifiers: 0,
            });
        }
    }
    drain(&mut ctx);
    assert_eq!(ctx.live_input().0.text(), "はし");
    assert_eq!(ctx.preedit(), "橋");
    command(&mut ctx, 'H' as u32, 0);
    drain(&mut ctx);
    assert_eq!(ctx.live_input().0.text(), "は");
    command(&mut ctx, 'H' as u32, 0);
    drain(&mut ctx);
    assert_eq!(ctx.live_input().0.text(), "");
    assert_eq!(ctx.preedit(), "");
}

// Deleting must not flash the whole text back to kana while the model recomputes.
#[test]
fn backspace_keeps_the_clauses_whose_readings_still_match() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を渡る");
    // はし|を|わたる → はし|を|わた: the first two clauses stay converted.
    let out = command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(out.preedit, "橋をわた");
    let out = command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(out.preedit, "橋をわ");
    let out = command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(out.preedit, "橋を");
    let out = command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(out.preedit, "橋");
    // Cutting into a clause turns that clause back into kana.
    let out = command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(out.preedit, "は");
    // Committing before the answer arrives commits what is shown.
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "橋をわた");
    // And the model's answer for the shorter input replaces the interim text.
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    drain(&mut ctx);
    assert_eq!(ctx.live_input().0.text(), "はしをわた");
    assert!(ctx.live_preview.is_some());
}

#[test]
fn uncertain_prefix_before_confident_suffix_is_reevaluated_with_right_context() {
    use crate::neural::{Disagreement, TokenScore};

    fn shoulder_dictionary() -> Dictionary {
        let mut dict = Dictionary::default();
        dict.left_count = 2;
        dict.matrix = vec![0; 4];
        for (reading, surfaces) in [
            ("かた", vec!["方", "肩"]),
            ("が", vec!["が"]),
            ("こっている", vec!["凝っている"]),
        ] {
            dict.max_reading = dict.max_reading.max(reading.len());
            dict.words.insert(
                reading.into(),
                surfaces
                    .into_iter()
                    .enumerate()
                    .map(|(cost, text)| Word {
                        surface: text.into(),
                        left: 1,
                        right: 1,
                        cost: cost as i32,
                    })
                    .collect(),
            );
        }
        dict
    }

    struct ShoulderMock {
        calls: Calls,
        prefix_margin: f32,
        suffix_margins: Vec<f32>,
    }
    impl Evaluator for ShoulderMock {
        fn evaluate(
            &mut self,
            reading: &str,
            left: &str,
            right: &str,
            text: &str,
        ) -> Result<Evaluation, String> {
            self.calls
                .lock()
                .unwrap()
                .push((reading.into(), left.into(), right.into(), text.into()));
            if right.contains("凝っている") && reading == "かたが" && text == "方が" {
                return Ok(Evaluation::repair(Some("肩".as_bytes().to_vec())));
            }
            if text == "方が凝っている" {
                let b1 = "方".len();
                let b2 = "方が".len();
                let b3 = "方が凝っている".len();
                let mut scores = vec![
                    TokenScore { span: 0..b1, margin: self.prefix_margin },
                    TokenScore { span: b1..b2, margin: 4.5 },
                ];
                if self.suffix_margins.len() == 2 {
                    let b_mid = "方が凝".len();
                    scores.push(TokenScore { span: b2..b_mid, margin: self.suffix_margins[0] });
                    scores.push(TokenScore { span: b_mid..b3, margin: self.suffix_margins[1] });
                } else {
                    scores.push(TokenScore { span: b2..b3, margin: self.suffix_margins[0] });
                }
                let disagreements = if self.prefix_margin < 0.0 {
                    vec![Disagreement {
                        span: 0..b1,
                        margin: -self.prefix_margin,
                        prefix: "肩".as_bytes().to_vec(),
                    }]
                } else {
                    Vec::new()
                };
                return Ok(Evaluation { disagreements, scores });
            }
            Ok(Evaluation::default())
        }
    }

    let run = |prefix_margin: f32, suffix_margins: &[f32]| -> (String, Vec<(String, String, String, String)>) {
        let calls = Calls::default();
        let mut settings = config::test_settings().unwrap();
        settings.dictionary = Some(shoulder_dictionary());
        let settings = Arc::new(settings);
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        ctx.neural = neural::Client::with_evaluator(
            settings,
            Box::new(ShoulderMock {
                calls: calls.clone(),
                prefix_margin,
                suffix_margins: suffix_margins.to_vec(),
            }),
        );
        text(&mut ctx, "katagakotteir");
        drain(&mut ctx);
        calls.lock().unwrap().clear();
        text(&mut ctx, "u");
        drain(&mut ctx);
        let preview = ctx.preedit();
        let recorded = calls.lock().unwrap().clone();
        (preview, recorded)
    };

    // Case 1: "方が" has low confidence (2.0), "凝っている" has high confidence (8.0) -> re-evals prefix with right context.
    let (preview, calls) = run(2.0, &[8.0]);
    assert_eq!(preview, "肩が凝っている");
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1], ("かたが".into(), "".into(), "凝っている".into(), "方が".into()));

    // Case 2: Model preferred "肩" slightly (-0.3) below margin floor (1.0), suffix confident (8.0) -> still triggers right-context re-eval.
    let (preview, calls) = run(-0.3, &[8.0]);
    assert_eq!(preview, "肩が凝っている");
    assert_eq!(calls.len(), 2);

    // Case 3: Negative control — both prefix (5.0) and suffix (8.0) confident -> no extra evaluation call.
    let (preview, calls) = run(5.0, &[8.0]);
    assert_eq!(preview, "方が凝っている");
    assert_eq!(calls.len(), 1);

    // Case 4: Negative control — suffix also uncertain (2.5) -> no right-context re-eval.
    let (preview, calls) = run(2.0, &[2.5]);
    assert_eq!(preview, "方が凝っている");
    assert_eq!(calls.len(), 1);

    // Case 5: One suffix token below 2.0 (1.0) still triggers re-eval when suffix mean is high (5.0).
    let (preview, calls) = run(2.0, &[1.0, 9.0]);
    assert_eq!(preview, "肩が凝っている");
    assert_eq!(calls.len(), 2);
}
