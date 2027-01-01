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

fn is_designed(look: &Look) -> bool {
    look.theme.light == KakiumeSharedColors::default()
        && look.theme.dark == KakiumeSharedColors::default()
        && look.theme.radius == -1
        && look.theme.radius_small == -1
        && font(look).is_empty()
}

#[test]
fn without_a_theme_nothing_is_given() {
    assert!(is_designed(&of(&[])));
    assert!(is_designed(&of(&["", "/* nothing */ :root[data-app] { }"])));
    // What leaves the values as they are is not given either.
    assert!(is_designed(&of(&[":root[data-app] { --hue: 8; --radius: 10px; }"])));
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
fn the_report_names_what_each_part_takes() {
    let shared = std::env::temp_dir().join(format!("kakiume-report-{}", std::process::id()));
    fs::create_dir_all(shared.join("themes")).unwrap();
    let part = |report: &str, name: &str| -> Vec<String> {
        let line = report.lines().find(|line| line.starts_with(name)).unwrap();
        line[name.len()..].split_whitespace().map(str::to_owned).collect()
    };

    let report = report_of(&shared);
    assert!(report.contains("themes in use: none"), "{report}");
    assert_eq!(part(&report, "window background"), ["default", "default", "--bg,", "--surface"]);

    // A misspelled function: the value cannot be read, so the window stays as designed there.
    let css = ":root[data-app] { --bg: lihgt-dark(#fff, #000); --accent: light-dark(#123456, #654321); --radius: 4px }";
    fs::write(shared.join("themes/a.css"), css).unwrap();
    fs::write(shared.join("settings.jsonc"), r#"{"themes":["a","gone"]}"#).unwrap();
    let report = report_of(&shared);
    assert!(report.contains("themes in use: a, gone (no file)"), "{report}");
    assert_eq!(part(&report, "window background")[0], "default");
    assert_eq!(part(&report, "mode name, selection bar"), ["#123456", "#654321", "--accent"]);
    assert_eq!(part(&report, "window corners"), ["4px", "--radius"]);
    assert_eq!(part(&report, "font"), ["default", "--font"]);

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
    assert!(is_designed(&load(&shared)));
    write("settings.jsonc", "// mine\n{ \"themes\": [\"a\", \"b\"], \"theme\": \"b\", \"order\": [\"b\", \"a\"], }");
    assert_eq!(applied(&shared), ["b", "a"]);
    assert_eq!(load(&shared).theme.light.accent, given(0xaa0000));
    // Kakiume's own; a name without a file, and one which is not a file's name
    write("settings.jsonc", r#"{"themes":["a"],"apps":{"kakiume":"b"},"appThemes":{"kakiume":["gone","../x","b"]}}"#);
    assert_eq!(applied(&shared), ["b", "gone"]);
    assert_eq!(load(&shared).theme.light.accent, given(0x00bb00));
    // Off for Kakiume
    write("settings.jsonc", r#"{"themes":["a"],"theme":"a","apps":{"kakiume":""},"appThemes":{"kakiume":[]}}"#);
    assert!(is_designed(&load(&shared)));
    write("settings.jsonc", "{ broken");
    assert!(is_designed(&load(&shared)));
    let _ = fs::remove_dir_all(&shared);
}
