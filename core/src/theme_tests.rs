use super::*;
use std::ffi::CStr;

/// A theme with both schemes, in the three usual selectors.
const SAKURA: &str = "
/* さくら: :root { と書いた注釈 } と ' は読まない */
:root {
  --hue: 350;
  --chroma: 0.012;
  --hue-accent: 355;
  --bg: oklch(0.975 0.012 350);
  --surface: oklch(0.945 0.012 350);
  --surface-2: oklch(0.905 0.014 350);
  --border: oklch(0.85 0.016 350);
  --text-muted: oklch(0.48 0.014 350);
  --text: oklch(0.24 0.012 350);
  --accent: oklch(0.52 0.15 355);
  --shadow: 0 8px 28px oklch(0.24 0.03 350 / 0.14), 0 1px 3px oklch(0.24 0.03 350 / 0.1);
  --radius: 14px;
  --radius-sm: 8px;
}
@media (prefers-color-scheme: dark) {
  :root:not([data-theme='light']) {
    --bg: oklch(0.18 0.014 350);
    --surface: oklch(0.22 0.016 350);
    --surface-2: oklch(0.27 0.018 350);
    --border: oklch(0.33 0.02 350);
    --text-muted: oklch(0.72 0.014 350);
    --text: oklch(0.94 0.01 350);
    --accent: oklch(0.8 0.1 355);
  }
}
:root[data-theme='dark'] {
  --accent: oklch(0.8 0.1 355);
}
";

fn of(css: &[&str]) -> Look {
    look(&css.iter().map(|css| (*css).to_owned()).collect::<Vec<_>>())
}

fn font(look: &Look) -> &str {
    // SAFETY: the pointer leads into `look`.
    unsafe { CStr::from_ptr(look.theme.font) }.to_str().unwrap()
}

fn given(rgb: u32) -> u32 {
    GIVEN | rgb
}

#[test]
fn without_a_theme_nothing_is_given() {
    assert!(of(&[]).is_designed());
    assert!(of(&["", "/* nothing */ :root[data-app] { }"]).is_designed());
    // What leaves the values as they are is not given either.
    assert!(of(&[":root[data-app] { --hue: 8; --radius: 10px; }"]).is_designed());
}

#[test]
fn a_theme_gives_its_colors_and_corners() {
    let look = of(&[SAKURA]);
    assert_eq!(
        look.theme.light,
        KakiumeSharedColors {
            back: given(0xfef4f8),
            band: given(0xf4eaee),
            border: given(0xd7cacf),
            text: given(0x241d20),
            muted: given(0x645b5f),
            accent: given(0xa73b6d),
            soft: given(0xf2dae4),
            danger: 0,
            key: given(0xe7dce1),
        }
    );
    assert_eq!(
        look.theme.dark,
        KakiumeSharedColors {
            back: given(0x21181c),
            band: given(0x2e2328),
            border: given(0x3e3137),
            text: given(0xf1e9ec),
            muted: given(0xaca1a6),
            accent: given(0xf2a3c1),
            soft: given(0x463139),
            danger: 0,
            key: given(0x3e3137),
        }
    );
    assert_eq!((look.theme.radius, look.theme.radius_small), (14, 8));
    assert_eq!(font(&look), "");
}

#[test]
fn the_designed_colours_are_those_of_the_window() {
    let painter = include_str!("../../adapters/fcitx5/candidate_paint.h");
    for colours in DESIGNED {
        let list = colours.map(|colour| format!("{colour:#08x}")).join(", ");
        assert!(painter.contains(&format!("{{{list}}}")), "{list}");
    }
}

#[test]
fn the_report_names_what_each_part_takes() {
    let shared = std::env::temp_dir().join(format!("kakiume-report-{}", std::process::id()));
    fs::create_dir_all(shared.join("themes")).unwrap();
    let part = |report: &str, name: &str| -> String {
        let line = report.lines().find(|line| line.starts_with(name)).unwrap();
        line[name.len()..].split_whitespace().collect::<Vec<_>>().join(" ")
    };

    let report = report_of(&shared);
    assert!(report.contains("themes in use: none"), "{report}");
    assert_eq!(part(&report, "window background"), "#fff1f2 default #1f1617 default --bg, --surface");
    assert_eq!(part(&report, "window corners"), "8px default --radius");

    // A misspelled function and an unknown unit: the values cannot be read, so the window stays as designed there.
    let css = ":root[data-app] { --bg: lihgt-dark(#fff, #000); --accent: light-dark(#123456, #654321); --radius: 4px;
        --radius-sm: 50% }";
    fs::write(shared.join("themes/a.css"), css).unwrap();
    fs::write(shared.join("settings.jsonc"), r#"{"themes":["a","gone"]}"#).unwrap();
    let report = report_of(&shared);
    let themes = "\n  a (on for: all apps): changes the candidate window, the Kakiume tool and other apps\n  gone: no file\n";
    assert!(report.contains(themes), "{report}");
    // --bg is the light window's background, --surface the dark one's
    assert_eq!(part(&report, "window background"), "#fff1f2 unreadable #1f1617 default --bg, --surface");
    assert_eq!(part(&report, "mode name, selection bar"), "#123456 theme #654321 theme --accent");
    assert_eq!(part(&report, "window corners"), "4px theme --radius");
    assert_eq!(part(&report, "row and key corners"), "4px, 6px unreadable --radius-sm");
    assert!(part(&report, "font").ends_with(" default --font"), "{report}");

    fs::write(shared.join("settings.jsonc"), "{ broken").unwrap();
    let report = report_of(&shared);
    assert!(report.contains("\nsettings.jsonc: "), "{report}");
    let _ = fs::remove_dir_all(&shared);
}

#[test]
fn root_alone_is_light_only_and_the_apps_selector_both() {
    let light = of(&[":root { --accent: #123456; }"]);
    assert_eq!(light.theme.light.accent, given(0x123456));
    assert_eq!(light.theme.dark, KakiumeSharedColors::default());

    let both = of(&[":root[data-app] { --accent: light-dark(#123456, rgb(10 20 30)); }"]);
    assert_eq!(both.theme.light.accent, given(0x123456));
    assert_eq!(both.theme.dark.accent, given(0x0a141e));

    // Another app's selector is not Kakiume's, and a later theme wins.
    let own = of(&[
        ":root[data-app='kakiume'] { --accent: #010203 }",
        ":root[data-app=\"disnans\"] { --accent: #040506 } :root[data-app] .btn { --accent: red }",
    ]);
    assert_eq!(own.theme.light.accent, given(0x010203));
}

#[test]
fn a_hue_changes_every_color_it_is_in() {
    let look = of(&[":root[data-app] { --hue: 150; }"]);
    let colors = look.theme.light;
    for color in [colors.back, colors.band, colors.border, colors.text, colors.muted, colors.accent, colors.soft, colors.key] {
        assert_ne!(color, 0);
    }
    assert_eq!(colors.danger, 0);
}

#[test]
fn a_font_and_corners_alone() {
    let look = of(&[":root[data-app] {
        --font: 'Yu Mincho', \"Noto Serif CJK JP\", serif;
        --radius-sm: 0;
        --radius: calc(var(--radius-sm) + var(--none, 2px) * 2);
    }"]);
    assert_eq!(font(&look), "Yu Mincho,Noto Serif CJK JP,serif");
    assert_eq!((look.theme.radius, look.theme.radius_small), (4, 0));
    assert_eq!(look.theme.light, KakiumeSharedColors::default());
}

#[test]
fn what_cannot_be_computed_stays_as_designed() {
    let look = of(&[":root[data-app] {
        --accent: oklch(from red l c h);
        --bg: #102030;
        --text: var(--missing);
        --border: var(--border);
        --radius: 50%;
        --font: var(--font);
    }"]);
    assert_eq!(look.theme.light.back, given(0x102030));
    assert_eq!(look.theme.light.accent, 0);
    assert_eq!(look.theme.light.text, 0);
    assert_eq!(look.theme.light.border, 0);
    assert_eq!(look.theme.radius, -1);
    assert_eq!(font(&look), "");
    // Unfinished text ends the reading there.
    for css in [":root { --bg: #fff", "@media (", ":root[data-app] { --bg: color-mix(in oklch, , ) }", "\"", "/*"] {
        of(&[css]);
    }
}

#[test]
fn colors_are_read_in_the_usual_notations() {
    let rgb = |text: &str| color(text, false, 0).map(|color| color.rgb());
    assert_eq!(rgb("#abc"), Some(0xaabbcc));
    assert_eq!(rgb("White"), Some(0xffffff));
    assert_eq!(rgb("rgb(255, 0, 0)"), Some(0xff0000));
    assert_eq!(rgb("hsl(120deg 100% 30%)"), Some(0x009900));
    assert_eq!(rgb("oklch(100% 0 0)"), Some(0xffffff));
    assert_eq!(rgb("color-mix(in srgb, #ff0000 25%, #0000ff)"), Some(0x4000bf));
    let soft = color("color-mix(in oklch, #ff0000 14%, transparent)", false, 0).unwrap();
    assert!((soft.a - 0.14).abs() < 1e-9);
    assert_eq!(soft.rgb(), 0xff0000);
    assert_eq!(rgb("currentcolor"), None);
}

#[test]
fn the_themes_of_kakiume_or_of_all_apps_apply_in_the_list_order() {
    let shared = std::env::temp_dir().join(format!("kakiume-theme-{}", std::process::id()));
    fs::create_dir_all(shared.join("themes")).unwrap();
    let write = |name: &str, text: &str| fs::write(shared.join(name), text).unwrap();
    write("themes/a.css", ":root[data-app] { --accent: #aa0000 }");
    write("themes/b.css", ":root[data-app] { --accent: #00bb00 }");

    assert!(applied(&shared).is_empty());
    assert!(load(&shared).is_designed());
    write("settings.jsonc", "// mine\n{ \"themes\": [\"a\", \"b\"], \"theme\": \"b\", \"order\": [\"b\", \"a\"], }");
    assert_eq!(applied(&shared), ["b", "a"]);
    assert_eq!(load(&shared).theme.light.accent, given(0xaa0000));
    // Kakiume's own; a name without a file, and one which is not a file's name
    write("settings.jsonc", r#"{"themes":["a"],"apps":{"kakiume":"b"},"appThemes":{"kakiume":["gone","../x","b"]}}"#);
    assert_eq!(applied(&shared), ["b", "gone"]);
    assert_eq!(load(&shared).theme.light.accent, given(0x00bb00));
    // Off for Kakiume
    write("settings.jsonc", r#"{"themes":["a"],"theme":"a","apps":{"kakiume":""},"appThemes":{"kakiume":[]}}"#);
    assert!(load(&shared).is_designed());
    write("settings.jsonc", "{ broken");
    assert!(load(&shared).is_designed());
    let _ = fs::remove_dir_all(&shared);
}

#[test]
fn the_window_part_is_for_the_window_alone() {
    let window = of(&[":root[data-app=\"kakiume\"] [data-part=\"candidate-window\"] { --accent: light-dark(#123456, #654321); }"]);
    assert_eq!(window.theme.light.accent, given(0x123456));
    assert_eq!(window.theme.dark.accent, given(0x654321));

    // What is said for the window wins there, whatever comes later or says `!important` of the root element
    let both = of(&[
        "[data-part=candidate-window] { --accent: #010203 }",
        ":root[data-app] { --accent: #040506 !important; --radius: 4px }",
    ]);
    assert_eq!(both.theme.light.accent, given(0x010203));
    assert_eq!(both.theme.radius, 4);

    // A variable others follow changes them there as it does for the root element
    let grey = of(&[":root[data-app] [data-part='candidate-window'] { --chroma: 0; --chroma-accent: 0; }"]);
    assert_eq!(grey.theme.light, of(&[":root[data-app] { --chroma: 0; --chroma-accent: 0; }"]).theme.light);
    assert_ne!(grey.theme.light.back, 0);

    let dark = of(&[":root[data-theme='dark'] [data-part='candidate-window'] { --accent: #123456 }"]);
    assert_eq!((dark.theme.light.accent, dark.theme.dark.accent), (0, given(0x123456)));

    // Another app's, another part, and what is not the part itself
    for css in [
        ":root[data-app='disnans'] [data-part='candidate-window'] { --accent: red }",
        "[data-part='sidebar'] { --accent: red }",
        ":root[data-part='candidate-window'] { --accent: red }",
        "[data-part='candidate-window'] .row { --accent: red }",
    ] {
        assert!(of(&[css]).is_designed(), "{css}");
    }
}

#[test]
fn the_check_says_what_each_theme_changes() {
    let shared = std::env::temp_dir().join(format!("kakiume-reach-{}", std::process::id()));
    fs::create_dir_all(shared.join("themes")).unwrap();
    let write = |name: &str, text: &str| fs::write(shared.join(name), text).unwrap();
    write("themes/window.css", ":root[data-app=kakiume] [data-part=candidate-window] { --accent: #111111 }");
    write("themes/kakiume.css", ":root[data-app='kakiume'] { --accent: #222222 }");
    write("themes/every.css", "@media (prefers-color-scheme: dark) { :root[data-app] { --accent: #333333 } }");
    write("themes/screen.css", ":root[data-app='kakiume'] .btn { color: red }");
    write("themes/other.css", ":root[data-app='disnans'] { --accent: #444444 }");

    write(
        "settings.jsonc",
        r#"{"apps":{"kakiume":"gone"},"appThemes":{"kakiume":["window","kakiume","every","screen","other","gone"]},
            "order":["window","kakiume","every","screen","other","gone"]}"#,
    );
    assert_eq!(
        reaches_of(&shared),
        [
            "window (on for: kakiume): changes the candidate window only",
            "kakiume (on for: kakiume): changes the candidate window and the Kakiume tool",
            "every (on for: kakiume): changes the candidate window and the Kakiume tool",
            "screen (on for: kakiume): changes the Kakiume tool",
            "other (on for: kakiume): changes nothing in Kakiume",
            "gone: no file",
        ]
    );
    // On for all apps, what is not for Kakiume alone shows in the other apps too
    write(
        "settings.jsonc",
        r#"{"themes":["window","kakiume","every","other"],"order":["window","kakiume","every","other"],
            "apps":{"disnans":"kakiume","hastrok":""},"appThemes":{"disnans":["window","kakiume"],"hastrok":[]}}"#,
    );
    assert_eq!(
        reaches_of(&shared),
        [
            "window (on for: all apps except hastrok): changes the candidate window only",
            "kakiume (on for: all apps except hastrok): changes the candidate window and the Kakiume tool",
            "every (on for: all apps except disnans, hastrok): changes the candidate window, the Kakiume tool and other apps",
            "other (on for: all apps except disnans, hastrok): changes other apps",
        ]
    );
    let _ = fs::remove_dir_all(&shared);
}
