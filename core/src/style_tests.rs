use super::*;
use std::{fs, sync::Arc};

fn settings(source: &str) -> Result<config::Settings, String> {
    let dir = std::env::temp_dir().join(format!(
        "kakiume-style-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("romaji.tsv"), "# empty\n").unwrap();
    let path = dir.join("settings.jsonc");
    fs::write(&path, source.replacen('{', "{\"romaji\": \"romaji.tsv\",", 1)).unwrap();
    let result = config::load(&path, false);
    fs::remove_dir_all(dir).unwrap();
    result
}

#[test]
fn default_underlines_and_color_only_settings() {
    assert_eq!(std::mem::size_of::<KakiumeStyle>(), 12);
    assert_eq!(std::mem::offset_of!(KakiumeStyle, underline), 10);
    assert_eq!(
        unsafe { kakiume_get_style(std::ptr::null(), 0) }.underline,
        0
    );
    for source in [
        "{}",
        "{\"appearance\":{}}",
        "{\"appearance\":{\"preedit\":{\"foreground\":\"#123456\"}}}",
    ] {
        let ctx = KakiumeContext::with_settings(Arc::new(settings(source).unwrap()));
        let input = unsafe { kakiume_get_style(&ctx, 0) };
        let selected = unsafe { kakiume_get_style(&ctx, 1) };
        assert_eq!(input.underline, config::Underline::Solid as u8);
        assert_eq!(selected.underline, config::Underline::Bold as u8);
        assert_eq!(input.has_background, 0);
        assert_eq!(selected.has_foreground, 0);
    }
}

#[test]
fn all_five_underlines_and_explicit_none_are_independent_of_colors() {
    for (name, value) in [
        ("none", 0),
        ("solid", 1),
        ("dotted", 2),
        ("bold", 3),
        ("wavy", 4),
        ("bold_wavy", 5),
    ] {
        let ctx = KakiumeContext::with_settings(Arc::new(settings(&format!(
            "{{\"appearance\":{{\"preedit\":{{\"underline\":\"{name}\"}},\"converting\":{{\"underline\":\"none\"}}}}}}"
        )).unwrap()));
        let input = unsafe { kakiume_get_style(&ctx, 0) };
        let selected = unsafe { kakiume_get_style(&ctx, 1) };
        assert_eq!(input.underline, value);
        assert_eq!(selected.underline, 0);
        assert_eq!(input.has_foreground, 0);
        assert_eq!(input.has_background, 0);
        let ctx = KakiumeContext::with_settings(Arc::new(
            settings(&format!(
                "{{\"appearance\":{{\"converting\":{{\"underline\":\"{name}\",\"foreground\":\"#ABCDEF\"}}}}}}"
            ))
            .unwrap(),
        ));
        let selected = unsafe { kakiume_get_style(&ctx, 1) };
        assert_eq!(selected.underline, value);
        assert_eq!(selected.foreground, 0xabcdef);
        assert_eq!(selected.has_foreground, 1);
    }
}

#[test]
fn invalid_underline_values_report_configuration_errors() {
    for field in ["preedit", "converting"] {
        for value in ["true", "false", "1", "{}", "\"SOLID\"", "\"unknown\"", "\"\""] {
            let error = settings(&format!(
                "{{\"appearance\":{{\"{field}\":{{\"underline\":{value}}}}}}}"
            ))
            .unwrap_err();
            assert!(
                error.contains("appearance.") && error.contains("underline"),
                "{error}"
            );
        }
    }
}
