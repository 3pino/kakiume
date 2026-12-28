//! Kanji typed without a reading: the reading found for them, what stays, and
//! what is learned.
use super::*;
use crate::dictionary::Word;
use crate::learning::{Store, ACCEPTED_BONUS, MANUAL_BONUS};
use crate::segmenter::Segmenter;

// Noun (1) and particle (2) words; a particle shares a clause with what is before it.
fn dictionary() -> Dictionary {
    let mut dict = Dictionary::default();
    dict.left_count = 4;
    dict.matrix = vec![0; 16];
    dict.pos[0] = Some((1, 1));
    dict.segmenter = Some(
        Segmenter::compile_mozc_rules(
            "0 BOS/EOS,*,*,*,*,*,*\n1 名詞,一般,*,*,*,*,*\n2 助詞,格助詞,*,*,*,*,*\n",
            "特殊,郵便番号\n",
            "* ^(助詞|助動詞) false\n",
            "SUFFIX 名詞,一般, 0\n",
        )
        .unwrap(),
    );
    let nouns = [
        ("そっこう", "速攻", 100),
        ("そっこう", "速効", 150),
        ("そく", "速", 400),
        ("はや", "速", 500),
        ("はやく", "速く", 100),
        ("はやく", "早く", 80),
        ("こう", "光", 60),
        ("こう", "こう", 90),
        ("こう", "攻", 200),
        ("こう", "行", 70),
        ("いく", "行く", 100),
        ("く", "区", 50),
        ("せん", "線", 60),
        ("せん", "先", 80),
        ("せい", "生", 80),
        ("せんせい", "先生", 60),
        ("なま", "生", 100),
        ("い", "胃", 80),
        ("うえ", "上", 60),
        ("じょう", "上", 80),
        ("いじょう", "以上", 50),
        ("こうそく", "高速", 50),
        ("どうろ", "道路", 50),
        ("しん", "新", 100),
        ("きょう", "今日", 60),
    ];
    let particles = [("で", "で", 10), ("です", "です", 10)];
    for (id, words) in [(1, &nouns[..]), (2, &particles[..])] {
        for &(reading, surface, cost) in words {
            dict.max_reading = dict.max_reading.max(reading.len());
            dict.words.entry(reading.into()).or_default().push(Word {
                surface: surface.into(),
                left: id,
                right: id,
                cost,
            });
        }
    }
    dict
}

// 1 速, 3 生, 4 上, 5 行, 6 新; 2 is 速 as text of its own.
const KEYS: &str = r#"
function keyevent()
    local kanji = { N1 = "速", N3 = "生", N4 = "上", N5 = "行", N6 = "新" }
    if key == "N2" then insert{text="速"}
    elseif kanji[key] then insert(kanji[key])
    else default() end
end
"#;

fn context(store: &Arc<Store>) -> KakiumeContext {
    let mut settings = config::test_settings().unwrap();
    settings.dictionary = Some(dictionary());
    settings.conversion.backend = neural::Backend::Dictionary;
    settings.learning = Some(store.clone());
    settings.key_script = Some(config::KeyScript {
        source_name: "kanji".into(),
        source: Arc::from(KEYS.as_bytes()),
    });
    KakiumeContext::with_settings(Arc::new(settings))
}

fn typing(ctx: &mut KakiumeContext, keys: &str) -> String {
    for ch in keys.chars() {
        ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: ch as u32,
            modifiers: 0,
        });
    }
    settle_conversion(ctx);
    ctx.preedit().to_string()
}

fn command(ctx: &mut KakiumeContext, command: Command) -> String {
    let mut commit = String::new();
    ctx.execute_command(command, &mut commit);
    settle_conversion(ctx);
    commit
}

// Types `keys`, then what the screen shows is committed.
fn committed(ctx: &mut KakiumeContext, keys: &str) -> String {
    typing(ctx, keys);
    command(ctx, Command::Commit)
}

// Converts and steps through the candidates of the first clause to `surface`.
fn choose(ctx: &mut KakiumeContext, surface: &str) {
    command(ctx, Command::Convert);
    for _ in 0..20 {
        if ctx.preedit() == surface {
            return;
        }
        command(ctx, Command::CandidateNext);
    }
    panic!("no candidate {surface}: {:?}", ctx.candidates());
}

fn readings(store: &Store) -> Vec<String> {
    store
        .items()
        .unwrap()
        .into_iter()
        .map(|item| item.reading)
        .collect()
}

fn bonus(store: &Store, reading: &str, surface: &str) -> Option<i64> {
    store
        .index()
        .get(reading, surface)
        .map(|learned| learned.bonus)
}

#[test]
fn the_reading_of_a_kanji_follows_the_kana_around_it() {
    for (keys, shown) in [
        ("1koude", "速攻で"),
        ("1ku5ku", "速く行く"),
        ("senn3", "先生"),
        ("i4desu", "以上です"),
        ("kou1douro", "高速道路"),
        // Typed as kana, nothing changes.
        ("sokkoude", "速攻で"),
        ("kousokudouro", "高速道路"),
        // Text of its own stays a clause of its own.
        ("kou2douro", "光速道路"),
    ] {
        let mut ctx = context(&Arc::new(Store::memory(2.0)));
        assert_eq!(typing(&mut ctx, keys), shown, "{keys}");
    }
}

#[test]
fn every_candidate_keeps_the_kanji() {
    let mut ctx = context(&Arc::new(Store::memory(2.0)));
    typing(&mut ctx, "1koude");
    command(&mut ctx, Command::Convert);
    let candidates: Vec<String> = ctx.candidates().iter().map(ToString::to_string).collect();
    assert!(
        candidates.iter().any(|text| text == "速効で"),
        "{candidates:?}"
    );
    assert!(
        candidates.iter().all(|text| text.contains('速')),
        "{candidates:?}"
    );
}

#[test]
fn a_choice_is_learned_under_what_was_typed() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store);
    typing(&mut ctx, "1koude");
    choose(&mut ctx, "速効で");
    assert_eq!(command(&mut ctx, Command::Commit), "速効で");
    assert_eq!(bonus(&store, "速こうで", "速効で"), Some(MANUAL_BONUS));
    assert_eq!(bonus(&store, "速こう", "速効"), Some(ACCEPTED_BONUS));
    // Neither the reading found nor the kana next to the kanji is learned.
    let learned = readings(&store);
    assert!(
        learned.iter().all(|reading| reading.contains('速')),
        "{learned:?}"
    );

    assert_eq!(typing(&mut ctx, "1koude"), "速効で");
    command(&mut ctx, Command::DeleteAll);
    assert_eq!(typing(&mut ctx, "sokkoude"), "速攻で");
    command(&mut ctx, Command::DeleteAll);

    typing(&mut ctx, "1koude");
    command(&mut ctx, Command::Convert);
    assert_eq!(ctx.preedit(), "速効で");
    command(&mut ctx, Command::ForgetCandidate);
    assert_eq!(bonus(&store, "速こうで", "速効で"), None);
}

#[test]
fn a_kanji_leaves_no_learning_for_the_kana_alone() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store);
    assert_eq!(committed(&mut ctx, "kyou1koudesu"), "今日速攻です");
    let learned = readings(&store);
    assert!(learned.iter().any(|reading| reading == "速こうです"));
    assert!(
        learned
            .iter()
            .all(|reading| reading == "きょう" || reading.contains('速')),
        "{learned:?}"
    );
    // The latest learning is shown and taken back as a whole.
    command(&mut ctx, Command::ForgetLast);
    ctx.answer_confirmation(config::ENTER_KEY);
    assert!(readings(&store).is_empty(), "{:?}", readings(&store));
}

// 新 and こう are no word together, so they are two clauses on the screen.
#[test]
fn a_clause_ending_in_the_kanji_is_learned_with_the_one_after_it() {
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context(&store);
    assert_eq!(committed(&mut ctx, "6koudesu"), "新光です");
    assert_eq!(
        bonus(&store, "新こうです", "新光です"),
        Some(ACCEPTED_BONUS)
    );
    let learned = readings(&store);
    assert!(
        learned.iter().all(|reading| reading.contains('新')),
        "{learned:?}"
    );
}

#[test]
fn history_with_kanji_is_kept_in_the_journal() {
    let dir = std::env::temp_dir().join(format!("kakiume-kanji-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("learning.tsv");
    let store = Arc::new(Store::open(path.clone(), 2.0).unwrap());
    let mut ctx = context(&store);
    typing(&mut ctx, "1koude");
    choose(&mut ctx, "速効で");
    command(&mut ctx, Command::Commit);
    let store = Arc::new(Store::open(path, 2.0).unwrap());
    assert_eq!(typing(&mut context(&store), "1koude"), "速効で");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn registered_words_are_found_under_the_kanji_reading() {
    let dir = std::env::temp_dir().join(format!("kakiume-kanji-user-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("user_dictionary.tsv");
    userdict::write(
        &path,
        &[userdict::Entry {
            reading: "はやわざ".into(),
            surface: "速業".into(),
            pos: userdict::Pos::Noun,
            comment: String::new(),
        }],
    )
    .unwrap();
    let dict = dictionary();
    let store = userdict::Store::new(path, userdict::DEFAULT_GUARD_MARGIN);
    store.refresh(Some(&dict)).unwrap();
    let words = store.words();
    let found = search::candidates(
        search::Lexicon {
            dict: &dict,
            learned: None,
            user: Some(&words),
            before: None,
        },
        "速わざ",
        9,
    );
    assert_eq!(found[0], "速業", "{found:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
