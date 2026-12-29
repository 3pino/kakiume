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
            closed: false,
        },
        InputRun {
            text: "はし".into(),
            fixed: false,
            split: false,
            merge: false,
            reading: None,
            alternatives: vec!["はし".into(), "ばし".into()],
            romaji: None,
            closed: false,
        },
        InputRun {
            text: "はし".into(),
            fixed: false,
            split: false,
            merge: false,
            reading: None,
            alternatives: vec![],
            romaji: None,
            closed: false,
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

// Backspace inside a contracted sound (きゃ → き) rewrites the input, and twice it leaves two runs
// that conversion joins again. The answers must still be taken: they were all dropped, so live
// conversion stopped and Space did nothing until the input was cleared.
#[test]
fn conversion_goes_on_after_backspaces_leave_the_input_in_two_runs() {
    let (mut ctx, _) = context(None, false);
    text(&mut ctx, "hakya");
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    text(&mut ctx, "sha");
    command(&mut ctx, config::BACKSPACE_KEY, 0);
    text(&mut ctx, "wowataru");
    let input = ctx.live_input().0;
    assert_eq!(input.text(), "はしをわたる");
    assert_eq!(input.0.len(), 3, "the premise: {input:?}");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を渡る");
    command(&mut ctx, b' ' as u32, 0);
    assert!(ctx.in_conversion());
    assert_eq!(ctx.conversion_text(), "橋を渡る");
}

#[test]
fn asking_again_converts_with_the_dictionary_while_the_model_does_not_answer() {
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::channel();
    let (mut ctx, _) = context(Some((started_tx, release_rx)), false);
    text(&mut ctx, "hashiwowataru");
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    command(&mut ctx, b' ' as u32, 0);
    assert!(!ctx.in_conversion());
    command(&mut ctx, b' ' as u32, 0);
    assert!(ctx.in_conversion());
    assert!(ctx.pending_conversion.is_none());
    // The dictionary's order: the model, which prefers 橋, was not waited for.
    assert_eq!(ctx.conversion_text(), "箸を渡る");
    release_tx.send(()).unwrap();
    drain(&mut ctx);
    assert_eq!(ctx.conversion_text(), "箸を渡る");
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
    (settings.bindings, settings.binding_sequences) = bindings_tsv::parse(
        include_str!("../../examples/mejiro-bindings.tsv"),
        "examples/mejiro-bindings.tsv",
    )
    .unwrap();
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
fn tail_resegmentation_previews_and_materializes_on_focus_move_commit_and_script_switch() {
    let build_dict = || {
        let mut dict = Dictionary::default();
        dict.left_count = 2;
        dict.matrix = vec![0; 4];
        let word = |surface: &str, cost| Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost,
        };
        for (reading, words) in [
            ("きのう", vec![word("昨日", 90), word("機能", 120)]),
            ("ここでは", vec![word("ここでは", 100), word("個々では", 150), word("此処では", 180)]),
            ("きものを", vec![word("着物を", 100), word("木物を", 130)]),
            ("ここで", vec![word("ここで", 120), word("個々で", 180)]),
            ("はきものを", vec![word("履物を", 130), word("履き物を", 140)]),
        ] {
            dict.max_reading = dict.max_reading.max(reading.len());
            dict.words.insert(reading.into(), words);
        }
        dict
    };

    // 1. Selecting an alternative segmentation from segment 0 previews cleanly and
    //    materializes on FocusNext so segment 1 edits the newly split clause.
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(build_dict());
    settings.conversion.backend = neural::Backend::Dictionary;
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    text(&mut ctx, "kokodehakimonowo");
    drain(&mut ctx);
    let out = command(&mut ctx, b' ' as u32, 0);
    assert_eq!(out.preedit, "ここでは着物を");
    assert_eq!(out.candidates[0], "ここでは");
    assert!(!out.candidates.iter().any(|c| c == "ここで履物を"));
    let alt = out
        .candidates
        .iter()
        .position(|c| c == "ここで")
        .expect("expected first-clause resegmentation candidate");
    for _ in 0..alt {
        command(&mut ctx, b' ' as u32, 0);
    }
    assert_eq!(ctx.preedit(), "ここで履物を");
    assert_eq!(ctx.focused_span(), (0, "ここで".len()));
    assert_eq!(ctx.segment_label(), "【ここで】｜はきものを");
    // Cycling past the tail candidate and back preserves the popup list.
    command(&mut ctx, b' ' as u32, 0);
    command(&mut ctx, config::UP_KEY, 0);
    assert_eq!(ctx.preedit(), "ここで履物を");

    let next = command(&mut ctx, config::RIGHT_KEY, 0);
    assert_eq!(ctx.focused_segment, 1);
    assert_eq!(
        ctx.segments
            .iter()
            .map(|s| s.reading.as_str())
            .collect::<Vec<_>>(),
        ["ここで", "はきものを"]
    );
    assert_eq!(ctx.segments[0].candidates[ctx.segments[0].selected], "ここで");
    assert_eq!(next.candidates[next.selected], "履物を");
    assert!(next.candidates.contains(&"履き物を".into()));

    // Committing after picking another surface on segment 1 yields the combined result.
    command(&mut ctx, b' ' as u32, 0);
    assert_eq!(ctx.preedit(), "ここで履き物を");
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "ここで履き物を");

    // 2. Works from a middle focused segment (segments[1..]), preserves earlier segments,
    //    records resegmented clauses to learning, and leaves fixed barriers untouched.
    let store = Arc::new(learning::Store::memory(2.0));
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(build_dict());
    settings.conversion.backend = neural::Backend::Dictionary;
    settings.learning = Some(store.clone());
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    text(&mut ctx, "kinoukokodehakimonowo");
    drain(&mut ctx);
    command(&mut ctx, b' ' as u32, 0);
    assert_eq!(ctx.preedit(), "昨日ここでは着物を");
    let right = command(&mut ctx, config::RIGHT_KEY, 0);
    assert_eq!(ctx.focused_segment, 1);
    assert!(!right.candidates.iter().any(|c| c == "ここで履物を"));
    let alt = right
        .candidates
        .iter()
        .position(|c| c == "ここで")
        .unwrap();
    for _ in 0..alt {
        command(&mut ctx, b' ' as u32, 0);
    }
    assert_eq!(ctx.preedit(), "昨日ここで履物を");
    assert_eq!(ctx.segment_label(), "きのう｜【ここで】｜はきものを");
    assert_eq!(ctx.focused_span(), ("昨日".len(), "ここで".len()));
    assert_eq!(command(&mut ctx, config::ENTER_KEY, 0).commit, "昨日ここで履物を");
    assert!(store.index().following("ここで", "ここで").iter().any(|p| p.surface == "履物を"));

    // 3. Katakana command while previewing a tail candidate materializes the split first
    //    and converts the focused first clause into katakana.
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(build_dict());
    settings.conversion.backend = neural::Backend::Dictionary;
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    text(&mut ctx, "kokodehakimonowo");
    drain(&mut ctx);
    let out = command(&mut ctx, b' ' as u32, 0);
    let alt = out
        .candidates
        .iter()
        .position(|c| c == "ここで")
        .unwrap();
    for _ in 0..alt {
        command(&mut ctx, b' ' as u32, 0);
    }
    assert!(ctx.execute_command(Command::Katakana, &mut String::new()));
    assert_eq!(ctx.preedit(), "ココデ履物を");
}

#[test]
fn convert_loads_non_focused_segment_candidates_lazily() {
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    let word = |surface: &str, cost| crate::dictionary::Word {
        surface: surface.into(),
        left: 1,
        right: 1,
        cost,
    };
    for (reading, words) in [
        ("ここでは", vec![word("ここでは", 100)]),
        ("きものを", vec![word("着物を", 100), word("木物を", 120)]),
    ] {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.insert(reading.into(), words);
    }
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dict);
    settings.conversion.backend = neural::Backend::Dictionary;
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    text(&mut ctx, "kokodehakimonowo");
    drain(&mut ctx);
    command(&mut ctx, b' ' as u32, 0);
    assert_eq!(ctx.focused_segment, 0);
    assert!(ctx.segments[0].candidates_ready);
    assert!(!ctx.segments[1].candidates_ready);
    assert_eq!(ctx.segments[1].candidates, vec!["着物を"]);

    let moved = command(&mut ctx, config::RIGHT_KEY, 0);
    assert_eq!(ctx.focused_segment, 1);
    assert!(ctx.segments[1].candidates_ready);
    assert_eq!(moved.candidates[moved.selected], "着物を");
    assert!(moved.candidates.contains(&"木物を".into()));
}
