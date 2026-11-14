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
    userdict::write(&path, &entries).unwrap();
    assert_eq!(userdict::read(&path).unwrap(), (entries.clone(), 0));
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
    let store = Store::new(path.clone());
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
fn sessions_convert_with_registered_words_and_the_tool_finds_the_files() {
    let dir = temp_dir("session");
    std::fs::write(
        dir.join("romaji.lua"),
        config::test_romaji("return {romaji={}}"),
    )
    .unwrap();
    std::fs::write(
        dir.join("settings.lua"),
        "return {romaji='romaji.lua', user_dictionary={path='words.tsv'}, learning={enabled=false}, conversion={backend='dictionary'}}",
    )
    .unwrap();
    let files = crate::personal_files(&dir.join("settings.lua")).unwrap();
    assert_eq!(files.user_dictionary, Some(dir.join("words.tsv")));
    assert_eq!(files.learning, None);
    let mut settings = config::load(&dir.join("settings.lua"), false).unwrap();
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
        "user_dictionary=true",
        "user_dictionary={enabled=1}",
        "user_dictionary={file='x'}",
    ] {
        std::fs::write(
            dir.join("settings.lua"),
            format!("return {{romaji='romaji.lua', {invalid}}}"),
        )
        .unwrap();
        assert!(
            config::load(&dir.join("settings.lua"), false).is_err(),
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
