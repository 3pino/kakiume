//! Conversion history: lattice bonuses, the journal, forgetting, and how a
//! learned choice and a zenz correction are arbitrated.
use super::*;
use crate::dictionary::Word;
use crate::learning::{Clause, Store, ACCEPTED_BONUS, ACCEPTED_CAP, MANUAL_BONUS};
use crate::neural::{Disagreement, Evaluation, Evaluator, Guard};
use crate::search::{self, Lexicon};
use std::time::{Duration, Instant};

fn dictionary() -> Dictionary {
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    for (reading, surfaces) in [
        ("はし", vec!["箸", "橋"]),
        ("を", vec!["を"]),
        ("わたる", vec!["渡る"]),
        ("よい", vec!["良い"]),
        ("と", vec!["と"]),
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
fn clause(reading: &str, surface: &str, manual: bool) -> Clause {
    Clause {
        reading: reading.into(),
        surface: surface.into(),
        manual,
        joined: false,
        learn: true,
    }
}
fn joined(reading: &str, surface: &str, manual: bool) -> Clause {
    Clause {
        joined: true,
        ..clause(reading, surface, manual)
    }
}
fn ranked(store: &Store, dict: &Dictionary, reading: &str) -> Vec<String> {
    let index = store.index();
    search::candidates(
        Lexicon {
            dict,
            learned: Some(&index),
            user: None,
            before: None,
        },
        reading,
        9,
    )
}
fn bonus(store: &Store, reading: &str, surface: &str) -> Option<i64> {
    store
        .index()
        .get(reading, surface)
        .map(|learned| learned.bonus)
}
struct TempFile(std::path::PathBuf);
impl TempFile {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "kakiume-learning-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> std::path::PathBuf {
        self.0.join("learning.tsv")
    }
}
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn manual_choice_ranks_first_and_unchanged_commits_are_capped() {
    let dict = dictionary();
    let store = Store::memory(2.0);
    assert_eq!(ranked(&store, &dict, "はし")[0], "箸");
    store
        .learn(Some(&dict), &[clause("はし", "橋", true)])
        .unwrap();
    assert_eq!(ranked(&store, &dict, "はし")[0], "橋");
    assert_eq!(ranked(&store, &dict, "はしをわたる")[0], "橋を渡る");
    for _ in 0..10 {
        store
            .learn(Some(&dict), &[clause("はし", "箸", false)])
            .unwrap();
    }
    assert_eq!(
        bonus(&store, "はし", "箸"),
        Some(ACCEPTED_BONUS * i64::from(ACCEPTED_CAP))
    );
    // Ten unchanged commits do not outweigh one explicit choice.
    assert_eq!(ranked(&store, &dict, "はし")[0], "橋");
}

#[test]
fn clause_is_learned_strongly_and_its_words_only_weakly() {
    let dict = dictionary();
    let store = Store::memory(2.0);
    store
        .learn(Some(&dict), &[clause("はしを", "橋を", true)])
        .unwrap();
    assert_eq!(bonus(&store, "はしを", "橋を"), Some(MANUAL_BONUS));
    assert_eq!(bonus(&store, "はし", "橋"), Some(ACCEPTED_BONUS));
    assert_eq!(bonus(&store, "を", "を"), Some(ACCEPTED_BONUS));
    // The clause node competes in the lattice; its words alone are not enough
    // to flip a different context, but the clause reading converts as learned.
    assert_eq!(ranked(&store, &dict, "はしを")[0], "橋を");
}

// 重い is the dictionary's choice; 想い is far behind, so one manual choice of
// 想い alone does not flip it, but the same choice after 父の does.
fn idiom_dictionary() -> Dictionary {
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    for (reading, surfaces) in [
        ("ちち", vec![("乳", 0), ("父", 500)]),
        ("かれ", vec![("彼", 0)]),
        ("の", vec![("の", 0)]),
        ("おもい", vec![("重い", 0), ("思い", 1000), ("想い", 3000)]),
    ] {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.insert(
            reading.into(),
            surfaces
                .into_iter()
                .map(|(text, cost)| Word {
                    surface: text.into(),
                    left: 1,
                    right: 1,
                    cost,
                })
                .collect(),
        );
    }
    dict
}
fn after(store: &Store, dict: &Dictionary, before: (&str, &str), reading: &str) -> String {
    let index = store.index();
    search::candidates(
        Lexicon {
            dict,
            learned: Some(&index),
            user: None,
            before: Some(before),
        },
        reading,
        9,
    )
    .remove(0)
}

#[test]
fn a_clause_pair_applies_only_after_the_learned_previous_clause() {
    let dict = idiom_dictionary();
    let store = Store::memory(2.0);
    assert_eq!(ranked(&store, &dict, "ちちのおもい")[0], "乳の重い");
    store
        .learn(
            Some(&dict),
            &[
                clause("ちちの", "父の", true),
                joined("おもい", "想い", true),
            ],
        )
        .unwrap();
    let index = store.index();
    let pair = index.pair("ちちのおもい", "父の想い").unwrap();
    assert_eq!(pair.bonus, MANUAL_BONUS);
    assert_eq!(ranked(&store, &dict, "ちちのおもい")[0], "父の想い");
    assert_eq!(ranked(&store, &dict, "かれのおもい")[0], "彼の重い");
    // Words inside a clause are weak evidence elsewhere.
    assert_eq!(bonus(&store, "ちち", "父"), Some(ACCEPTED_BONUS));
    // The pair node keeps the clause boundary for segment editing.
    let path = search::paths(
        Lexicon {
            dict: &dict,
            learned: Some(&index),
            user: None,
            before: None,
        },
        "ちちのおもい",
        2,
    )
    .remove(0);
    let pieces: Vec<_> = path
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.start,
                piece.end,
                piece.text.as_str(),
                piece.boundary_before,
            )
        })
        .collect();
    assert_eq!(pieces, [(0, 3, "父の", true), (3, 6, "想い", true)]);
    // A segment searched alone uses the previous segment as context.
    assert_eq!(after(&store, &dict, ("ちちの", "父の"), "おもい"), "想い");
    assert_eq!(after(&store, &dict, ("ちちの", "乳の"), "おもい"), "重い");
    assert_eq!(after(&store, &dict, ("かれの", "彼の"), "おもい"), "重い");
    // The zenz guard covers both clauses of a reproduced pair.
    let pair_guard = learning::guards(Some(&index), None, "ちちのおもい", &path.pieces)
        .into_iter()
        .find(|guard| guard.bytes == (0.."父の想い".len()));
    assert_eq!(pair_guard.map(|guard| guard.min_margin), Some(2.0));
}

#[test]
fn clause_pairs_are_journaled_and_forgotten_with_their_commit() {
    let dir = TempFile::new("pairs");
    let dict = idiom_dictionary();
    let store = Store::open(dir.path(), 2.0).unwrap();
    store
        .learn(
            Some(&dict),
            &[
                clause("ちちの", "父の", false),
                joined("おもい", "想い", true),
                // Not adjacent (e.g. a fixed clause between): no pair.
                clause("かれの", "彼の", false),
            ],
        )
        .unwrap();
    let reopened = Store::open(dir.path(), 2.0).unwrap();
    let index = reopened.index();
    assert_eq!(
        index
            .pair("ちちのおもい", "父の想い")
            .map(|pair| pair.bonus),
        Some(MANUAL_BONUS),
        "a pair is manual if either clause was chosen"
    );
    assert!(index.pairs("おもいかれの").is_empty());
    assert_eq!(index.following("ちちの", "父の").len(), 1);
    assert!(reopened.forget("おもい", "想い").unwrap());
    assert!(reopened.index().is_empty());
    assert!(Store::open(dir.path(), 2.0).unwrap().index().is_empty());
}

#[test]
fn katakana_choice_becomes_a_lattice_node() {
    let dict = dictionary();
    let store = Store::memory(2.0);
    store
        .learn(Some(&dict), &[clause("はし", "ハシ", true)])
        .unwrap();
    let learned = store.index().get("はし", "ハシ").unwrap();
    assert!(learned.shape(&dict, "はし", "ハシ").is_some());
    assert_eq!(ranked(&store, &dict, "はしをわたる")[0], "ハシを渡る");
}

#[test]
fn forgetting_removes_only_the_latest_record_and_survives_reload() {
    let dir = TempFile::new("forget");
    let dict = dictionary();
    let store = Store::open(dir.path(), 2.0).unwrap();
    // 「これは良いと思う」, then 「あれは良いとはいえない」: both contain 良い.
    store
        .learn(
            Some(&dict),
            &[clause("よいと", "良いと", true), clause("はし", "橋", true)],
        )
        .unwrap();
    store
        .learn(
            Some(&dict),
            &[
                clause("よいと", "良いと", true),
                clause("わたる", "渡る", true),
            ],
        )
        .unwrap();
    assert_eq!(
        bonus(&store, "よい", "良い"),
        Some(2 * ACCEPTED_BONUS),
        "word evidence from both records"
    );
    assert!(store.forget("よい", "良い").unwrap());
    let check = |store: &Store| {
        assert_eq!(bonus(store, "よい", "良い"), Some(ACCEPTED_BONUS));
        assert_eq!(bonus(store, "よいと", "良いと"), Some(MANUAL_BONUS));
        assert_eq!(bonus(store, "はし", "橋"), Some(MANUAL_BONUS));
        assert_eq!(
            bonus(store, "わたる", "渡る"),
            None,
            "latest record removed"
        );
    };
    check(&store);
    let reopened = Store::open(dir.path(), 2.0).unwrap();
    check(&reopened);
    // A second forget reaches the earlier record; a third finds nothing.
    assert!(reopened.forget("よい", "良い").unwrap());
    assert_eq!(bonus(&reopened, "はし", "橋"), None);
    assert!(!reopened.forget("よい", "良い").unwrap());
    assert!(reopened.index().is_empty());
}

#[test]
fn processes_share_one_journal_and_damaged_lines_are_skipped() {
    let dir = TempFile::new("share");
    let dict = dictionary();
    let a = Store::open(dir.path(), 2.0).unwrap();
    let b = Store::open(dir.path(), 2.0).unwrap();
    a.learn(Some(&dict), &[clause("はし", "橋", true)]).unwrap();
    assert_eq!(bonus(&b, "はし", "橋"), None);
    b.refresh().unwrap();
    assert_eq!(bonus(&b, "はし", "橋"), Some(MANUAL_BONUS));
    // Reading back our own lines does not count them twice.
    a.refresh().unwrap();
    assert_eq!(bonus(&a, "はし", "橋"), Some(MANUAL_BONUS));
    assert!(b.forget("はし", "橋").unwrap());
    a.refresh().unwrap();
    assert_eq!(bonus(&a, "はし", "橋"), None);
    // A torn write without a newline must not swallow the next record.
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.path())
        .unwrap()
        .write_all(b"R\tbroken\tM\t")
        .unwrap();
    a.learn(Some(&dict), &[clause("は\tし", "橋\\", true)])
        .unwrap();
    let reopened = Store::open(dir.path(), 2.0).unwrap();
    assert_eq!(bonus(&reopened, "は\tし", "橋\\"), Some(MANUAL_BONUS));
    assert_eq!(bonus(&reopened, "はし", "橋"), None);
}

/// Lines of another device are joined at the end, where they are older than what precedes them
/// (Pinohub Sync): they are read in the order they were written.
#[test]
fn lines_joined_from_another_device_are_read_in_time_order() {
    let dir = TempFile::new("joined");
    let line = |time: u32, surface: &str| format!("R\t1-{time:x}-1\tM\tはし\t{surface}\n");
    let append = |text: &str| {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(dir.path())
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    };
    // this device: 橋 is learned, everything is cleared, then 箸
    let own = format!(
        "# kakiume-learning 1\n{}C\t1-30-2\n{}",
        line(0x10, "橋"),
        line(0x50, "箸")
    );
    std::fs::write(dir.path(), own).unwrap();
    let store = Store::open(dir.path(), 2.0).unwrap();
    let commits = |store: &Store| {
        store
            .commits()
            .unwrap()
            .into_iter()
            .map(|commit| commit.surface)
            .collect::<Vec<_>>()
    };
    assert_eq!(commits(&store), ["箸"]);
    // the other device typed both before and after the clear, without knowing of it
    append(&format!("{}{}", line(0x20, "端"), line(0x40, "嘴")));
    store.refresh().unwrap();
    assert_eq!(bonus(&store, "はし", "橋"), None);
    assert_eq!(bonus(&store, "はし", "端"), None);
    assert_eq!(bonus(&store, "はし", "嘴"), Some(MANUAL_BONUS));
    assert_eq!(commits(&store), ["箸", "嘴"]);
    // newer than every clear, older than the last record: only the order of the history changes
    append(&line(0x45, "梯"));
    store.refresh().unwrap();
    assert_eq!(commits(&store), ["箸", "梯", "嘴"]);
    // a clear made on the other device before 箸 takes away what was older than it
    append("C\t1-48-3\n");
    store.refresh().unwrap();
    assert_eq!(commits(&store), ["箸"]);
    assert_eq!(commits(&Store::open(dir.path(), 2.0).unwrap()), ["箸"]);
    // a pause and its end apply as they were made, not as they arrived
    append("P\t1-70-4\t0\nP\t1-60-5\t1\n");
    store.refresh().unwrap();
    assert!(!store.paused());
}

/// A deletion made on a computer whose clock is ahead: what is typed here once it has arrived is not taken by it.
#[test]
fn what_is_typed_after_a_clear_of_a_clock_ahead_is_kept() {
    use std::io::Write;
    let dir = TempFile::new("clock");
    let dict = dictionary();
    let store = Store::open(dir.path(), 2.0).unwrap();
    store.learn(Some(&dict), &[clause("はし", "橋", true)]).unwrap();
    let ahead = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        + 3_600_000_000_000;
    // joined from the other computer
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.path())
        .unwrap()
        .write_all(format!("C\t1-{ahead:x}-1\n").as_bytes())
        .unwrap();
    store.learn(Some(&dict), &[clause("はし", "箸", true)]).unwrap();
    let reopened = Store::open(dir.path(), 2.0).unwrap();
    for store in [&store, &reopened] {
        assert_eq!(bonus(store, "はし", "橋"), None);
        assert_eq!(bonus(store, "はし", "箸"), Some(MANUAL_BONUS));
    }
}

#[test]
fn learned_guard_vetoes_weak_corrections_only() {
    let evaluation = Evaluation {
        disagreements: vec![
            Disagreement {
                span: 0..3,
                margin: 1.0,
                prefix: "箸".as_bytes().to_vec(),
            },
            Disagreement {
                span: 6..9,
                margin: 0.5,
                prefix: "橋を和".as_bytes().to_vec(),
            },
        ],
    };
    let guard = |min_margin| Guard {
        bytes: 0..3,
        min_margin,
    };
    assert_eq!(evaluation.correction(&[], 0.0), Some("箸".as_bytes()));
    // Rejecting the guarded one moves on to the next, unguarded disagreement.
    assert_eq!(
        evaluation.correction(&[guard(2.0)], 0.0),
        Some("橋を和".as_bytes())
    );
    assert_eq!(
        evaluation.correction(&[guard(0.9)], 0.0),
        Some("箸".as_bytes())
    );
    // A near tie is not a correction: the dictionary's draft stays.
    assert_eq!(evaluation.correction(&[], 1.0), Some("箸".as_bytes()));
    assert_eq!(evaluation.correction(&[guard(2.0)], 1.0), None);
    assert_eq!(evaluation.correction(&[], 1.5), None);
    // Guards come from the pieces of the draft that reproduce history.
    let dict = dictionary();
    let store = Store::memory(2.0);
    store
        .learn(Some(&dict), &[clause("はし", "橋", true)])
        .unwrap();
    let index = store.index();
    let path = search::exact_path(&dict, "はしを", "橋を").unwrap();
    assert_eq!(
        learning::guards(Some(&index), None, "はしを", &path.pieces),
        vec![Guard {
            bytes: 0.."橋".len(),
            min_margin: 2.0
        }]
    );
}

/// The model always prefers 箸 over a 橋 draft, with a fixed confidence.
struct PrefersChopsticks(f32);
impl Evaluator for PrefersChopsticks {
    fn evaluate(
        &mut self,
        reading: &str,
        _: &str,
        _: &str,
        text: &str,
    ) -> Result<Evaluation, String> {
        let disagree = reading.starts_with("はし") && text.starts_with('橋');
        Ok(Evaluation {
            disagreements: disagree
                .then(|| Disagreement {
                    span: 0.."橋".len(),
                    margin: self.0,
                    prefix: "箸".as_bytes().to_vec(),
                })
                .into_iter()
                .collect(),
        })
    }
}
fn context(store: &Arc<Store>, margin: f32) -> KakiumeContext {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dictionary());
    settings.learning = Some(store.clone());
    let settings = Arc::new(settings);
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(settings, Box::new(PrefersChopsticks(margin)));
    ctx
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
fn key(ctx: &mut KakiumeContext, codepoint: u32) -> String {
    let mut commit = String::new();
    for kind in [KEY_DOWN, KEY_UP] {
        commit += &ctx
            .handle(&KakiumeKeyEvent {
                kind,
                codepoint,
                modifiers: 0,
            })
            .commit;
    }
    commit
}
fn drain(ctx: &mut KakiumeContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while ctx.neural.pending() {
        assert!(Instant::now() < deadline, "worker timed out");
        ctx.poll_neural();
        std::thread::sleep(Duration::from_millis(1));
    }
}
// Convert, pick 橋 by hand, commit.
fn choose_bridge(ctx: &mut KakiumeContext) {
    text(ctx, "hashiwowataru");
    drain(ctx);
    assert_eq!(ctx.preedit(), "箸を渡る");
    key(ctx, b' ' as u32);
    drain(ctx);
    key(ctx, b' ' as u32);
    assert_eq!(ctx.preedit(), "橋を渡る");
    assert_eq!(key(ctx, config::ENTER_KEY), "橋を渡る");
}

#[test]
fn committed_choice_beats_a_weak_model_correction_but_not_a_confident_one() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store, 1.0);
    choose_bridge(&mut ctx);
    assert_eq!(bonus(&store, "はし", "橋"), Some(MANUAL_BONUS));
    assert_eq!(bonus(&store, "わたる", "渡る"), Some(ACCEPTED_BONUS));
    // Adjacent clauses of the commit are pairs; one chosen by hand makes it strong.
    let index = store.index();
    let pair = |reading, surface| index.pair(reading, surface).map(|pair| pair.bonus);
    assert_eq!(pair("はしを", "橋を"), Some(MANUAL_BONUS));
    assert_eq!(pair("をわたる", "を渡る"), Some(ACCEPTED_BONUS));
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "橋を渡る", "margin 1.0 < guard 2.0");
    key(&mut ctx, config::ESCAPE_KEY);

    let mut confident = context(&store, 3.0);
    text(&mut confident, "hashiwowataru");
    drain(&mut confident);
    assert_eq!(confident.preedit(), "箸を渡る", "margin 3.0 > guard 2.0");
}

#[test]
fn sensitive_fields_and_forgotten_choices_are_not_learned() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store, 0.0);
    ctx.sensitive = true;
    choose_bridge(&mut ctx);
    assert!(store.index().is_empty());

    ctx.sensitive = false;
    choose_bridge(&mut ctx);
    assert_eq!(bonus(&store, "はし", "橋"), Some(MANUAL_BONUS));
    // Live conversion now drafts 橋; select it in conversion and forget it.
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    key(&mut ctx, b' ' as u32);
    drain(&mut ctx);
    assert_eq!(ctx.segments[0].candidates[ctx.segments[0].selected], "橋");
    let consumed = ctx.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: config::CTRL_KEY,
        modifiers: config::CTRL,
    });
    assert!(consumed.consumed);
    for kind in [KEY_DOWN, KEY_UP] {
        ctx.handle(&KakiumeKeyEvent {
            kind,
            codepoint: config::DELETE_KEY,
            modifiers: config::CTRL,
        });
    }
    ctx.handle(&KakiumeKeyEvent {
        kind: KEY_UP,
        codepoint: config::CTRL_KEY,
        modifiers: 0,
    });
    assert_eq!(bonus(&store, "はし", "橋"), None);
    assert_eq!(ctx.preedit(), "橋を渡る", "display is unchanged");
    // Committing the forgotten surface does not learn it again.
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "橋を渡る");
    assert_eq!(bonus(&store, "はし", "橋"), None);
}

#[test]
fn learning_settings_are_strict() {
    let dir = TempFile::new("settings");
    std::fs::write(dir.0.join("romaji.tsv"), "# empty\n").unwrap();
    let load = |learning: &str| {
        let path = dir.0.join("settings.jsonc");
        let body = if learning.is_empty() {
            "{\"romaji\": \"romaji.tsv\"}".to_owned()
        } else {
            format!("{{\"romaji\": \"romaji.tsv\", {learning}}}")
        };
        std::fs::write(&path, body).unwrap();
        config::load(&path, false)
    };
    // Unit tests keep history off unless configured.
    assert!(load("").unwrap().learning.is_none());
    assert!(load("\"learning\": {\"enabled\": false}").unwrap().learning.is_none());
    let settings = load("\"learning\": {\"path\": \"history.tsv\", \"zenz_margin\": 1.5}").unwrap();
    assert!(settings.learning.is_some());
    for invalid in [
        "\"learning\": true",
        "\"learning\": {\"enabled\": \"yes\"}",
        "\"learning\": {\"zenz_margin\": -1}",
        "\"learning\": {\"limit\": 10}",
        "\"learning\": {\"path\": \"\"}",
    ] {
        assert!(load(invalid).is_err(), "{invalid}");
    }
}

/// The model agrees with every draft.
struct Agrees;
impl Evaluator for Agrees {
    fn evaluate(&mut self, _: &str, _: &str, _: &str, _: &str) -> Result<Evaluation, String> {
        Ok(Evaluation {
            disagreements: Vec::new(),
        })
    }
}

#[test]
fn segment_editing_ranks_a_clause_by_the_selected_previous_clause() {
    let store = Arc::new(Store::memory(2.0));
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(idiom_dictionary());
    settings.learning = Some(store.clone());
    let settings = Arc::new(settings);
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(settings, Box::new(Agrees));
    store
        .learn(
            ctx.settings.dictionary.as_ref(),
            &[
                clause("ちちの", "父の", true),
                joined("おもい", "想い", true),
            ],
        )
        .unwrap();
    text(&mut ctx, "chichinoomoi");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "父の想い");
    key(&mut ctx, b' ' as u32);
    drain(&mut ctx);
    let readings: Vec<_> = ctx.segments.iter().map(|s| s.reading.as_str()).collect();
    assert_eq!(readings, ["ちちの", "おもい"]);
    assert_eq!(ctx.choices("おもい", 1)[0], "想い");
    let milk = ctx.segments[0]
        .candidates
        .iter()
        .position(|candidate| candidate == "乳の")
        .unwrap();
    ctx.segments[0].selected = milk;
    assert_eq!(ctx.choices("おもい", 1)[0], "重い");
}

#[test]
fn the_history_editor_lists_deletes_and_clears_for_every_process() {
    let dir = TempFile::new("editor");
    let dict = dictionary();
    let ime = Store::open(dir.path(), 2.0).unwrap();
    let tool = Store::open(dir.path(), 2.0).unwrap();
    ime.learn(
        Some(&dict),
        &[
            clause("はしを", "橋を", true),
            joined("わたる", "渡る", false),
        ],
    )
    .unwrap();
    ime.learn(Some(&dict), &[clause("はしを", "橋を", false)])
        .unwrap();
    let items = tool.items().unwrap();
    // The most recent commit comes first: はしを was committed again last.
    let position = |reading: &str| {
        items
            .iter()
            .position(|item| item.reading == reading)
            .unwrap()
    };
    assert!(position("はしを") < position("わたる"));
    // Inside one commit the sentence's order is kept: not alphabetical order.
    let ordered = Store::memory(2.0);
    ordered
        .learn(
            Some(&dict),
            &[
                clause("わたる", "渡る", true),
                joined("はしを", "橋を", true),
            ],
        )
        .unwrap();
    let order: Vec<_> = ordered
        .items()
        .unwrap()
        .into_iter()
        .filter(|item| item.before.is_none())
        .map(|item| item.reading)
        .collect();
    assert_eq!(order, ["わたる", "はしを", "はし", "を"]);
    let find = |items: &[learning::Item], before: bool, reading: &str| {
        items
            .iter()
            .find(|item| item.before.is_some() == before && item.reading == reading)
            .cloned()
    };
    let clause_item = find(&items, false, "はしを").unwrap();
    assert_eq!(
        (
            clause_item.surface.as_str(),
            clause_item.manual,
            clause_item.accepted
        ),
        ("橋を", 1, 1)
    );
    let pair_item = find(&items, true, "わたる").unwrap();
    assert_eq!(pair_item.before, Some(("はしを".into(), "橋を".into())));
    // Words inside the clause are listed as their own items.
    assert!(find(&items, false, "はし").is_some());

    // Deleting a clause removes it from every commit, not just the latest.
    tool.delete(&[clause_item]).unwrap();
    assert!(find(&tool.items().unwrap(), false, "はしを").is_none());
    ime.refresh().unwrap();
    assert_eq!(bonus(&ime, "はしを", "橋を"), None);
    assert!(
        ime.index().pair("はしをわたる", "橋を渡る").is_some(),
        "the pair stays"
    );
    // Replaying our own deletion must not undo a later commit.
    tool.learn(Some(&dict), &[clause("はしを", "橋を", true)])
        .unwrap();
    tool.refresh().unwrap();
    assert_eq!(bonus(&tool, "はしを", "橋を"), Some(MANUAL_BONUS));
    ime.refresh().unwrap();
    assert_eq!(bonus(&ime, "はしを", "橋を"), Some(MANUAL_BONUS));

    tool.clear().unwrap();
    tool.learn(Some(&dict), &[clause("よい", "良い", true)])
        .unwrap();
    for store in [&tool, &ime] {
        store.refresh().unwrap();
        let items = store.items().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].surface, "良い");
    }
    let reopened = Store::open(dir.path(), 2.0).unwrap();
    assert_eq!(reopened.items().unwrap(), tool.items().unwrap());
}

#[test]
fn inserted_text_is_not_learned_but_is_the_context_of_the_next_clause() {
    let store = Arc::new(Store::memory(2.0));
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(idiom_dictionary());
    settings.learning = Some(store.clone());
    let settings = Arc::new(settings);
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(settings, Box::new(Agrees));
    // 父の inserted as fixed text, おもい typed and chosen as 想い.
    let mut commit = String::new();
    ctx.append_output(
        &config::KeyOutput::Text(config::TextOutput {
            text: "父の".into(),
            convert: false,
            split: false,
            merge: false,
            reading: Some("ちちの".into()),
            alternatives: Vec::new(),
        }),
        &mut commit,
    );
    text(&mut ctx, "omoi");
    drain(&mut ctx);
    key(&mut ctx, b' ' as u32);
    drain(&mut ctx);
    let focused = &mut ctx.segments[ctx.focused_segment];
    assert_eq!(focused.reading, "おもい");
    focused.selected = focused
        .candidates
        .iter()
        .position(|candidate| candidate == "想い")
        .unwrap();
    focused.manual = true;
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "父の想い");
    assert_eq!(
        bonus(&store, "ちちの", "父の"),
        None,
        "inserted text is not learned"
    );
    assert_eq!(bonus(&store, "おもい", "想い"), Some(MANUAL_BONUS));
    let dict = ctx.settings.dictionary.as_ref().unwrap();
    assert_eq!(after(&store, dict, ("ちちの", "父の"), "おもい"), "想い");
    let items = store.items().unwrap();
    assert!(items
        .iter()
        .any(|item| item.before == Some(("ちちの".into(), "父の".into()))));

    // Inserted convertible text is not learned either, even inside typed text.
    let store = Arc::new(Store::memory(2.0));
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(idiom_dictionary());
    settings.learning = Some(store.clone());
    let settings = Arc::new(settings);
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(settings, Box::new(Agrees));
    text(&mut ctx, "chichino");
    ctx.append_output(&config::KeyOutput::Text("おもい".into()), &mut commit);
    drain(&mut ctx);
    key(&mut ctx, b' ' as u32);
    drain(&mut ctx);
    let readings: Vec<_> = ctx.segments.iter().map(|s| s.reading.as_str()).collect();
    assert_eq!(readings, ["ちち", "の", "おもい"]);
    key(&mut ctx, config::ENTER_KEY);
    assert!(bonus(&store, "ちち", "乳").is_some());
    assert!(store
        .items()
        .unwrap()
        .iter()
        .all(|item| item.reading != "おもい"));
}

#[test]
fn pausing_learning_is_shared_and_keeps_the_history_in_use() {
    let dir = TempFile::new("pause");
    let dict = dictionary();
    let ime = Store::open(dir.path(), 2.0).unwrap();
    let tool = Store::open(dir.path(), 2.0).unwrap();
    ime.learn(Some(&dict), &[clause("はし", "橋", true)])
        .unwrap();
    tool.set_paused(true).unwrap();
    assert!(tool.paused() && ime.paused());
    ime.learn(Some(&dict), &[clause("はし", "箸", true)])
        .unwrap();
    assert_eq!(bonus(&ime, "はし", "箸"), None, "paused: not recorded");
    assert_eq!(
        ranked(&ime, &dict, "はし")[0],
        "橋",
        "history still applies"
    );
    tool.clear().unwrap();
    assert!(ime.paused(), "clearing the history keeps the pause");
    tool.set_paused(false).unwrap();
    ime.learn(Some(&dict), &[clause("はし", "箸", true)])
        .unwrap();
    tool.refresh().unwrap();
    assert_eq!(bonus(&tool, "はし", "箸"), Some(MANUAL_BONUS));
    let reopened = Store::open(dir.path(), 2.0).unwrap();
    assert!(!reopened.paused());
}

#[test]
fn kana_scripts_chosen_while_typing_are_learned_like_manual_picks() {
    use crate::config::Command;
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store, 1.0);
    text(&mut ctx, "hashi");
    drain(&mut ctx);
    let mut commit = String::new();
    assert!(ctx.execute_command(Command::Katakana, &mut commit));
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "ハシ");
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "ハシ");
    assert_eq!(bonus(&store, "はし", "ハシ"), Some(MANUAL_BONUS));
    // Half-width katakana is a choice like any other; the alphabet is not learned.
    text(&mut ctx, "hashi");
    drain(&mut ctx);
    assert!(ctx.execute_command(Command::HalfKatakana, &mut commit));
    drain(&mut ctx);
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "ﾊｼ");
    assert_eq!(bonus(&store, "はし", "ﾊｼ"), Some(MANUAL_BONUS));
    text(&mut ctx, "hashi");
    drain(&mut ctx);
    assert!(ctx.execute_command(Command::HalfAlphabet, &mut commit));
    drain(&mut ctx);
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "hashi");
    assert_eq!(bonus(&store, "はし", "hashi"), None);
}

// Text typed in a kana script (the Muhenkan key held), like the keyevent.lua
// that holds Escape for katakana.
fn script_context(store: &Arc<Store>) -> KakiumeContext {
    let mut settings = config::test_settings().unwrap();
    let mut dict = dictionary();
    for (reading, surface) in [
        ("あめりか", "アメリカ"),
        ("あめりか", "亜米利加"),
        ("たい", "体"),
        ("たい", "タイ"),
    ] {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.entry(reading.into()).or_default().push(Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost: 5,
        });
    }
    settings.dictionary = Some(dict);
    settings.learning = Some(store.clone());
    settings.conversion.backend = neural::Backend::Dictionary;
    let def = config::KeyScript {
        source: Arc::from(
            br#"function keyevent()
                if modifiers.Muhenkan then default {script = "katakana"} else default() end
            end"#
                .as_slice(),
        ),
        source_name: "test-keyevent.lua".into(),
    };
    let vm = keyscript::Runtime::load(&def).unwrap();
    settings.trigger_on_press = vm.trigger_on_press().unwrap_or_default();
    settings.key_script = Some(def);
    KakiumeContext::with_settings(Arc::new(settings))
}

// Types `romaji` with Muhenkan held (katakana) or not.
fn type_keys(ctx: &mut KakiumeContext, romaji: &str, katakana: bool) {
    if katakana {
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: config::MUHENKAN_KEY,
            modifiers: 0,
        });
    }
    for ch in romaji.chars() {
        for kind in [KEY_DOWN, KEY_UP] {
            ctx.handle(&KakiumeKeyEvent {
                kind,
                codepoint: ch.to_ascii_uppercase() as u32,
                modifiers: 0,
            });
        }
    }
    if katakana {
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_UP,
            codepoint: config::MUHENKAN_KEY,
            modifiers: 0,
        });
    }
}

#[test]
fn katakana_typed_as_such_is_accepted_word_by_word() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = script_context(&store);
    type_keys(&mut ctx, "amerikatai", true);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "アメリカタイ");
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "アメリカタイ");
    // Counted as confirmed results, not as picks, and per dictionary word.
    assert_eq!(bonus(&store, "あめりか", "アメリカ"), Some(ACCEPTED_BONUS));
    assert_eq!(bonus(&store, "たい", "タイ"), Some(ACCEPTED_BONUS));
    assert_eq!(bonus(&store, "あめりかたい", "アメリカタイ"), None);
    // The words are adjacent: the second is also learned after the first.
    assert!(store
        .index()
        .following("あめりか", "アメリカ")
        .iter()
        .any(|pair| pair.reading == "たい" && pair.surface == "タイ"));
    // Unknown katakana is one clause; a single character is not learned.
    type_keys(&mut ctx, "pokemo", true);
    drain(&mut ctx);
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "ポケモ");
    assert_eq!(bonus(&store, "ぽけも", "ポケモ"), Some(ACCEPTED_BONUS));
    type_keys(&mut ctx, "no", true);
    drain(&mut ctx);
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "ノ");
    assert_eq!(bonus(&store, "の", "ノ"), None);
    // Typed without the script key, the same reading is an ordinary conversion.
    type_keys(&mut ctx, "amerika", false);
    drain(&mut ctx);
    key(&mut ctx, config::ENTER_KEY);
    assert_eq!(bonus(&store, "あめりか", "あめりか"), None);
}

#[test]
fn katakana_typed_next_to_converted_text_is_learned_with_it() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = script_context(&store);
    type_keys(&mut ctx, "hashi", false);
    type_keys(&mut ctx, "amerika", true);
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "箸アメリカ");
    key(&mut ctx, config::ENTER_KEY);
    assert!(bonus(&store, "はし", "箸").is_some());
    assert_eq!(bonus(&store, "あめりか", "アメリカ"), Some(ACCEPTED_BONUS));
    assert!(store
        .index()
        .following("はし", "箸")
        .iter()
        .any(|pair| pair.surface == "アメリカ"));
}

#[test]
fn a_composition_the_host_committed_is_learned_like_an_enter_commit() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store, 1.0);
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    assert_eq!(ctx.preedit(), "箸を渡る");
    // The host took Enter; the adapter reports it for the core it set aside.
    unsafe { kakiume_learn_external_commit(&mut ctx) };
    assert_eq!(ctx.preedit(), "");
    assert_eq!(bonus(&store, "はし", "箸"), Some(ACCEPTED_BONUS));
    assert!(bonus(&store, "わたる", "渡る").is_some());
    // Nothing left to learn from a second report.
    unsafe { kakiume_learn_external_commit(&mut ctx) };
    assert_eq!(bonus(&store, "はし", "箸"), Some(ACCEPTED_BONUS));
    // A password field is not recorded this way either.
    let other = Arc::new(Store::memory(2.0));
    let mut ctx = context(&other, 1.0);
    ctx.sensitive = true;
    text(&mut ctx, "hashiwowataru");
    drain(&mut ctx);
    unsafe { kakiume_learn_external_commit(&mut ctx) };
    assert_eq!(bonus(&other, "はし", "箸"), None);
}

#[test]
fn words_left_after_dropping_short_ones_are_not_shown_as_clauses() {
    let store = Store::memory(2.0).with_min_length(3);
    let dict = dictionary();
    // はし and を are too short to be stored; わたる stays behind as a word.
    store
        .learn(
            Some(&dict),
            &[
                clause("はしをわたる", "橋を渡る", true),
                joined("つぎの", "次の", false),
            ],
        )
        .unwrap();
    let commit = &store.commits().unwrap()[0];
    assert!(commit.entries.iter().any(|entry| entry.surface == "渡る"));
    assert_eq!(commit.surface, "橋を渡る次の");
    assert_eq!(commit.reading, "はしをわたるつぎの");
    assert_eq!(
        commit
            .parts
            .iter()
            .map(|part| part.manual)
            .collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn a_commit_shows_the_whole_text_including_what_was_not_learned() {
    let dir = TempFile::new("whole");
    let dict = dictionary();
    let store = Store::open(dir.path(), 2.0).unwrap().with_min_length(3);
    let fixed = Clause {
        learn: false,
        ..clause("1", "1", false)
    };
    store
        .learn(
            Some(&dict),
            &[
                fixed,
                joined("はしをわたる", "橋を渡る", true),
                joined("を", "を", false),
                joined("つぎの", "次の", false),
            ],
        )
        .unwrap();
    // Another process, and a later session, read the same text from the journal.
    let reopened = Store::open(dir.path(), 2.0).unwrap();
    for store in [&store, &reopened] {
        let commit = &store.commits().unwrap()[0];
        assert_eq!(commit.surface, "1橋を渡るを次の");
        assert_eq!(commit.reading, "1はしをわたるをつぎの");
        assert_eq!(
            commit
                .parts
                .iter()
                .map(|part| part.manual)
                .collect::<Vec<_>>(),
            [false, true, false, false]
        );
    }
    // Nothing of the fixed or short parts is learned.
    assert_eq!(bonus(&store, "1", "1"), None);
    assert_eq!(bonus(&store, "を", "を"), None);
    // A journal without the `T` line (an older version) still reads.
    let old = TempFile::new("old");
    std::fs::write(old.path(), "R\tx\tM\tはし\t橋\n").unwrap();
    let commit = &Store::open(old.path(), 2.0).unwrap().commits().unwrap()[0];
    assert_eq!(commit.surface, "橋");
    assert!(commit.parts[0].manual);
}

#[test]
fn commits_show_the_learned_text_as_a_whole_and_forget_one_at_a_time() {
    let store = Store::memory(2.0);
    let dict = dictionary();
    // A clause made of several dictionary words, then plain clauses.
    store
        .learn(
            Some(&dict),
            &[
                clause("はしをわたる", "橋を渡る", true),
                joined("よい", "良い", false),
            ],
        )
        .unwrap();
    store
        .learn(Some(&dict), &[clause("はし", "箸", true)])
        .unwrap();
    let commits = store.commits().unwrap();
    assert_eq!(commits.len(), 2);
    // The latest commit first; words inside a clause and pairs are not clauses.
    assert_eq!(
        (commits[0].reading.as_str(), commits[0].surface.as_str()),
        ("はし", "箸")
    );
    assert_eq!(commits[1].surface, "橋を渡る良い");
    assert_eq!(commits[1].reading, "はしをわたるよい");
    assert_eq!(
        commits[1]
            .parts
            .iter()
            .map(|part| part.manual)
            .collect::<Vec<_>>(),
        [true, false]
    );
    // The details keep every learned entry, including the pair and the words.
    assert!(commits[1]
        .entries
        .iter()
        .any(|entry| entry.before.as_deref() == Some("橋を渡る") && entry.surface == "良い"));
    assert!(commits[1]
        .entries
        .iter()
        .any(|entry| entry.surface == "渡る"));
    // Forgetting a commit removes only what it taught.
    let id = commits[1].id.clone();
    store.forget_commit(&id).unwrap();
    assert_eq!(bonus(&store, "はしをわたる", "橋を渡る"), None);
    assert_eq!(bonus(&store, "わたる", "渡る"), None);
    assert_eq!(bonus(&store, "はし", "箸"), Some(MANUAL_BONUS));
    assert_eq!(store.commits().unwrap().len(), 1);
    // Forgetting again, or an unknown commit, is harmless.
    store.forget_commit(&id).unwrap();
    store.forget_commit("nothing").unwrap();
    assert_eq!(store.commits().unwrap().len(), 1);
}

#[test]
fn short_readings_are_not_learned_but_stay_context() {
    let store = Store::memory(2.0).with_min_length(3);
    let dict = dictionary();
    store
        .learn(
            Some(&dict),
            &[
                clause("はし", "箸", true),
                joined("わたる", "渡る", false),
                joined("を", "を", false),
            ],
        )
        .unwrap();
    // Two characters or fewer: neither alone nor as a word of a clause.
    assert_eq!(bonus(&store, "はし", "箸"), None);
    assert_eq!(bonus(&store, "を", "を"), None);
    // The three-character clause is learned, with the short one before it as
    // context of a pair.
    assert!(bonus(&store, "わたる", "渡る").is_some());
    assert!(store
        .index()
        .following("はし", "箸")
        .iter()
        .any(|pair| pair.surface == "渡る"));
    // A commit made only of short clauses leaves no record at all.
    store
        .learn(Some(&dict), &[clause("よい", "良い", true)])
        .unwrap();
    assert_eq!(store.commits().unwrap().len(), 1);
    // Words inside a long clause follow the same rule.
    let store = Store::memory(2.0).with_min_length(3);
    store
        .learn(Some(&dict), &[clause("はしをわたる", "橋を渡る", true)])
        .unwrap();
    assert!(bonus(&store, "はしをわたる", "橋を渡る").is_some());
    assert_eq!(bonus(&store, "はし", "橋"), None);
    assert!(bonus(&store, "わたる", "渡る").is_some());
}

fn press(ctx: &mut KakiumeContext, codepoint: u32, modifiers: u32) -> Output {
    let mut last = None;
    for kind in [KEY_DOWN, KEY_UP] {
        last = Some(ctx.handle(&KakiumeKeyEvent {
            kind,
            codepoint,
            modifiers,
        }));
    }
    last.unwrap()
}
fn notice(ctx: &KakiumeContext) -> String {
    unsafe { std::ffi::CStr::from_ptr(kakiume_notice(ctx)) }
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn ctrl_delete_asks_before_deleting_the_latest_learning() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store, 1.0);
    // Nothing learned yet: no question (the key goes on to the application).
    press(&mut ctx, config::DELETE_KEY, config::CTRL);
    assert_eq!(notice(&ctx), "");
    choose_bridge(&mut ctx);
    assert!(bonus(&store, "はし", "橋").is_some());
    // The question names the learning and holds the deletion back.
    assert!(press(&mut ctx, config::DELETE_KEY, config::CTRL).consumed);
    assert!(notice(&ctx).contains("橋を渡る"), "{}", notice(&ctx));
    assert!(bonus(&store, "はし", "橋").is_some());
    // Any other key declines, and is not typed.
    assert!(press(&mut ctx, config::ESCAPE_KEY, 0).consumed);
    assert_eq!(notice(&ctx), "");
    assert!(bonus(&store, "はし", "橋").is_some());
    assert_eq!(ctx.preedit(), "");
    // Asking again and accepting with Enter deletes it.
    press(&mut ctx, config::DELETE_KEY, config::CTRL);
    assert_ne!(notice(&ctx), "");
    let answer = press(&mut ctx, config::ENTER_KEY, 0);
    assert!(answer.consumed);
    assert_eq!(answer.commit, "");
    assert_eq!(notice(&ctx), "");
    assert_eq!(bonus(&store, "はし", "橋"), None);
    assert!(store.commits().unwrap().is_empty());
    // Y accepts too, while typing; the key answers and starts no input.
    choose_bridge(&mut ctx);
    text(&mut ctx, "ha");
    press(&mut ctx, config::DELETE_KEY, config::CTRL);
    assert_ne!(notice(&ctx), "");
    press(&mut ctx, b'Y' as u32, 0);
    assert_eq!(bonus(&store, "はし", "橋"), None);
    assert_eq!(ctx.preedit(), "は");
    // Losing focus drops the question.
    press(&mut ctx, config::ESCAPE_KEY, 0);
    choose_bridge(&mut ctx);
    press(&mut ctx, config::DELETE_KEY, config::CTRL);
    assert_ne!(notice(&ctx), "");
    unsafe { kakiume_suspend(&mut ctx) };
    assert_eq!(notice(&ctx), "");
}

fn take_registration(ctx: &mut KakiumeContext) -> Option<(String, String)> {
    let (mut reading, mut surface) = (std::ptr::null(), std::ptr::null());
    let text = |pointer: *const std::ffi::c_char| unsafe {
        std::ffi::CStr::from_ptr(pointer)
            .to_str()
            .unwrap()
            .to_owned()
    };
    (unsafe { kakiume_take_registration(ctx, &mut reading, &mut surface) } == 1)
        .then(|| (text(reading), text(surface)))
}
const F7: u32 = config::F1_KEY + 6;

#[test]
fn ctrl_f7_offers_the_word_being_typed_converted_or_just_committed() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store, 1.0);
    // Nothing typed and nothing committed: an empty form, and the key is taken.
    assert!(press(&mut ctx, F7, config::CTRL).consumed);
    assert_eq!(
        take_registration(&mut ctx),
        Some((String::new(), String::new()))
    );
    assert_eq!(take_registration(&mut ctx), None);
    // Typing: the reading only; the input stays as it was.
    text(&mut ctx, "hashiwo");
    drain(&mut ctx);
    assert!(press(&mut ctx, F7, config::CTRL).consumed);
    assert_eq!(
        take_registration(&mut ctx),
        Some(("はしを".into(), String::new()))
    );
    assert_eq!(ctx.preedit(), "箸を");
    // Converting: the focused clause with the surface now selected.
    text(&mut ctx, "wataru");
    drain(&mut ctx);
    key(&mut ctx, b' ' as u32);
    drain(&mut ctx);
    key(&mut ctx, b' ' as u32);
    assert!(ctx.in_conversion());
    let segment = &ctx.segments[ctx.focused_segment];
    let focused = (
        segment.reading.clone(),
        segment.candidates[segment.selected].clone(),
    );
    assert!(!focused.1.is_empty() && focused.1 != focused.0);
    press(&mut ctx, F7, config::CTRL);
    assert_eq!(take_registration(&mut ctx), Some(focused.clone()));
    assert!(ctx.in_conversion());
    // Just committed: that clause, until the next input starts.
    assert_eq!(key(&mut ctx, config::ENTER_KEY), "橋を渡る");
    press(&mut ctx, F7, config::CTRL);
    assert_eq!(take_registration(&mut ctx), Some(focused));
    text(&mut ctx, "ha");
    press(&mut ctx, F7, config::CTRL);
    assert_eq!(
        take_registration(&mut ctx),
        Some(("は".into(), String::new()))
    );
    press(&mut ctx, config::ESCAPE_KEY, 0);
    press(&mut ctx, F7, config::CTRL);
    assert_eq!(
        take_registration(&mut ctx),
        Some((String::new(), String::new()))
    );
    // A commit without conversion offers its whole text; one equal to the reading has no surface.
    text(&mut ctx, "hashi");
    drain(&mut ctx);
    let committed = key(&mut ctx, config::ENTER_KEY);
    assert!(!committed.is_empty() && committed != "はし");
    press(&mut ctx, F7, config::CTRL);
    assert_eq!(
        take_registration(&mut ctx),
        Some(("はし".into(), committed))
    );
    // With Japanese input off, the key is not ours.
    ctx.set_ime_enabled(false);
    assert!(!press(&mut ctx, F7, config::CTRL).consumed);
    assert_eq!(take_registration(&mut ctx), None);
}

#[test]
fn script_filters_also_suppress_previously_learned_digits_and_english() {
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    for (reading, surface, cost) in [
        ("ご", "後", 10),
        ("ご", "語", 20),
        ("ご", "5", 5),
        ("かい", "回", 10),
        ("てすと", "テスト", 10),
        ("てすと", "TEST", 5),
        ("を", "を", 10),
    ] {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.entry(reading.into()).or_default().push(Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost,
        });
    }
    let store = Store::memory(2.0);
    store
        .learn(
            Some(&dict),
            &[
                Clause {
                    reading: "ご".into(),
                    surface: "5".into(),
                    manual: true,
                    joined: true,
                    learn: true,
                },
                Clause {
                    reading: "かい".into(),
                    surface: "回".into(),
                    manual: false,
                    joined: true,
                    learn: true,
                },
            ],
        )
        .unwrap();
    store
        .learn(
            Some(&dict),
            &[Clause {
                reading: "てすと".into(),
                surface: "TEST".into(),
                manual: true,
                joined: true,
                learn: true,
            }],
        )
        .unwrap();
    let index = store.index();
    let unrestricted = Lexicon {
        dict: &dict,
        learned: Some(&index),
        user: None,
        before: None,
    };
    assert_eq!(search::candidates(unrestricted, "ご", 9)[0], "5");
    assert_eq!(search::candidates(unrestricted, "てすと", 9)[0], "TEST");

    dict.restrict_scripts(false, false);
    let filtered = Lexicon {
        dict: &dict,
        learned: Some(&index),
        user: None,
        before: None,
    };
    assert!(!search::candidates(filtered, "ご", 9).iter().any(|c| c == "5"));
    assert!(
        !search::candidates(filtered, "ごかい", 9)
            .iter()
            .any(|c| c == "5回")
    );
    assert!(
        !search::candidates(filtered, "てすと", 9)
            .iter()
            .any(|c| c == "TEST")
    );
}
