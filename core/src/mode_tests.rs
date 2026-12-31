//! Dictionary modes through the public key handling, with real settings files.
use super::*;
use std::ffi::{CStr, CString};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const BINDINGS: &str = "input\tCtrl>Semicolon\tmode_once:greek_math
imeoff\tCtrl>Semicolon\tmode_once:greek_math
input\tCtrl>Quote\tmode:math
imeoff\tCtrl>Quote\tmode:math
conversion\tCtrl>Quote\tmode:math
input\tCtrl>Comma\tmode:medical
conversion\tCtrl>Comma\tmode:medical
input\tCtrl>Period\tmode_off
input\tCtrl>Slash\tmode:greek_math
";
const SEMICOLON: u32 = b';' as u32;
const QUOTE: u32 = b'\'' as u32;
const COMMA: u32 = b',' as u32;
const PERIOD: u32 = b'.' as u32;
const SLASH: u32 = b'/' as u32;

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Folder {
    /// A settings folder with the bundled table, a `math` table of the user's own (the one once bundled) and the
    /// standard assignments plus `BINDINGS`. `extra` is more members of settings.jsonc.
    fn new(extra: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kakiume-modes-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join(MODE_TABLE_DIR)).unwrap();
        let folder = Self(dir);
        for (name, text) in default_mode_tables() {
            folder.write(&format!("{MODE_TABLE_DIR}/{name}.tsv"), text);
        }
        folder.write("special-characters/math.tsv", include_str!("old_tables/math.tsv"));
        folder.write("romaji.tsv", include_str!("../../examples/romaji.tsv"));
        folder.write(
            "bindings.tsv",
            &format!("{}{BINDINGS}", include_str!("../../examples/bindings.tsv")),
        );
        folder.write("keyevent.lua", "function keyevent() default() end");
        folder.settings(extra);
        folder
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap_or_default()
    }
    fn settings(&self, extra: &str) {
        self.write(
            "settings.jsonc",
            &format!(
                "{{\"romaji\": \"romaji.tsv\", \"bindings\": \"bindings.tsv\", \"keyevent\": \"keyevent.lua\", \
                 \"learning\": {{}}{extra}}}"
            ),
        );
    }
    fn open(&self) -> KakiumeContext {
        let settings = config::load(&self.0.join("settings.jsonc"), true).unwrap();
        KakiumeContext::with_settings(Arc::new(settings))
    }
    /// The same, with Japanese input off.
    fn open_off(&self) -> KakiumeContext {
        let mut context = self.open();
        context.set_ime_enabled(false);
        context
    }
}

#[derive(Default)]
struct Typed {
    consumed: bool,
    commit: String,
    preedit: String,
    candidates: Vec<String>,
    selected: usize,
}
impl Typed {
    fn add(&mut self, out: Output) {
        self.consumed |= out.consumed;
        self.commit.push_str(&out.commit);
        self.preedit = out.preedit;
        self.candidates = listed(out.candidates, &out.notes);
        self.selected = out.selected;
    }
}
// A dictionary mode's candidates with the reading shown beside each ("α  alpha").
fn listed(candidates: Vec<String>, notes: &[String]) -> Vec<String> {
    candidates
        .into_iter()
        .zip(notes)
        .map(|(text, note)| match note.as_str() {
            "" | "半" | "全" => text,
            reading => format!("{text}  {reading}"),
        })
        .collect()
}

fn event(c: &mut KakiumeContext, kind: u32, key: u32, modifiers: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind,
        codepoint: key,
        modifiers,
    })
}
fn tap(c: &mut KakiumeContext, key: u32, modifiers: u32) -> Typed {
    let mut typed = Typed::default();
    typed.add(event(c, KEY_DOWN, key, modifiers));
    typed.add(event(c, KEY_UP, key, modifiers));
    typed
}
fn key_of(ch: char) -> (u32, u32) {
    if ch.is_ascii_alphabetic() {
        let shift = if ch.is_ascii_uppercase() {
            config::SHIFT
        } else {
            0
        };
        (u32::from(ch.to_ascii_uppercase()), shift)
    } else {
        let shift = if "<>!?=".contains(ch) {
            config::SHIFT
        } else {
            0
        };
        (u32::from(ch), shift)
    }
}
fn type_keys(c: &mut KakiumeContext, text: &str) -> Typed {
    let mut typed = Typed::default();
    for ch in text.chars() {
        let (key, modifiers) = key_of(ch);
        let next = tap(c, key, modifiers);
        typed.consumed |= next.consumed;
        typed.commit.push_str(&next.commit);
        typed.preedit = next.preedit;
        typed.candidates = next.candidates;
        typed.selected = next.selected;
    }
    typed
}
fn enter(c: &mut KakiumeContext) -> Typed {
    tap(c, config::ENTER_KEY, 0)
}
fn space(c: &mut KakiumeContext) -> Typed {
    tap(c, u32::from(b' '), 0)
}
fn chord(c: &mut KakiumeContext, key: u32) -> Typed {
    tap(c, key, config::CTRL)
}
fn label(c: &KakiumeContext) -> String {
    unsafe { CStr::from_ptr(kakiume_mode_label(c)) }
        .to_str()
        .unwrap()
        .to_owned()
}
fn current(c: &KakiumeContext) -> String {
    unsafe { CStr::from_ptr(kakiume_current_mode(c)) }
        .to_str()
        .unwrap()
        .to_owned()
}
fn indicator(c: &KakiumeContext) -> bool {
    unsafe { kakiume_ime_enabled(c) != 0 }
}

#[test]
fn modes_without_an_assignment_change_nothing() {
    let folder = Folder::new("");
    folder.write("bindings.tsv", include_str!("../../examples/bindings.tsv"));
    let mut with_modes = folder.open();
    fs::remove_dir_all(folder.0.join(MODE_TABLE_DIR)).unwrap();
    let mut without = folder.open();
    let typed = type_keys(&mut with_modes, "alpha");
    assert_eq!(typed.preedit, type_keys(&mut without, "alpha").preedit);
    assert!(!typed.preedit.is_empty());
    for c in [&with_modes, &without] {
        assert_eq!((label(c).as_str(), current(c).as_str()), ("", ""));
    }
    let first = enter(&mut with_modes);
    let second = enter(&mut without);
    assert_eq!(first.commit, second.commit);
    assert!(!first.commit.is_empty());
    for c in [&mut with_modes, &mut without] {
        let typed = chord(c, SEMICOLON);
        assert_eq!((typed.commit.as_str(), label(c).as_str()), ("", ""));
    }
}

// Example 1: from direct input, one α.
#[test]
fn a_one_commit_mode_from_direct_input() {
    let folder = Folder::new("");
    let mut c = folder.open_off();
    let typed = chord(&mut c, SEMICOLON);
    assert!(typed.consumed);
    assert_eq!(label(&c), "greek_math");
    assert!(!indicator(&c));
    let typed = type_keys(&mut c, "al");
    assert!(typed.consumed);
    assert_eq!(typed.preedit, "al");
    assert_eq!(typed.candidates, ["α  alpha"]);
    assert_eq!(typed.selected, 0, "`commit` writes it");
    let typed = type_keys(&mut c, "pha");
    assert_eq!(typed.preedit, "α");
    assert!(typed.candidates.is_empty());
    let typed = enter(&mut c);
    assert_eq!(typed.commit, "α");
    assert_eq!(typed.preedit, "");
    assert_eq!(label(&c), "");
    assert!(!indicator(&c));
    assert!(!type_keys(&mut c, "a").consumed, "direct input again");
}

#[test]
fn auto_commit_takes_the_rest_of_the_reading() {
    let folder = Folder::new(", \"mode_options\": {\"auto_commit\": true}");
    // From direct input: the mode ends at once, and the rest must not reach the application.
    let mut c = folder.open_off();
    chord(&mut c, SEMICOLON);
    let typed = type_keys(&mut c, "al");
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("α", ""));
    assert_eq!(label(&c), "");
    for ch in "pha".chars() {
        let (key, modifiers) = key_of(ch);
        assert_ne!(
            unsafe {
                kakiume_would_consume(
                    &c,
                    &KakiumeKeyEvent {
                        kind: KEY_DOWN,
                        codepoint: key,
                        modifiers,
                    },
                )
            },
            0
        );
        let typed = tap(&mut c, key, modifiers);
        assert!(typed.consumed, "{ch}");
        assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("", ""));
    }
    assert!(!type_keys(&mut c, "a").consumed, "nothing left to take");

    // With Japanese input on: a different key ends the rest and is typed normally.
    let mut c = folder.open();
    chord(&mut c, SLASH);
    assert_eq!(type_keys(&mut c, "al").commit, "α");
    assert_eq!(type_keys(&mut c, "ph").preedit, "");
    let typed = type_keys(&mut c, "bet");
    assert_eq!(typed.commit, "β", "`b` is not the rest: a new reading starts");
    chord(&mut c, SLASH);
    assert_eq!(label(&c), "");
    // Enter is not part of a reading, so it ends the rest.
    chord(&mut c, SLASH);
    assert_eq!(type_keys(&mut c, "al").commit, "α");
    enter(&mut c);
    assert_eq!(type_keys(&mut c, "p").preedit, "p");
}

// Keys handled when pressed, keys passed to the application, and a script with its own
// branches for held keys.
#[test]
fn modes_work_with_the_press_trigger_and_a_script() {
    let folder = Folder::new(", \"mode_options\": {\"auto_commit\": true}");
    folder.write(
        "keyevent.lua",
        r#"trigger = "press"
passthrough = {"Left", "Right", "Up", "Down", "Backspace", "Delete"}
function keyevent()
    if key == "Q" and modifiers.Shift and not mode_name then
        insert {text = "っ"}
    elseif modifiers.Space then
        default {script = "hiragana"}
    elseif modifiers.Escape then
        default {script = "katakana"}
    else
        default()
    end
end"#,
    );
    let mut c = folder.open_off();
    chord(&mut c, SEMICOLON);
    assert_eq!(label(&c), "greek_math");
    let typed = type_keys(&mut c, "Al");
    assert_eq!(typed.commit, "Α");
    assert_eq!(type_keys(&mut c, "pha").commit, "");
    assert!(!type_keys(&mut c, "a").consumed);

    let mut c = folder.open();
    chord(&mut c, QUOTE);
    assert_eq!(current(&c), "math");
    // Backspace is in `passthrough`, and its binding still comes first.
    assert_eq!(type_keys(&mut c, "su").preedit, "su");
    assert_eq!(tap(&mut c, config::BACKSPACE_KEY, 0).preedit, "s");
    tap(&mut c, config::BACKSPACE_KEY, 0);
    assert_eq!(type_keys(&mut c, "mathbbQ").commit, "ℚ");
    chord(&mut c, QUOTE);
    assert_eq!(current(&c), "");
    let (key, modifiers) = key_of('Q');
    assert_eq!(tap(&mut c, key, modifiers).preedit, "っ");
}

#[test]
fn keys_already_held_at_the_auto_commit_belong_to_the_rest() {
    let folder = Folder::new(", \"mode_options\": {\"auto_commit\": true}");
    let mut c = folder.open_off();
    chord(&mut c, SEMICOLON);
    let mut typed = tap(&mut c, b'A' as u32, 0);
    // Rolled over: `p` goes down before `l` comes up.
    typed.add(event(&mut c, KEY_DOWN, b'L' as u32, 0));
    typed.add(event(&mut c, KEY_DOWN, b'P' as u32, 0));
    typed.add(event(&mut c, KEY_UP, b'L' as u32, 0));
    assert_eq!(typed.commit, "α");
    let after = event(&mut c, KEY_UP, b'P' as u32, 0);
    assert_eq!((after.commit.as_str(), after.preedit.as_str()), ("", ""));
    assert!(c.keyboard.forward.is_empty(), "nothing is replayed");
    assert!(type_keys(&mut c, "ha").commit.is_empty());
}

#[test]
fn the_case_setting_narrows_the_candidates() {
    for (case, lower, upper) in [
        ("ignore", vec!["α", "Α"], vec!["α", "Α"]),
        ("upper", vec!["α", "Α"], vec!["Α"]),
        ("exact", vec!["α"], vec!["Α"]),
    ] {
        let folder = Folder::new(&format!(", \"mode_options\": {{\"case\": \"{case}\"}}"));
        for (reading, expected) in [("alpha", lower), ("Alpha", upper)] {
            let mut c = folder.open();
            chord(&mut c, SLASH);
            type_keys(&mut c, reading);
            space(&mut c);
            let listed: Vec<String> = c
                .table_view()
                .unwrap()
                .0
                .iter()
                .map(|(surface, _)| surface.clone())
                .collect();
            assert_eq!(listed, expected, "{case} {reading}");
        }
    }
}

#[test]
fn a_mode_can_have_its_own_options() {
    let folder = Folder::new(
        ", \"mode_options\": {\"auto_commit\": true, \"case\": \"ignore\"}, \
         \"modes\": {\"greek_math\": {\"auto_commit\": false, \"case\": \"exact\"}}",
    );
    let mut c = folder.open();
    chord(&mut c, SLASH);
    let typed = type_keys(&mut c, "al");
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("", "al"));
    assert_eq!(typed.candidates, ["α  alpha"]);
    // Entering another mode commits as `commit` does.
    assert_eq!(chord(&mut c, QUOTE).commit, "α");
    let typed = type_keys(&mut c, "SU");
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("", "SU"));
    assert_eq!(type_keys(&mut c, "M").commit, "∑");
}

// Example 2: a mode that stays on.
#[test]
fn a_mode_stays_until_it_is_left() {
    let folder = Folder::new("");
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    assert_eq!((label(&c).as_str(), current(&c).as_str()), ("math", "math"));
    assert_eq!(type_keys(&mut c, "sum").preedit, "∑");
    assert_eq!(enter(&mut c).commit, "∑");
    assert_eq!(type_keys(&mut c, "->").preedit, "→");
    assert_eq!(enter(&mut c).commit, "→");
    assert_eq!(type_keys(&mut c, "int").preedit, "∫");
    let typed = space(&mut c);
    assert_eq!((typed.preedit.as_str(), typed.selected), ("∫", 0));
    assert_eq!(typed.candidates, ["∫  int"]);
    assert_eq!(enter(&mut c).commit, "∫");
    assert_eq!(label(&c), "math");
    chord(&mut c, QUOTE);
    assert_eq!(label(&c), "");
    assert_eq!(type_keys(&mut c, "a").preedit, "あ");
}

#[test]
fn choosing_from_the_list() {
    let folder = Folder::new("");
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    let typed = type_keys(&mut c, "su");
    assert_eq!(typed.preedit, "su");
    assert_eq!(typed.candidates[..3], ["∑  sum", "⊂  subset", "⊆  subseteq"]);
    let typed = space(&mut c);
    assert_eq!((typed.preedit.as_str(), typed.selected), ("∑", 0));
    let typed = space(&mut c);
    assert_eq!((typed.preedit.as_str(), typed.selected), ("⊂", 1));
    let typed = tap(&mut c, config::UP_KEY, 0);
    assert_eq!(typed.preedit, "∑");
    // The list wraps around the candidates: the reading as typed is not one of them.
    let typed = tap(&mut c, config::UP_KEY, 0);
    assert_eq!((typed.preedit.as_str(), typed.selected), ("⊇", typed.candidates.len() - 1));
    assert!(!typed.candidates.contains(&"su".to_owned()));
    let typed = tap(&mut c, config::DOWN_KEY, 0);
    assert_eq!((typed.preedit.as_str(), typed.selected), ("∑", 0));
    // Cancel goes back to typing.
    let typed = tap(&mut c, config::ESCAPE_KEY, 0);
    assert_eq!(typed.preedit, "su");
    assert_eq!(typed.selected, 0);
    space(&mut c);
    space(&mut c);
    // The next character commits the choice.
    let typed = type_keys(&mut c, "i");
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("⊂", "i"));
    let typed = tap(&mut c, config::BACKSPACE_KEY, 0);
    assert_eq!(typed.preedit, "");
    assert!(typed.consumed);
    // A character no reading starts with goes in as it is.
    let typed = type_keys(&mut c, "7");
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("7", ""));
    assert_eq!(space(&mut c).commit, " ");
    // Escape clears the reading.
    type_keys(&mut c, "su");
    let typed = tap(&mut c, config::ESCAPE_KEY, 0);
    assert_eq!((typed.preedit.as_str(), typed.commit.as_str()), ("", ""));
}

// The shape of a real configuration: keys handled when pressed, the arrows passed to the
// application, and a script with its own branches for held keys.
const PRESS_SCRIPT: &str = r#"trigger = "press"
passthrough = {"Left", "Right", "Up", "Down", "Backspace", "Delete"}
function keyevent()
    if key == "Q" and modifiers.Shift then
        insert {text = "っ"}
    elseif modifiers.Space then
        default {script = "hiragana"}
    elseif modifiers.Escape then
        default {script = "katakana"}
    else
        default()
    end
end"#;

// The arrows are the application's, held keys included.
fn arrows_reach_the_application(c: &mut KakiumeContext) {
    for key in [config::UP_KEY, config::DOWN_KEY] {
        for kind in [KEY_DOWN, KEY_DOWN, KEY_DOWN, KEY_UP] {
            assert!(!event(c, kind, key, 0).consumed, "{key:x} {kind}");
        }
    }
    assert!(c.keyboard.forward.is_empty(), "nothing is replayed");
}

fn arrow(c: &mut KakiumeContext, key: u32) -> (String, usize) {
    let typed = tap(c, key, 0);
    assert!(typed.consumed);
    (typed.preedit, typed.selected)
}

fn at(preedit: &str, selected: usize) -> (String, usize) {
    (preedit.to_owned(), selected)
}

#[test]
fn the_arrows_choose_among_the_candidates_listed_while_typing() {
    let folder = Folder::new(", \"mode_options\": {\"auto_commit\": true, \"case\": \"upper\"}");
    folder.write("keyevent.lua", PRESS_SCRIPT);
    // From direct input, a one-commit mode.
    let mut c = folder.open_off();
    c.sensitive = true; // Nothing learned: the order stays the table's.
    arrows_reach_the_application(&mut c);
    chord(&mut c, SEMICOLON);
    arrows_reach_the_application(&mut c);
    let typed = type_keys(&mut c, "al");
    assert_eq!(typed.preedit, "al");
    assert_eq!(typed.candidates, ["α  alpha", "Α  Alpha"]);
    assert_eq!(typed.selected, 0);
    // The arrows move on from the highlighted first candidate.
    let typed = tap(&mut c, config::DOWN_KEY, 0);
    assert!(typed.consumed);
    assert_eq!((typed.preedit.as_str(), typed.selected), ("Α", 1));
    assert_eq!(typed.candidates, ["α  alpha", "Α  Alpha"]);
    assert!(c.keyboard.forward.is_empty(), "the key stays with the IME");
    // The ends wrap around as in the list.
    assert_eq!(arrow(&mut c, config::DOWN_KEY), at("α", 0));
    assert_eq!(arrow(&mut c, config::DOWN_KEY), at("Α", 1));
    assert_eq!(arrow(&mut c, config::UP_KEY), at("α", 0));
    assert_eq!(arrow(&mut c, config::UP_KEY), at("Α", 1));
    // Cancel goes back to typing, and Up from there takes the last candidate.
    assert_eq!(arrow(&mut c, config::ESCAPE_KEY), at("al", 0));
    assert_eq!(arrow(&mut c, config::UP_KEY), at("Α", 1));
    assert_eq!(enter(&mut c).commit, "Α");
    assert_eq!(label(&c), "");
    assert!(!indicator(&c));
    arrows_reach_the_application(&mut c);

    // An exact match is shown already: the arrows move on from it.
    chord(&mut c, SEMICOLON);
    let typed = type_keys(&mut c, "alpha");
    assert_eq!((typed.preedit.as_str(), typed.selected), ("α", 0));
    assert_eq!(typed.candidates, ["α  alpha", "Α  Alpha"]);
    assert_eq!(arrow(&mut c, config::DOWN_KEY), at("Α", 1));
    assert_eq!(arrow(&mut c, config::ESCAPE_KEY), at("α", 0));
    assert_eq!(arrow(&mut c, config::UP_KEY), at("Α", 1));
    assert_eq!(enter(&mut c).commit, "Α");

    // The next character takes the choice and ends a one-commit mode; it is not lost.
    chord(&mut c, SEMICOLON);
    type_keys(&mut c, "al");
    tap(&mut c, config::DOWN_KEY, 0);
    let typed = type_keys(&mut c, "x");
    assert!(typed.consumed);
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("Αx", ""));
    assert_eq!(label(&c), "");
    assert!(!indicator(&c));
    assert!(!type_keys(&mut c, "a").consumed, "direct input again");

    // The same with Japanese input on: the character is typed as without a mode.
    let mut c = folder.open();
    c.sensitive = true;
    for open in [config::DOWN_KEY, u32::from(b' ')] {
        chord(&mut c, SEMICOLON);
        type_keys(&mut c, "al");
        tap(&mut c, open, 0);
        let typed = type_keys(&mut c, "i");
        let chosen = if open == config::DOWN_KEY { "Α" } else { "α" };
        assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), (chosen, "い"));
        assert_eq!(label(&c), "");
        enter(&mut c);
    }
}

#[test]
fn holding_an_arrow_keeps_moving_through_the_candidates() {
    let folder = Folder::new("");
    for (script, press) in [(PRESS_SCRIPT, true), ("function keyevent() default() end", false)] {
        folder.write("keyevent.lua", script);
        let mut c = folder.open();
        chord(&mut c, QUOTE);
        type_keys(&mut c, "su");
        let held: Vec<String> = (0..4)
            .map(|_| {
                let out = event(&mut c, KEY_DOWN, config::DOWN_KEY, 0);
                assert!(out.consumed);
                out.preedit
            })
            .collect();
        // By release, the first move comes with the first repeat of the OS.
        let expected = if press {
            ["⊂", "⊆", "⊃", "⊇"]
        } else {
            ["su", "⊂", "⊆", "⊃"]
        };
        assert_eq!(held, expected, "press: {press}");
        let released = event(&mut c, KEY_UP, config::DOWN_KEY, 0);
        assert_eq!(released.preedit, expected[3], "press: {press}");
        assert!(c.keyboard.forward.is_empty());
        arrow(&mut c, config::UP_KEY);
        assert_eq!(c.preedit(), expected[2], "press: {press}");
        // Nothing typed: the held key belongs to the application again.
        tap(&mut c, config::ESCAPE_KEY, 0);
        tap(&mut c, config::ESCAPE_KEY, 0);
        assert_eq!(c.preedit(), "");
        arrows_reach_the_application(&mut c);
    }
}

#[test]
fn arrows_change_nothing_without_a_list() {
    let folder = Folder::new("");
    folder.write("keyevent.lua", PRESS_SCRIPT);
    let mut c = folder.open();
    // Normal conversion lists nothing while typing.
    assert_eq!(type_keys(&mut c, "a").preedit, "あ");
    arrows_reach_the_application(&mut c);
    assert_eq!(c.preedit(), "あ");
    enter(&mut c);
    // The only candidate is what is shown: there is no list.
    chord(&mut c, QUOTE);
    let typed = type_keys(&mut c, "sum");
    assert_eq!(typed.preedit, "∑");
    assert!(typed.candidates.is_empty());
    arrows_reach_the_application(&mut c);
    assert_eq!(c.preedit(), "∑");
}

#[test]
fn the_keys_of_the_list_choose_while_typing() {
    let folder = Folder::new("");
    let standard: String = include_str!("../../examples/bindings.tsv")
        .lines()
        .filter(|line| !line.starts_with("conversion\tUp\t") && !line.starts_with("conversion\tDown\t"))
        .map(|line| format!("{line}\n"))
        .collect();
    folder.write(
        "bindings.tsv",
        &format!(
            "{standard}{BINDINGS}conversion\tTab\tcandidate_next\n\
             conversion\tShift>Tab\tcandidate_prev\nconversion\tJ\tcandidate_next\n"
        ),
    );
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    type_keys(&mut c, "su");
    // Up and Down have no assignment here.
    arrows_reach_the_application(&mut c);
    assert_eq!(arrow(&mut c, config::TAB_KEY), at("⊂", 1));
    assert_eq!(arrow(&mut c, config::TAB_KEY), at("⊆", 2));
    let typed = tap(&mut c, config::TAB_KEY, config::SHIFT);
    assert_eq!((typed.preedit.as_str(), typed.selected), ("⊂", 1));
    tap(&mut c, config::ESCAPE_KEY, 0);
    let typed = tap(&mut c, config::TAB_KEY, config::SHIFT);
    assert_eq!(typed.preedit, "⊇", "the last candidate");
    tap(&mut c, config::ESCAPE_KEY, 0);
    // A key that types a character still types it.
    assert_eq!(type_keys(&mut c, "j").preedit, "suj");
}

// Stopped short of a reading, `commit` writes the candidate the list highlights: the first one.
#[test]
fn commit_completes_an_unfinished_reading() {
    for (case, reading, expected) in [
        ("exact", "Del", "Δ"),
        ("exact", "del", "δ"),
        ("upper", "Del", "Δ"),
        ("upper", "del", "δ"),
        // Both match: `delta` is above `Delta` in the table.
        ("ignore", "Del", "δ"),
    ] {
        let folder = Folder::new(&format!(", \"mode_options\": {{\"case\": \"{case}\"}}"));
        let mut c = folder.open();
        chord(&mut c, SLASH);
        let typed = type_keys(&mut c, reading);
        assert_eq!((typed.preedit.as_str(), typed.selected), (reading, 0), "{case}");
        assert!(typed.candidates[0].starts_with(expected), "{case} {:?}", typed.candidates);
        let typed = enter(&mut c);
        assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), (expected, ""), "{case} {reading}");
    }

    // Any key assigned to `commit` does the same.
    let folder = Folder::new("");
    folder.write(
        "bindings.tsv",
        &format!("{}{BINDINGS}input\tTab\tcommit\n", include_str!("../../examples/bindings.tsv")),
    );
    let mut c = folder.open();
    chord(&mut c, SEMICOLON);
    type_keys(&mut c, "Del");
    assert_eq!(tap(&mut c, config::TAB_KEY, 0).commit, "Δ");
    assert_eq!(label(&c), "", "a one-commit mode ends with it");
    assert!(folder.read("mode_learning.tsv").contains("\tgreek_math\tDelta\tΔ"));

    // Several candidates: the first of the list, which follows what was used.
    chord(&mut c, QUOTE);
    assert_eq!(type_keys(&mut c, "su").candidates[0], "∑  sum");
    assert_eq!(enter(&mut c).commit, "∑");
    for _ in 0..2 {
        type_keys(&mut c, "subset");
        assert_eq!(enter(&mut c).commit, "⊂");
    }
    let typed = type_keys(&mut c, "su");
    assert_eq!((typed.candidates[0].as_str(), typed.selected), ("⊂  subset", 0));
    assert_eq!(enter(&mut c).commit, "⊂");
}

// Windows: a host that takes Enter itself writes what was shown, not what `commit` would.
#[test]
fn a_reading_the_host_wrote_itself_is_not_learned_as_a_candidate() {
    let folder = Folder::new("");
    let mut c = folder.open();
    chord(&mut c, SLASH);
    type_keys(&mut c, "Del");
    unsafe { kakiume_learn_external_commit(&mut c) };
    assert!(!folder.read("mode_learning.tsv").contains('Δ'));
    let mut c = folder.open();
    chord(&mut c, SLASH);
    type_keys(&mut c, "Delta");
    unsafe { kakiume_learn_external_commit(&mut c) };
    assert!(folder.read("mode_learning.tsv").contains("\tgreek_math\tDelta\tΔ"));
}

#[test]
fn leaving_a_mode() {
    let folder = Folder::new("");
    let mut c = folder.open();
    // Not in a mode: mode_off does nothing.
    let typed = chord(&mut c, PERIOD);
    assert_eq!((typed.commit.as_str(), label(&c).as_str()), ("", ""));
    // Entering commits what was typed.
    type_keys(&mut c, "a");
    assert_eq!(chord(&mut c, QUOTE).commit, "あ");
    type_keys(&mut c, "sum");
    let typed = chord(&mut c, PERIOD);
    assert_eq!((typed.commit.as_str(), label(&c).as_str()), ("∑", ""));
    // Another mode replaces this one, committing.
    chord(&mut c, QUOTE);
    type_keys(&mut c, "sum");
    assert_eq!(chord(&mut c, SLASH).commit, "∑");
    assert_eq!(label(&c), "greek_math");
    // ime_off discards and ends the mode.
    type_keys(&mut c, "alpha");
    let typed = tap(&mut c, config::MUHENKAN_KEY, 0);
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("", ""));
    assert_eq!(label(&c), "");
    assert!(!indicator(&c));
    // A one-commit mode with nothing typed ends with delete_all.
    let mut c = folder.open();
    chord(&mut c, SEMICOLON);
    let typed = tap(&mut c, config::ESCAPE_KEY, 0);
    assert!(typed.consumed);
    assert_eq!(label(&c), "");
    // Pressing the same key again leaves.
    chord(&mut c, SEMICOLON);
    chord(&mut c, SEMICOLON);
    assert_eq!(label(&c), "");
}

#[test]
fn a_missing_table_leaves_input_as_it_was() {
    let folder = Folder::new("");
    fs::remove_file(folder.0.join(MODE_TABLE_DIR).join("greek_math.tsv")).unwrap();
    let mut c = folder.open();
    type_keys(&mut c, "a");
    let typed = chord(&mut c, SLASH);
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("", "あ"));
    assert_eq!(label(&c), "モード「greek_math」の辞書がありません");
    assert_eq!(current(&c), "");
    assert_eq!(type_keys(&mut c, "i").preedit, "あい");
    assert_eq!(label(&c), "");
}

#[test]
fn edits_apply_when_the_mode_is_entered_again() {
    let folder = Folder::new("");
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    assert_eq!(type_keys(&mut c, "sx").preedit, "sx");
    chord(&mut c, QUOTE);
    folder.write("special-characters/math.tsv", "zz\tℤ\n");
    folder.settings(", \"mode_options\": {\"auto_commit\": true}");
    chord(&mut c, QUOTE);
    assert_eq!(type_keys(&mut c, "z").commit, "ℤ");
}

#[test]
fn the_most_used_candidate_comes_first() {
    let folder = Folder::new("");
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    let mut other = folder.open();
    type_keys(&mut c, "su");
    space(&mut c);
    space(&mut c);
    assert_eq!(enter(&mut c).commit, "⊂");
    assert_eq!(type_keys(&mut c, "su").candidates[0], "⊂  subset");
    tap(&mut c, config::ESCAPE_KEY, 0);
    // Another process (here another context) sees it when it enters the mode.
    chord(&mut other, QUOTE);
    assert_eq!(type_keys(&mut other, "su").candidates[0], "⊂  subset");
    // An exact match still comes before a longer, more used reading.
    let log = folder.read("mode_learning.tsv");
    assert_eq!(log.lines().count(), 2, "{log}");
    assert!(log.lines().nth(1).unwrap().contains("\tmath\tsubset\t⊂"), "{log}");
    assert!(!folder.read("learning.tsv").contains('⊂'));
    // Nothing is recorded from a password field.
    c.sensitive = true;
    type_keys(&mut c, "sum");
    enter(&mut c);
    assert_eq!(folder.read("mode_learning.tsv").lines().count(), 2);
}

#[test]
fn keyevent_lua_sees_and_enters_modes() {
    let folder = Folder::new("");
    folder.write(
        "keyevent.lua",
        "function keyevent()
           if key == 'Q' then insert {text = tostring(mode_name)}
           elseif key == 'Z' then command('mode:math')
           elseif modifiers.Space then default {mode = 'greek_math'}
           else default() end
         end",
    );
    let mut c = folder.open();
    assert_eq!(type_keys(&mut c, "q").preedit, "nil");
    assert_eq!(type_keys(&mut c, "z").commit, "nil");
    assert_eq!(label(&c), "math");
    assert_eq!(type_keys(&mut c, "q").commit, "math");
    type_keys(&mut c, "z");
    assert_eq!(label(&c), "");
    // Held Space: the keys are typed in greek_math until a key without it.
    event(&mut c, KEY_DOWN, u32::from(b' '), 0);
    let typed = type_keys(&mut c, "alpha");
    assert_eq!(typed.preedit, "α");
    assert_eq!(label(&c), "greek_math");
    assert_eq!(current(&c), "");
    let released = event(&mut c, KEY_UP, u32::from(b' '), 0);
    assert_eq!(released.commit, "");
    let typed = type_keys(&mut c, "a");
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("α", "あ"));
    assert_eq!(label(&c), "");
}

// `math` became part of `greek_math`: without a math table of the user's own, what names it means greek_math.
#[test]
fn math_is_an_old_name_of_greek_math() {
    let folder = Folder::new(", \"modes\": {\"math\": {\"auto_commit\": true}}");
    fs::remove_file(folder.0.join(MODE_TABLE_DIR).join("math.tsv")).unwrap();
    // Committed in math before the update.
    folder.write("mode_learning.tsv", "# kakiume-mode-learning 1\na-1\tmath\tsubset\t⊂\n");
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    assert_eq!((label(&c).as_str(), current(&c).as_str()), ("greek_math", "greek_math"));
    // What was learned in math, and the options given to it.
    assert_eq!(type_keys(&mut c, "su").candidates[0], "⊂  subset");
    tap(&mut c, config::ESCAPE_KEY, 0);
    assert_eq!(type_keys(&mut c, "al").commit, "α");
    assert!(folder.read("mode_learning.tsv").contains("\tgreek_math\talpha\tα"));
    // The keys of both names are keys of one mode.
    chord(&mut c, QUOTE);
    assert_eq!(label(&c), "");
    chord(&mut c, SLASH);
    chord(&mut c, QUOTE);
    assert_eq!(label(&c), "");

    // With a held key, the reading goes on in the same mode.
    folder.write(
        "keyevent.lua",
        "function keyevent() if modifiers.Space then default {mode = 'math'} else default() end end",
    );
    let mut c = folder.open();
    event(&mut c, KEY_DOWN, u32::from(b' '), 0);
    let typed = type_keys(&mut c, "su");
    assert_eq!((typed.commit.as_str(), typed.preedit.as_str()), ("", "su"));
    assert_eq!(label(&c), "greek_math");
}

#[test]
fn a_context_hands_its_mode_to_another() {
    let folder = Folder::new("");
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    let name = CString::new(current(&c)).unwrap();
    let mut next = folder.open_off();
    assert_eq!(unsafe { kakiume_set_mode(&mut next, name.as_ptr()) }, 1);
    assert_eq!(label(&next), "math");
    assert!(!indicator(&next), "off stays off");
    assert_eq!(type_keys(&mut next, "sum").preedit, "∑");
    enter(&mut next);
    assert_eq!(unsafe { kakiume_set_mode(&mut next, c"".as_ptr()) }, 1);
    assert_eq!(label(&next), "");
    // A one-commit mode is not handed over and ends when the field is left.
    let mut c = folder.open();
    chord(&mut c, SEMICOLON);
    assert_eq!(current(&c), "");
    unsafe { kakiume_suspend(&mut c) };
    assert_eq!(label(&c), "");
}

#[test]
fn a_dictionary_of_kana_readings_converts_with_that_dictionary_alone() {
    let folder = Folder::new(", \"modes\": {\"medical\": {\"files\": [\"medical.tsv\"]}}");
    folder.write(
        "medical.tsv",
        "しんきんこうそく\t心筋梗塞\nしんきんこうそく\t心筋硬塞\n",
    );
    let mut c = folder.open();
    chord(&mut c, COMMA);
    assert_eq!(label(&c), "medical");
    let typed = type_keys(&mut c, "sinkinkousoku");
    assert_eq!(typed.preedit.chars().count(), 8, "kana until converted: {}", typed.preedit);
    settle_conversion(&mut c);
    assert_eq!(c.preedit(), "心筋梗塞");
    // No list is shown while typing, so the arrows are the application's.
    arrows_reach_the_application(&mut c);
    space(&mut c);
    settle_conversion(&mut c);
    assert_eq!(c.preedit(), "心筋梗塞");
    let typed = space(&mut c);
    assert_eq!(typed.preedit, "心筋硬塞");
    assert_eq!(enter(&mut c).commit, "心筋硬塞");
    assert_eq!(label(&c), "medical");
    // The choice comes first from now on, and normal learning is untouched.
    type_keys(&mut c, "sinkinkousoku");
    settle_conversion(&mut c);
    assert_eq!(c.preedit(), "心筋硬塞");
    assert_eq!(enter(&mut c).commit, "心筋硬塞");
    assert!(!folder.read("learning.tsv").contains("心筋"));
    assert!(folder
        .read("mode_learning.tsv")
        .contains("\tmedical\tしんきんこうそく\t心筋硬塞"));
    chord(&mut c, COMMA);
    assert_eq!(label(&c), "");
}

#[test]
fn a_table_mode_lists_the_reading_only_when_the_table_writes_it() {
    let folder = Folder::new("");
    folder.write("special-characters/math.tsv", "sin\t∿\nsin\tsin\nsum\t∑\n");
    let mut c = folder.open();
    chord(&mut c, QUOTE);
    // Written in the table: a candidate like any other, and learned when chosen.
    type_keys(&mut c, "sin");
    assert_eq!(space(&mut c).candidates, ["∿  sin", "sin  sin"]);
    assert_eq!(space(&mut c).preedit, "sin");
    assert_eq!(enter(&mut c).commit, "sin");
    assert!(folder.read("mode_learning.tsv").contains("\tmath\tsin\tsin"));
    // No candidate: what was typed stays, and Space and the arrows change nothing.
    type_keys(&mut c, "sx");
    let typed = space(&mut c);
    assert!(typed.consumed);
    assert_eq!((typed.preedit.as_str(), typed.commit.as_str()), ("sx", ""));
    assert!(typed.candidates.is_empty());
    for key in [config::UP_KEY, config::DOWN_KEY] {
        assert_eq!(tap(&mut c, key, 0).commit, "");
        assert_eq!(c.preedit(), "sx");
    }
    assert_eq!(enter(&mut c).commit, "sx");
    type_keys(&mut c, "sx");
    assert_eq!(tap(&mut c, config::BACKSPACE_KEY, 0).preedit, "s");
    type_keys(&mut c, "x");
    assert_eq!(tap(&mut c, config::ESCAPE_KEY, 0).preedit, "");
    // What was typed through is not learned: the header and the one choice.
    assert_eq!(folder.read("mode_learning.tsv").lines().count(), 2);
}

#[test]
fn a_dictionary_mode_lists_the_reading_only_when_its_dictionary_writes_it() {
    let folder = Folder::new(", \"modes\": {\"medical\": {\"files\": [\"medical.tsv\"]}}");
    folder.write(
        "medical.tsv",
        "しんきんこうそく\t心筋梗塞\nかんじゃ\t患者\nかんじゃ\tかんじゃ\n",
    );
    // Committed as typed before the word was in the dictionary.
    folder.write(
        "mode_learning.tsv",
        "# kakiume-mode-learning 1\na-1\tmedical\tしんきんこうそく\tしんきんこうそく\n",
    );
    let mut c = folder.open();
    chord(&mut c, COMMA);
    type_keys(&mut c, "sinkinkousoku");
    settle_conversion(&mut c);
    assert_eq!(c.preedit(), "心筋梗塞");
    space(&mut c);
    settle_conversion(&mut c);
    assert_eq!(c.candidates(), ["心筋梗塞"]);
    // Asked for, the reading is still there.
    assert_eq!(tap(&mut c, config::F1_KEY + 5, 0).preedit, "しんきんこうそく");
    assert_eq!(enter(&mut c).commit, "しんきんこうそく");

    // Written in the dictionary.
    type_keys(&mut c, "kanja");
    settle_conversion(&mut c);
    space(&mut c);
    settle_conversion(&mut c);
    let mut listed = c.candidates().to_vec();
    listed.sort();
    assert_eq!(listed, ["かんじゃ", "患者"]);
    enter(&mut c);

    // Nothing in the dictionary: what was typed stays, as the only candidate.
    type_keys(&mut c, "a");
    settle_conversion(&mut c);
    assert_eq!(c.preedit(), "あ");
    space(&mut c);
    settle_conversion(&mut c);
    assert_eq!(c.candidates(), ["あ"]);
    assert_eq!(space(&mut c).preedit, "あ");
    tap(&mut c, config::ESCAPE_KEY, 0);
    assert_eq!(c.preedit(), "あ");
    assert_eq!(enter(&mut c).commit, "あ");
}

// Splitting the text another way must not bring a part of it back as typed.
#[test]
fn a_dictionary_mode_does_not_offer_a_split_that_starts_as_typed() {
    let folder = Folder::new(", \"modes\": {\"medical\": {\"files\": [\"medical.tsv\"]}}");
    folder.write("medical.tsv", "かな\t0\t0\t5000\t甲名\nない\t0\t0\t6000\t無い\n");
    let mut c = folder.open();
    chord(&mut c, COMMA);
    type_keys(&mut c, "kanai");
    settle_conversion(&mut c);
    assert_eq!(c.preedit(), "甲名い");
    space(&mut c);
    settle_conversion(&mut c);
    assert_eq!(c.candidates(), ["甲名"]);
    assert_eq!(enter(&mut c).commit, "甲名い");
}
