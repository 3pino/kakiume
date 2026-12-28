//! User dictionary: the file, part-of-speech context IDs, and ranking.
use super::*;
use crate::dictionary::Word;
use crate::search::{self, Lexicon};
use crate::userdict::{self, Entry, Pos, Store};

fn dictionary() -> Dictionary {
    let mut dict = Dictionary::default();
    dict.left_count = 3;
    // ID 2 (the user noun) connects badly to ID 1 words on the right.
    dict.matrix = vec![0, 0, 0, 0, 0, 0, 0, 900, 0];
    dict.pos[0] = Some((2, 2));
    for (reading, surface, cost) in [
        ("かきうめ", "柿梅", 5000),
        ("やま", "山", 3000),
        ("の", "の", 0),
    ] {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.entry(reading.into()).or_default().push(Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost,
        });
    }
    dict
}
fn entry(reading: &str, surface: &str, pos: Pos) -> Entry {
    Entry {
        reading: reading.into(),
        surface: surface.into(),
        pos,
        comment: String::new(),
    }
}
fn ranked(store: &Store, dict: &Dictionary, reading: &str) -> Vec<String> {
    let words = store.words();
    search::candidates(
        Lexicon {
            dict,
            learned: None,
            user: Some(&words),
            before: None,
        },
        reading,
        9,
    )
}
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kakiume-userdict-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn file_round_trip_and_damaged_lines() {
    let dir = temp_dir("file");
    let path = dir.join("user_dictionary.tsv");
    assert_eq!(userdict::read(&path).unwrap(), (Vec::new(), 0));
    let entries = vec![
        Entry {
            comment: "back\\slash".into(),
            ..entry("かきうめ", "書埋", Pos::ProperNoun)
        },
        entry("よろ", "よろしくお願いします", Pos::Abbreviation),
    ];
    assert!(!userdict::is_complete(&path));
    userdict::write(&path, &entries).unwrap();
    assert_eq!(userdict::read(&path).unwrap(), (entries.clone(), 0));
    // what Pinohub Sync sends, and what says that a word which is not in it was removed
    assert!(userdict::is_complete(&path));
    let written = std::fs::read(&path).unwrap();
    for broken in [&b""[..], b"\0\0\0\0", b"# kakiume-user-dic"] {
        std::fs::write(&path, broken).unwrap();
        assert!(!userdict::is_complete(&path), "{broken:?}");
    }
    std::fs::write(&path, written).unwrap();
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("broken line\nあ\tア\t動詞\n\n");
    std::fs::write(&path, text).unwrap();
    assert_eq!(userdict::read(&path).unwrap(), (entries, 2));
    for (bad, reading, surface) in [
        ("empty reading", "", "a"),
        ("space", "か き", "a"),
        ("empty surface", "かき", ""),
        ("newline", "かき", "a\nb"),
    ] {
        assert!(
            entry(reading, surface, Pos::Noun).problem().is_some(),
            "{bad}"
        );
        assert!(userdict::write(&path, &[entry(reading, surface, Pos::Noun)]).is_err());
    }
    assert!(entry("w", "笑", Pos::Noun).problem().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn registered_words_rank_first_with_their_part_of_speech() {
    let dir = temp_dir("rank");
    let path = dir.join("user_dictionary.tsv");
    let dict = dictionary();
    let store = Store::new(path.clone(), userdict::DEFAULT_GUARD_MARGIN);
    store.refresh(Some(&dict)).unwrap();
    assert_eq!(ranked(&store, &dict, "かきうめ")[0], "柿梅");
    userdict::write(
        &path,
        &[
            entry("かきうめ", "書埋", Pos::Noun),
            entry("やま", "ヤマ", Pos::Noun),
        ],
    )
    .unwrap();
    // A new session sees the change.
    store.refresh(Some(&dict)).unwrap();
    assert_eq!(ranked(&store, &dict, "かきうめ")[0], "書埋");
    assert_eq!(ranked(&store, &dict, "やま")[0], "ヤマ");
    // The noun's context IDs take part in connections: ID 2 before ID 1
    // costs 900, more than its 500 lead, so 山の stays.
    assert_eq!(ranked(&store, &dict, "やまの")[0], "山の");
    // Removing the word removes it.
    userdict::write(&path, &[entry("やま", "ヤマ", Pos::Noun)]).unwrap();
    store.refresh(Some(&dict)).unwrap();
    assert_eq!(ranked(&store, &dict, "かきうめ")[0], "柿梅");
    // A part of speech the dictionary lacks is reported, the rest still work.
    userdict::write(
        &path,
        &[
            entry("やま", "ヤマ", Pos::Noun),
            entry("かきうめ", "書埋", Pos::PlaceName),
        ],
    )
    .unwrap();
    assert!(store.refresh(Some(&dict)).unwrap_err().contains("add-pos"));
    assert_eq!(ranked(&store, &dict, "やま")[0], "ヤマ");
    assert_eq!(ranked(&store, &dict, "かきうめ")[0], "柿梅");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_sahen_noun_uses_its_own_ids_or_the_plain_noun_when_the_table_lacks_them() {
    let dir = temp_dir("sahen");
    let path = dir.join("user_dictionary.tsv");
    let mut dict = dictionary();
    let store = Store::new(path.clone(), userdict::DEFAULT_GUARD_MARGIN);
    let words = [entry("かきうめ", "書埋", Pos::SahenNoun)];
    userdict::write(&path, &words).unwrap();
    assert_eq!(userdict::read(&path).unwrap().0, words);
    assert!(std::fs::read_to_string(&path).unwrap().contains("名詞サ変"));
    // An older table has no 名詞サ変: the word works as a plain noun, silently.
    store.refresh(Some(&dict)).unwrap();
    assert_eq!(ranked(&store, &dict, "かきうめ")[0], "書埋");
    // With ids of its own in the table, those are used instead.
    dict.pos[4] = Some((1, 1));
    store.refresh(Some(&dict)).unwrap();
    assert_eq!(ranked(&store, &dict, "かきうめ")[0], "書埋");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sessions_convert_with_registered_words_and_the_tool_finds_the_files() {
    let dir = temp_dir("session");
    std::fs::write(dir.join("romaji.tsv"), config::test_romaji_tsv("")).unwrap();
    std::fs::write(
        dir.join("settings.jsonc"),
        "{\"romaji\": \"romaji.tsv\", \"user_dictionary\": {\"path\": \"words.tsv\"}, \"learning\": {\"enabled\": false}, \"conversion\": {\"backend\": \"dictionary\"}}",
    )
    .unwrap();
    let files = crate::personal_files(&dir.join("settings.jsonc")).unwrap();
    assert_eq!(files.user_dictionary, Some(dir.join("words.tsv")));
    assert_eq!(files.learning, None);
    let mut settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
    settings.dictionary = Some(dictionary());
    let settings = Arc::new(settings);
    let convert = |settings: &Arc<config::Settings>| {
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        for ch in "kakiume".chars() {
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        let mut commit = String::new();
        ctx.execute_command(Command::Convert, &mut commit);
        settle_conversion(&mut ctx);
        ctx.preedit()
    };
    assert_eq!(convert(&settings), "柿梅");
    userdict::write(
        &dir.join("words.tsv"),
        &[entry("かきうめ", "書埋", Pos::Noun)],
    )
    .unwrap();
    assert_eq!(convert(&settings), "書埋");
    for invalid in [
        "\"user_dictionary\": true",
        "\"user_dictionary\": {\"enabled\": 1}",
        "\"user_dictionary\": {\"file\": \"x\"}",
    ] {
        std::fs::write(
            dir.join("settings.jsonc"),
            format!("{{\"romaji\": \"romaji.tsv\", {invalid}}}"),
        )
        .unwrap();
        assert!(
            config::load(&dir.join("settings.jsonc"), false).is_err(),
            "{invalid}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_tray_switch_commits_and_reports_the_state() {
    let mut ctx = KakiumeContext::default();
    let enabled = |ctx: &KakiumeContext| unsafe { kakiume_ime_enabled(ctx) };
    assert_eq!(enabled(&ctx), 1);
    for ch in "ka".chars() {
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
    }
    assert_eq!(ctx.preedit(), "か");
    let off = ctx.set_ime_enabled(false);
    assert_eq!((off.commit.as_str(), off.preedit.as_str()), ("か", ""));
    assert_eq!(enabled(&ctx), 0);
    let on = ctx.set_ime_enabled(true);
    assert_eq!((on.commit.as_str(), on.preedit.as_str()), ("", ""));
    assert_eq!(enabled(&ctx), 1);
}

fn dictionary_with_electron() -> Dictionary {
    let mut dict = dictionary();
    for (reading, surface, cost) in [("でんし", "電子", 3000), ("きゅういん", "吸引", 3000)]
    {
        dict.max_reading = dict.max_reading.max(reading.len());
        dict.words.entry(reading.into()).or_default().push(Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost,
        });
    }
    dict
}
fn ranked_after(
    store: &Store,
    dict: &Dictionary,
    before: (&str, &str),
    reading: &str,
) -> Vec<String> {
    let words = store.words();
    search::candidates(
        Lexicon {
            dict,
            learned: None,
            user: Some(&words),
            before: Some(before),
        },
        reading,
        9,
    )
}

#[test]
fn a_registered_word_ranks_its_second_part_first_after_its_first_part() {
    let dir = temp_dir("split");
    let path = dir.join("user_dictionary.tsv");
    let dict = dictionary_with_electron();
    let store = Store::new(path.clone(), userdict::DEFAULT_GUARD_MARGIN);
    // Split by the dictionary: でんし → 電子 leaves きゅういん → 求引.
    // Marks the user wrote win and give the same result.
    for (reading, surface) in [
        ("でんしきゅういん", "電子求引"),
        ("でんし|きゅういん", "電子|求引"),
    ] {
        userdict::write(&path, &[entry(reading, surface, Pos::Noun)]).unwrap();
        store.refresh(Some(&dict)).unwrap();
        // The whole word still converts as one.
        assert_eq!(ranked(&store, &dict, "でんしきゅういん")[0], "電子求引");
        // Alone, the second part is not registered: the ordinary word stays first.
        assert_eq!(ranked(&store, &dict, "きゅういん")[0], "吸引");
        let after = ranked_after(&store, &dict, ("でんし", "電子"), "きゅういん");
        assert_eq!(after[0], "求引", "{reading}");
        assert!(after.contains(&"吸引".to_owned()));
        // After any other clause nothing changes.
        let other = ranked_after(&store, &dict, ("やま", "山"), "きゅういん");
        assert_eq!(other[0], "吸引");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn split_marks_must_match_in_reading_and_surface() {
    let path = temp_dir("marks").join("user_dictionary.tsv");
    for (reading, surface) in [
        ("でんし|きゅういん", "電子求引"),
        ("でんしきゅういん", "電子|求引"),
        ("|でんし", "|電子"),
        ("でんし|", "電子|"),
    ] {
        assert!(
            userdict::write(&path, &[entry(reading, surface, Pos::Noun)]).is_err(),
            "{reading} {surface}"
        );
    }
    userdict::write(&path, &[entry("でんし|きゅういん", "電子|求引", Pos::Noun)]).unwrap();
    assert_eq!(
        userdict::read(&path).unwrap().0[0].plain_surface(),
        "電子求引"
    );
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn resizing_a_clause_searches_the_next_one_after_it() {
    let dir = temp_dir("resize");
    std::fs::copy("../examples/romaji.tsv", dir.join("romaji.tsv")).unwrap();
    std::fs::write(
        dir.join("settings.jsonc"),
        "{\"romaji\": \"romaji.tsv\", \"user_dictionary\": {\"path\": \"words.tsv\"}, \"learning\": {\"enabled\": false}, \"conversion\": {\"backend\": \"dictionary\"}}",
    )
    .unwrap();
    userdict::write(
        &dir.join("words.tsv"),
        &[entry("でんしきゅういん", "電子求引", Pos::Noun)],
    )
    .unwrap();
    let mut settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
    settings.dictionary = Some(dictionary_with_electron());
    let mut ctx = KakiumeContext::with_settings(Arc::new(settings));
    for ch in "denshikyuuinn".chars() {
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
    }
    let mut commit = String::new();
    ctx.execute_command(Command::Convert, &mut commit);
    settle_conversion(&mut ctx);
    assert_eq!(ctx.conversion_text(), "電子求引");
    // Shrink the first clause to でんし: the clause after it follows 電子.
    for _ in 0..5 {
        ctx.execute_command(Command::SegmentShorter, &mut commit);
        settle_conversion(&mut ctx);
    }
    assert_eq!(ctx.segments.len(), 2);
    assert_eq!(ctx.segments[0].candidates[0], "電子");
    assert_eq!(ctx.segments[1].candidates[0], "求引");
    assert!(ctx.segments[1].candidates.contains(&"吸引".to_owned()));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The model prefers the dictionary word 柿梅 over a draft starting with 書埋.
struct PrefersDictionary(f32);
impl crate::neural::Evaluator for PrefersDictionary {
    fn evaluate(
        &mut self,
        _: &str,
        _: &str,
        _: &str,
        text: &str,
    ) -> Result<crate::neural::Evaluation, String> {
        Ok(crate::neural::Evaluation {
            disagreements: text
                .starts_with("書埋")
                .then(|| crate::neural::Disagreement {
                    span: 0.."書埋".len(),
                    margin: self.0,
                    prefix: "柿梅".as_bytes().to_vec(),
                })
                .into_iter()
                .collect(),
        })
    }
}

#[test]
fn zenz_replaces_a_registered_word_only_beyond_the_threshold() {
    let dir = temp_dir("guard");
    std::fs::write(dir.join("romaji.tsv"), config::test_romaji_tsv("")).unwrap();
    userdict::write(
        &dir.join("words.tsv"),
        &[entry("かきうめ", "書埋", Pos::Noun)],
    )
    .unwrap();
    // (settings, the model's margin, expected text)
    for (options, margin, expected) in [
        ("", 3.0, "書埋"),
        ("", 8.0, "書埋"),
        ("", 12.0, "柿梅"),
        (", \"zenz_margin\": 20", 12.0, "書埋"),
        (", \"zenz_margin\": 2", 3.0, "柿梅"),
    ] {
        std::fs::write(
            dir.join("settings.jsonc"),
            format!("{{\"romaji\": \"romaji.tsv\", \"user_dictionary\": {{\"path\": \"words.tsv\"{options}}}, \"learning\": {{\"enabled\": false}}, \"conversion\": {{\"backend\": \"zenz\", \"margin\": 1.0}}}}"),
        )
        .unwrap();
        let mut settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
        settings.dictionary = Some(dictionary());
        let settings = Arc::new(settings);
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        ctx.neural = crate::neural::Client::with_evaluator(
            settings.clone(),
            Box::new(PrefersDictionary(margin)),
        );
        for ch in "kakiume".chars() {
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        // Live preview, then the explicit conversion.
        settle_conversion(&mut ctx);
        assert_eq!(ctx.preedit(), expected, "live, {options} margin {margin}");
        let mut commit = String::new();
        ctx.execute_command(Command::Convert, &mut commit);
        settle_conversion(&mut ctx);
        assert_eq!(
            ctx.preedit(),
            expected,
            "converted, {options} margin {margin}"
        );
    }
    std::fs::write(
        dir.join("settings.jsonc"),
        "{\"romaji\": \"romaji.tsv\", \"user_dictionary\": {\"zenz_margin\": 101}}",
    )
    .unwrap();
    assert!(config::load(&dir.join("settings.jsonc"), false).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn marked_parts_are_candidates_of_their_own_after_the_dictionary_word() {
    let dir = temp_dir("parts");
    let path = dir.join("user_dictionary.tsv");
    let dict = dictionary_with_electron();
    userdict::write(
        &path,
        &[entry("でんし|きゅういん|せい", "電子|求引|性", Pos::Noun)],
    )
    .unwrap();
    let store = Store::new(path, userdict::DEFAULT_GUARD_MARGIN);
    store.refresh(Some(&dict)).unwrap();
    // The part the dictionary lacks is offered, behind its dictionary word.
    let candidates = ranked(&store, &dict, "きゅういん");
    assert_eq!(&candidates[..2], ["吸引", "求引"]);
    // A part the dictionary knows is not duplicated; one it has no word for leads.
    assert_eq!(ranked(&store, &dict, "でんし")[0], "電子");
    assert_eq!(ranked(&store, &dict, "せい")[0], "性");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_registered_symbol_word_replaces_a_run_of_symbols() {
    let dir = temp_dir("symbols");
    std::fs::write(dir.join("romaji.tsv"), config::test_romaji_tsv("")).unwrap();
    std::fs::write(
        dir.join("settings.jsonc"),
        "{\"romaji\": \"romaji.tsv\", \"user_dictionary\": {\"path\": \"words.tsv\"}, \"learning\": {\"enabled\": false}, \"conversion\": {\"backend\": \"dictionary\"}}",
    )
    .unwrap();
    userdict::write(
        &dir.join("words.tsv"),
        &[entry("！？", "⁉", Pos::Noun), entry("！！", "‼", Pos::Noun)],
    )
    .unwrap();
    let mut settings = config::load(&dir.join("settings.jsonc"), false).unwrap();
    settings.dictionary = Some(dictionary());
    let settings = Arc::new(settings);
    let convert = |keys: &str| {
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        for ch in keys.chars() {
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        let mut commit = String::new();
        ctx.execute_command(Command::Convert, &mut commit);
        settle_conversion(&mut ctx);
        (ctx.preedit(), ctx.candidates().to_vec())
    };
    let (shown, candidates) = convert("!?");
    assert_eq!(shown, "⁉", "{candidates:?}");
    let (shown, _) = convert("!!");
    assert_eq!(shown, "‼");
    // Words around the symbols are converted as before.
    let (shown, _) = convert("kakiume!?");
    assert!(shown.ends_with('⁉'), "{shown}");
    std::fs::remove_dir_all(dir).unwrap();
}
