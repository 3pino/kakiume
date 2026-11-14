//! egui's bundled fonts have no Japanese glyphs: add an OS font as fallback.
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

fn candidates() -> Vec<(PathBuf, u32)> {
    let mut result = Vec::new();
    if cfg!(windows) {
        let fonts = std::env::var_os("WINDIR")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
            .join("Fonts");
        for name in ["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"] {
            result.push((fonts.join(name), 0));
        }
        return result;
    }
    for path in [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
    ] {
        result.push((PathBuf::from(path), 0));
    }
    // Whatever fontconfig knows that covers Japanese.
    if let Ok(output) = std::process::Command::new("fc-match")
        .args([
            "-s",
            "-f",
            "%{file}\t%{index}\t%{lang}\n",
            "sans-serif:lang=ja",
        ])
        .output()
    {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let mut fields = line.split('\t');
            let (Some(file), Some(index), Some(langs)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if langs.split('|').any(|lang| lang == "ja") {
                result.push((PathBuf::from(file), index.parse().unwrap_or(0)));
            }
        }
    }
    result
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let found = candidates()
        .into_iter()
        .find_map(|(path, index)| std::fs::read(path).ok().map(|data| (data, index)));
    if let Some((data, index)) = found {
        let mut font = egui::FontData::from_owned(data);
        font.index = index;
        fonts.font_data.insert("japanese".into(), Arc::new(font));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("japanese".into());
        }
    } else {
        eprintln!("kakiume-tool: no Japanese font found");
    }
    ctx.set_fonts(fonts);
}
