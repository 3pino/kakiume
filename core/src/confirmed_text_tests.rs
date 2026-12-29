//! Lines of the character table that write confirmed text (four and five columns): the
//! example lines, and that the confirmed text behaves as `insert` does.
use super::*;
use crate::dictionary::Word;
use crate::learning::{Store, MANUAL_BONUS};
use crate::segmenter::Segmenter;

// The example lines. `CN` has two forms, which go in two tables.
const CN_FOUR: &str = "CN\t感\t\\0\t\\0";
const CN_FIVE: &str = "CN\t感\tかん\t\\0\t\\0";
const OTHERS: &str = "CM\t動\tうご\t\\0\tk\nCC\t公\tこう\tえん\t\\0\nCS\t公\tこう\tえん\ts";
const MORE: &str = "XA\t感動\t\\0\t\\0\nXB\tください\t\\0\t\\0\nXC\t→\t\\0\t\\0\nXD\t動き\t\\0\t\\0\nCK\t公\t\\0\tえん\t\\0";

// 1 is what the 4-column CK writes, 2 what the 5-column CC does, both with `insert`.
const KEYS: &str = r#"
function keyevent()
    if key == "N1" then insert("公"); insert("えん")
    elseif key == "N2" then insert{text="公", reading="こう", restruct=true}; insert("えん")
    else default() end
end
"#;

// Noun (1) words, and words (2) which share a clause with what is before them.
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
    // The words which do not keep the confirmed text are the cheaper ones.
    let nouns = [
        ("かん", "缶", 90),
        ("かん", "感", 100),
        ("かんじ", "幹事", 50),
        ("かんじ", "感じ", 100),
        ("うごく", "動く", 100),
        ("うごか", "動か", 100),
        ("うごきだす", "動き出す", 100),
        ("こう", "公", 100),
        ("こうえん", "講演", 50),
        ("こうえん", "公園", 100),
        ("こうえん", "公演", 150),
        ("えん", "円", 100),
        ("きょう", "今日", 60),
    ];
    let particles = [
        ("した", "した", 10),
        ("する", "する", 10),
        ("ない", "ない", 10),
        ("ください", "下さい", 10),
    ];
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

fn settings_with(lines: &str, store: &Arc<Store>, dict: Dictionary) -> Arc<Settings> {
    let mut settings = config::test_settings().unwrap();
    let source = config::test_romaji_tsv(lines);
    let lua = config::execute_source(
        crate::romaji_tsv::to_lua(&source, "t.tsv").unwrap().as_bytes(),
        "t.tsv",
    )
    .unwrap();
    config::apply_romaji(&mut settings, &config::returned_table(&lua).unwrap(), "t.tsv").unwrap();
    settings.dictionary = Some(dict);
    settings.conversion.backend = neural::Backend::Dictionary;
    settings.learning = Some(store.clone());
    settings.key_script = Some(config::KeyScript {
        source_name: "confirmed".into(),
        source: Arc::from(KEYS.as_bytes()),
    });
    Arc::new(settings)
}

fn context_with(lines: &str, store: &Arc<Store>) -> KakiumeContext {
    KakiumeContext::with_settings(settings_with(lines, store, dictionary()))
}

fn context(lines: &str) -> KakiumeContext {
    context_with(lines, &Arc::new(Store::memory(2.0)))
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

fn candidates(ctx: &mut KakiumeContext, keys: &str) -> Vec<String> {
    typing(ctx, keys);
    command(ctx, Command::Convert);
    ctx.candidates().to_vec()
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

fn table(cn: &str) -> String {
    format!("{cn}\n{OTHERS}")
}

#[test]
fn cn_writes_the_confirmed_kanji() {
    for cn in [CN_FOUR, CN_FIVE] {
        let mut ctx = context(&table(cn));
        assert_eq!(typing(&mut ctx, "cn"), "感", "{cn}");
        command(&mut ctx, Command::Convert);
        assert_eq!(ctx.preedit(), "感", "{cn}");
        assert!(ctx.candidates().iter().all(|text| text == "感"), "{cn}: {:?}", ctx.candidates());
        assert_eq!(command(&mut ctx, Command::Commit), "感", "{cn}");

        // One word with what is typed after it, never one that loses the kanji.
        let mut ctx = context(&table(cn));
        assert_eq!(typing(&mut ctx, "cnzi"), "感じ", "{cn}");
        command(&mut ctx, Command::Convert);
        let found = ctx.candidates().to_vec();
        assert!(found.iter().all(|text| text.starts_with('感')), "{cn}: {found:?}");
    }
}

#[test]
fn cm_writes_the_kanji_and_keeps_k() {
    let lines = table(CN_FOUR);
    assert_eq!(typing(&mut context(&lines), "cm"), "動k");
    assert_eq!(typing(&mut context(&lines), "cmu"), "動く");
    assert_eq!(typing(&mut context(&lines), "cmanai"), "動かない");
}

#[test]
fn cc_converts_the_rest_under_the_confirmed_kanji() {
    let lines = table(CN_FOUR);
    let mut ctx = context(&lines);
    assert_eq!(typing(&mut ctx, "cc"), "公園");
    command(&mut ctx, Command::Convert);
    let found = ctx.candidates().to_vec();
    for word in ["公園", "公演"] {
        assert!(found.iter().any(|text| text == word), "{found:?}");
    }
    assert!(found.iter().all(|text| text.starts_with('公')), "{found:?}");

    // Cancelling the conversion leaves the confirmed text as it was.
    command(&mut ctx, Command::Cancel);
    command(&mut ctx, Command::Convert);
    let again = ctx.candidates().to_vec();
    assert!(again.iter().all(|text| text.starts_with('公')), "{again:?}");
}

#[test]
fn cs_tells_shita_from_suru() {
    let lines = table(CN_FOUR);
    for (keys, shown, chosen) in [("cshita", "公園した", "公演した"), ("csuru", "公園する", "公演する")] {
        let mut ctx = context(&lines);
        assert_eq!(typing(&mut ctx, keys), shown);
        choose(&mut ctx, chosen);
        assert_eq!(command(&mut ctx, Command::Commit), chosen);
    }
}

#[test]
fn the_confirmed_text_is_converted_as_insert_text_is() {
    // Four columns: `insert("公")`; five: `insert{text="公", reading="こう", restruct=true}`.
    for (rule, inserted, lines) in [("ck", "1", MORE), ("cc", "2", OTHERS)] {
        let by_rule = candidates(&mut context(lines), rule);
        let by_insert = candidates(&mut context(lines), inserted);
        assert_eq!(by_rule, by_insert, "{rule}");
        assert!(by_rule.len() > 1, "{by_rule:?}");
    }
}

#[test]
fn confirmed_text_of_several_characters_kana_and_symbols() {
    for (keys, shown) in [("xa", "感動"), ("xb", "ください"), ("xc", "→"), ("xddasu", "動き出す")] {
        let mut ctx = context(MORE);
        assert_eq!(typing(&mut ctx, keys), shown, "{keys}");
        command(&mut ctx, Command::Convert);
        assert_eq!(ctx.preedit(), shown, "{keys}");
        assert_eq!(command(&mut ctx, Command::Commit), shown, "{keys}");
    }
}

#[test]
fn backspace_and_the_kana_keys_keep_the_confirmed_text() {
    for (rule, lines) in [("cc", OTHERS), ("ck", MORE)] {
        let mut ctx = context(lines);
        typing(&mut ctx, rule);
        command(&mut ctx, Command::DeleteChar);
        assert_eq!(ctx.preedit(), "公え", "{rule}");
        command(&mut ctx, Command::DeleteChar);
        assert_eq!(ctx.preedit(), "公", "{rule}");
        command(&mut ctx, Command::DeleteChar);
        assert_eq!(ctx.preedit(), "", "{rule}");

        typing(&mut ctx, rule);
        command(&mut ctx, Command::Convert);
        for (key, shown) in [
            (Command::Katakana, "公エン"),
            (Command::HalfKatakana, "公ｴﾝ"),
            (Command::Hiragana, "公えん"),
            // Not typed as romaji as a whole, so it does not become letters.
            (Command::HalfAlphabet, "公えん"),
        ] {
            command(&mut ctx, key);
            assert_eq!(ctx.preedit(), shown, "{rule}");
        }
    }
}

#[test]
fn text_typed_after_the_rule_still_becomes_letters() {
    let mut ctx = context(OTHERS);
    assert_eq!(typing(&mut ctx, "cckyou"), "公園今日");
    command(&mut ctx, Command::Convert);
    command(&mut ctx, Command::FocusNext);
    command(&mut ctx, Command::HalfAlphabet);
    assert_eq!(ctx.preedit(), "公園kyou");
}

// The whole text with each candidate of the first clause.
fn converted(ctx: &mut KakiumeContext) -> Vec<String> {
    command(ctx, Command::Convert);
    let count = ctx.candidates().len().clamp(1, 60);
    (0..count)
        .map(|_| {
            let text = ctx.preedit().to_string();
            command(ctx, Command::CandidateNext);
            text
        })
        .collect()
}

#[test]
#[ignore = "set KAKIUME_TEST_DICTIONARY to an existing Mozc .kdict"]
fn confirmed_text_with_real_dictionary() {
    let path = std::env::var_os("KAKIUME_TEST_DICTIONARY")
        .expect("KAKIUME_TEST_DICTIONARY must point to an existing .kdict");
    let dict = Dictionary::load_compiled(Path::new(&path)).unwrap();
    let settings = settings_with(&table(CN_FOUR), &Arc::new(Store::memory(2.0)), dict);
    let shown = |keys: &str| {
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        let typed = typing(&mut ctx, keys);
        let found = converted(&mut ctx);
        println!("{keys}: {typed} {found:?}");
        (typed, found)
    };
    assert_eq!(shown("cn").0, "感");
    assert_eq!(shown("cm").0, "動k");
    assert_eq!(shown("cmu").0, "動く");
    assert_eq!(shown("cmanai").0, "動かない");
    let found = shown("cc").1;
    for word in ["公園", "公演"] {
        assert!(found.iter().any(|text| text == word), "{found:?}");
    }
    assert!(found.iter().all(|text| text.starts_with('公')), "{found:?}");
    for (keys, word) in [("cshita", "公演した"), ("csuru", "公演する")] {
        let found = shown(keys).1;
        assert!(found.iter().any(|text| text == word), "{found:?}");
        assert!(found.iter().all(|text| text.starts_with('公')), "{found:?}");
    }
}

#[test]
fn learning_is_that_of_insert_text() {
    // Without a reading, a choice is learned under the text as written.
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context_with(MORE, &store);
    typing(&mut ctx, "ck");
    choose(&mut ctx, "公演");
    command(&mut ctx, Command::Commit);
    assert_eq!(
        store.index().get("公えん", "公演").map(|learned| learned.bonus),
        Some(MANUAL_BONUS)
    );
    assert_eq!(typing(&mut ctx, "ck"), "公演");

    // With a reading it is fixed text, which is not learned.
    let store = Arc::new(Store::memory(2.0));
    let mut ctx = context_with(OTHERS, &store);
    typing(&mut ctx, "cc");
    choose(&mut ctx, "公演");
    command(&mut ctx, Command::Commit);
    assert!(store.items().unwrap().is_empty());
}
