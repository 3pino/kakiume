//! Latency measurements with the real dictionary and model under ~/.kakiume.
//! Run explicitly: cargo test --release timing -- --ignored --nocapture
use super::*;
use std::time::{Duration, Instant};

fn settings(backend: &str) -> Arc<Settings> {
    let home = std::env::var("HOME").unwrap();
    let dir = std::path::PathBuf::from(&home).join(".kakiume");
    let path = std::env::temp_dir().join(format!("kakiume-timing-{backend}.jsonc"));
    std::fs::write(
        &path,
        format!(
            "{{\"romaji\": \"{d}/romaji.tsv\", \"dictionaries\": [{{\"format\": \"kakiume-binary\", \"path\": \"{d}/mozc.kdict\"}}], \
             \"conversion\": {{\"backend\": \"{backend}\", \"model\": \"{d}/models/zenz-v3.2-small-Q5_K_M.gguf\"}}}}",
            d = dir.display()
        ),
    )
    .unwrap();
    Arc::new(config::load(&path, false).unwrap())
}
fn key(ctx: &mut KakiumeContext, code: u32, kind: u32) -> Output {
    ctx.handle(&KakiumeKeyEvent {
        kind,
        codepoint: code,
        modifiers: 0,
    })
}
fn settle(ctx: &mut KakiumeContext) -> Duration {
    let start = Instant::now();
    while ctx.neural.pending() {
        ctx.poll_neural();
        std::thread::sleep(Duration::from_millis(1));
    }
    start.elapsed()
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[test]
#[ignore = "needs ~/.kakiume dictionary and model"]
fn timing() {
    for backend in ["dictionary", "zenz"] {
        let settings = settings(backend);
        let mut ctx = KakiumeContext::with_settings(settings.clone());
        // Warm up the model load.
        for ch in "a".chars() {
            key(&mut ctx, ch as u32, TEXT);
        }
        settle(&mut ctx);
        ctx.handle(&KakiumeKeyEvent {
            kind: KEY_DOWN,
            codepoint: config::ESCAPE_KEY,
            modifiers: 0,
        });
        key(&mut ctx, config::ESCAPE_KEY, KEY_UP);
        println!("== backend {backend}");
        for input in [
            "kyouhaiitenkidesune",
            "watashinonamaehanakadadesu",
            "kikaigakushuunohouhou",
        ] {
            let mut ctx = KakiumeContext::with_settings(settings.clone());
            let mut ui = Vec::new();
            let mut wait = Vec::new();
            let mut shown_at_press = 0;
            for ch in input.chars() {
                let code = ch.to_ascii_uppercase() as u32;
                let before = ctx.preedit();
                let t = Instant::now();
                let out = key(&mut ctx, code, KEY_DOWN);
                ui.push(ms(t.elapsed()));
                shown_at_press += usize::from(out.preedit != before);
                // Typing paused after every key: time until the preview settles.
                wait.push(ms(settle(&mut ctx)));
                key(&mut ctx, code, KEY_UP);
            }
            println!(
                "  preedit changed at the key press: {shown_at_press}/{} keys",
                input.len()
            );
            println!(
                "{input}\n  ui(handle) max {:.2}ms avg {:.2}ms\n  settle after key: avg {:.0}ms max {:.0}ms  -> {}",
                ui.iter().cloned().fold(0.0, f64::max),
                ui.iter().sum::<f64>() / ui.len() as f64,
                wait.iter().sum::<f64>() / wait.len() as f64,
                wait.iter().cloned().fold(0.0, f64::max),
                ctx.preedit()
            );
            // Backspace: the preview falls back to kana until the next result.
            let t = Instant::now();
            key(&mut ctx, config::BACKSPACE_KEY, KEY_DOWN);
            let out = key(&mut ctx, config::BACKSPACE_KEY, KEY_UP);
            println!(
                "  backspace ui {:.2}ms, shows '{}' then settles in {:.0}ms -> {}",
                ms(t.elapsed()),
                out.preedit,
                ms(settle(&mut ctx)),
                ctx.preedit()
            );
            // Space: time until the candidate window can be drawn.
            let t = Instant::now();
            key(&mut ctx, ' ' as u32, KEY_DOWN);
            let out = key(&mut ctx, ' ' as u32, KEY_UP);
            let first = ms(t.elapsed());
            let rest = ms(settle(&mut ctx));
            println!(
                "  space: first return {:.1}ms (candidates {}), settled +{:.0}ms, candidates {}: {:?}",
                first,
                out.candidates.len(),
                rest,
                ctx.candidates().len(),
                ctx.candidates().iter().take(4).collect::<Vec<_>>()
            );
        }
    }
}
