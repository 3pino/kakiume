//! Conversion accuracy on a file of real (reading, surface) pairs. Ignored by
//! default; it needs a settings file with the dictionary and model:
//!
//! `KAKIUME_PROBE_SETTINGS=settings.jsonc KAKIUME_PROBE_CASES=cases.tsv \
//!  cargo test --release accuracy_probe -- --ignored --nocapture`
//!
//! `cases.tsv` has `reading<TAB>surface` per line (more columns are ignored).
//! `KAKIUME_PROBE_LIMIT` takes the first N lines, `KAKIUME_PROBE_SHOW` prints
//! that many mismatches. Turn learning off in the settings so that the history
//! the cases came from does not answer for itself.
use super::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[test]
#[ignore]
fn accuracy_probe() {
    let (Ok(settings), Ok(cases)) = (
        std::env::var("KAKIUME_PROBE_SETTINGS"),
        std::env::var("KAKIUME_PROBE_CASES"),
    ) else {
        println!("set KAKIUME_PROBE_SETTINGS and KAKIUME_PROBE_CASES");
        return;
    };
    let limit: usize = std::env::var("KAKIUME_PROBE_LIMIT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(usize::MAX);
    let show: usize = std::env::var("KAKIUME_PROBE_SHOW")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let settings = Arc::new(config::load(std::path::Path::new(&settings), true).unwrap());
    // The shortest key of every kana the romaji table writes, to type a reading.
    let mut typed: HashMap<String, String> = HashMap::new();
    for (key, rule) in &settings.romaji {
        let Some(key) = config::Chord::tokens_romaji_text(key) else {
            continue;
        };
        let output = match rule {
            config::RomajiRule::Output(text) => text.as_str(),
            config::RomajiRule::Text(output) if output.convert => output.text.as_str(),
            _ => continue,
        };
        let better = typed
            .get(output)
            .is_none_or(|old| (key.len(), key.as_str()) < (old.len(), old.as_str()));
        if better {
            typed.insert(output.to_owned(), key.clone());
        }
    }
    let type_reading = |reading: &str| -> Option<String> {
        let chars: Vec<char> = reading.chars().collect();
        let mut keys = String::new();
        let mut at = 0;
        while at < chars.len() {
            let two: String = chars[at..(at + 2).min(chars.len())].iter().collect();
            if two.chars().count() == 2 && typed.contains_key(&two) {
                keys += &typed[&two];
                at += 2;
            } else {
                keys += typed.get(&chars[at].to_string())?;
                at += 1;
            }
        }
        Some(keys.to_lowercase())
    };
    let text = std::fs::read_to_string(cases).unwrap();
    let cases: Vec<(&str, &str)> = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some((fields.next()?, fields.next()?))
        })
        .take(limit)
        .collect();
    let (mut live_ok, mut convert_ok, mut first_ok) = (0, 0, 0);
    let mut shown = 0;
    let (mut reach, mut rank_sum) = (0, 0usize);
    let mut slowest = Duration::ZERO;
    let mut total = Duration::ZERO;
    for (reading, surface) in &cases {
        let started = Instant::now();
        let Some(keys) = type_reading(reading) else {
            continue;
        };
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        for ch in keys.chars() {
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        settle_conversion(&mut ctx);
        let live = ctx.preedit();
        let mut commit = String::new();
        ctx.execute_command(Command::Convert, &mut commit);
        settle_conversion(&mut ctx);
        let converted = ctx.conversion_text();
        let elapsed = started.elapsed();
        total += elapsed;
        slowest = slowest.max(elapsed);
        live_ok += usize::from(live == *surface);
        convert_ok += usize::from(converted == *surface);
        // The wanted text is the first candidate of a single clause.
        first_ok += usize::from(ctx.candidates().first().is_some_and(|c| c == surface));
        // Is the wanted text among the dictionary's best 100 whole-text paths?
        if let Some(dict) = settings.dictionary.as_ref() {
            let found = search::paths(dict, reading, 100)
                .iter()
                .position(|path| path.text == *surface);
            if let Some(rank) = found {
                reach += 1;
                rank_sum += rank;
            }
        }
        if live != *surface && shown < show {
            shown += 1;
            println!(
                "MISS {reading} want={surface} live={live} convert={converted} candidates={:?}",
                ctx.candidates()
            );
        }
    }
    let n = cases.len().max(1);
    println!(
        "dictionary_top100_reach={reach} mean_rank={:.2}",
        rank_sum as f64 / reach.max(1) as f64
    );
    println!(
        "cases={} live={:.1}% convert={:.1}% single_clause_first={:.1}% avg={:?} slowest={:?}",
        cases.len(),
        live_ok as f64 * 100.0 / n as f64,
        convert_ok as f64 * 100.0 / n as f64,
        first_ok as f64 * 100.0 / n as f64,
        total / n as u32,
        slowest
    );
}
