//! Live conversion of long input: the model reads only the end of the reading.
use super::*;
use crate::dictionary::Word;
use crate::neural::{Disagreement, Evaluation, Evaluator};
use std::sync::Mutex;

type Calls = Arc<Mutex<Vec<(String, String, String)>>>;

// Records what the model is asked; `correct` answers with a correction of the
// window's first clause when the window starts with `あ`.
struct Recorder {
    calls: Calls,
    correct: bool,
}
impl Evaluator for Recorder {
    fn evaluate(
        &mut self,
        reading: &str,
        left: &str,
        _: &str,
        text: &str,
    ) -> Result<Evaluation, String> {
        self.calls
            .lock()
            .unwrap()
            .push((reading.into(), left.into(), text.into()));
        if self.correct && reading.starts_with('あ') && text.starts_with('亜') {
            return Ok(Evaluation {
                disagreements: vec![Disagreement {
                    span: 0..3,
                    margin: 10.0,
                    prefix: "阿".as_bytes().to_vec(),
                }],
                scores: Vec::new(),
            });
        }
        Ok(Evaluation::default())
    }
}

fn dictionary() -> Dictionary {
    let mut dict = Dictionary::default();
    dict.left_count = 2;
    dict.matrix = vec![0; 4];
    dict.max_reading = 3;
    for (reading, surface, cost) in [
        ("あ", "亜", 1),
        ("あ", "阿", 2),
        ("い", "伊", 1),
        ("う", "宇", 1),
        ("え", "絵", 1),
        ("お", "尾", 1),
    ] {
        dict.words.entry(reading.into()).or_default().push(Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost,
        });
    }
    dict
}

fn context(window: usize, context: usize, correct: bool) -> (KakiumeContext, Calls) {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dictionary());
    settings.conversion.live_window = window;
    settings.conversion.live_context = context;
    let settings = Arc::new(settings);
    let calls = Calls::default();
    let mut ctx = KakiumeContext::with_settings(settings.clone());
    ctx.neural = neural::Client::with_evaluator(
        settings,
        Box::new(Recorder {
            calls: calls.clone(),
            correct,
        }),
    );
    (ctx, calls)
}
fn type_text(ctx: &mut KakiumeContext, text: &str) {
    for ch in text.chars() {
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ctx.neural.pending() {
            assert!(std::time::Instant::now() < deadline, "worker timed out");
            ctx.poll_neural();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
const TWENTY: &str = "aiueoaiueoaiueoaiueo";

#[test]
fn the_model_reads_the_clauses_of_the_last_characters_and_a_little_context() {
    let (mut ctx, calls) = context(15, 3, false);
    type_text(&mut ctx, TWENTY);
    let calls = calls.lock().unwrap();
    // 20 characters: the window starts at the clause that contains the 15th
    // from the end (the 6th character); the context is whole clauses of at
    // least 3 characters before it.
    let (reading, left, text) = calls.last().unwrap();
    assert_eq!(reading, "あいうえおあいうえおあいうえお");
    assert_eq!(text, "亜伊宇絵尾亜伊宇絵尾亜伊宇絵尾");
    assert_eq!(left, "宇絵尾");
    // Short input is read whole, without context from nothing.
    assert_eq!(calls[0], ("あ".into(), String::new(), "亜".into()));
    // Nothing the model was asked about is longer than the window.
    assert!(calls
        .iter()
        .all(|(reading, _, _)| reading.chars().count() <= 15));
    assert_eq!(ctx.preedit(), "亜伊宇絵尾亜伊宇絵尾亜伊宇絵尾亜伊宇絵尾");
}

#[test]
fn a_window_of_zero_reads_everything_as_before() {
    let (mut ctx, calls) = context(0, 15, false);
    type_text(&mut ctx, TWENTY);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.last().unwrap().0.chars().count(), 20);
    assert_eq!(calls.last().unwrap().1, "");
}

#[test]
fn what_left_the_window_keeps_the_text_the_model_chose() {
    let (mut ctx, _) = context(15, 3, true);
    // With 20 characters the window starts at the 6th, あ, and the model
    // replaces 亜 there with 阿.
    type_text(&mut ctx, TWENTY);
    let chars: Vec<char> = ctx.preedit().chars().collect();
    assert_eq!(chars[5], '阿');
    // One more character moves the window on; the choice stays.
    type_text(&mut ctx, "a");
    let chars: Vec<char> = ctx.preedit().chars().collect();
    assert_eq!(chars.len(), 21);
    assert_eq!(chars[5], '阿');
    // A new input forgets it.
    ctx.handle(&KakiumeKeyEvent {
        kind: KEY_DOWN,
        codepoint: config::ESCAPE_KEY,
        modifiers: 0,
    });
    assert_eq!(ctx.preedit(), "");
}
