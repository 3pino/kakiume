use kakiume_core::Dictionary;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: 3pino-works kakiume check [--settings <settings.jsonc>]
       3pino-works kakiume commands
       3pino-works kakiume default-bindings
       3pino-works kakiume guide [<topic>]
       3pino-works kakiume compile <UTF-8 IPADIC directory> <output.kdict>
       3pino-works kakiume compile-mozc <Mozc dictionary_oss directory> [matching segmenter.dat] <output.kdict>
       3pino-works kakiume compile-tsv <base.kdict | Mozc dictionary_oss directory> <output.kdict> <tsv>...
       3pino-works kakiume add-pos <dictionary.kdict> <Mozc id.def | UTF-8 IPADIC directory> <output.kdict>
       3pino-works kakiume query <dictionary.kdict> <hiragana reading>
       3pino-works kakiume words <dictionary.kdict> <hiragana reading>
       3pino-works kakiume query-boundary <dictionary.kdict> <hiragana reading> <split character offset>
Guide for AI and scripts: 3pino-works kakiume guide";

/// docs/<topic>.md, as `guide <topic>` prints it. A test holds the list to the folder.
macro_rules! topics {
    ($($name:literal),*) => {
        [$(($name, include_str!(concat!("../../../docs/", $name, ".md")))),*]
    };
}
const TOPICS: [(&str, &str); 12] = topics!(
    "configuration", "keyevent", "key-names", "romaji", "symbols", "modes", "tool", "mejiro", "zenz", "windows",
    "fcitx5", "debugging"
);
const GUIDE: &str = include_str!("guide.txt");
/// `guide theme`: the one topic which is no document of docs/.
const THEME_GUIDE: &str = include_str!("guide_theme.txt");
/// `{programs}` of the guide, where `3pino-works` does not run the programs.
const PROGRAMS: &str = "Where the programs are
  Linux:   kakiume-dict and kakiume-preview in /usr/bin (.deb) or ~/.local/bin (tar.gz)
  Windows: C:\\Program Files\\kakiume-tool\\x64\\kakiume-dict.exe and kakiume-preview.exe (or x64\\ of the zip)

";

/// What `guide` prints; `pinohub` says whether `3pino-works` runs the programs.
fn guide_text(topic: Option<&str>, pinohub: bool) -> Result<String, String> {
    let names: Vec<&str> = std::iter::once("theme").chain(TOPICS.iter().map(|(name, _)| *name)).collect();
    let named = |text: &str| if pinohub { text.to_owned() } else { kakiume_core::own_names(text) };
    Ok(match topic {
        None => {
            let programs = if pinohub { "" } else { PROGRAMS };
            let text = named(GUIDE).replace("{programs}", programs);
            let topics = named("Topics (3pino-works kakiume guide <topic>)");
            format!("{text}\n{topics}: {}", names.join(", "))
        }
        Some("theme") => named(THEME_GUIDE),
        Some(topic) => {
            let (_, text) = TOPICS
                .iter()
                .find(|(name, _)| *name == topic)
                .ok_or_else(|| format!("no topic {topic:?}; topics: {}", names.join(", ")))?;
            named(text)
        }
    })
}

fn guide(topic: Option<&str>) -> Result<(), String> {
    println!("{}", guide_text(topic, kakiume_core::pinohub_commands())?);
    Ok(())
}

fn check(settings: Option<PathBuf>) -> Result<(), String> {
    let settings = match settings {
        Some(path) => path,
        None => kakiume_core::default_path()?,
    };
    kakiume_core::diag::mute();
    let report = kakiume_core::check_all(&settings);
    println!("settings: {}", settings.display());
    for (setting, file) in &report.files {
        println!("  {setting:<9}{}", file.display());
    }
    for theme in kakiume_core::theme_reaches() {
        println!("theme {theme}");
    }
    for warning in &report.warnings {
        println!("warning: {warning}");
    }
    for error in &report.errors {
        println!("error: {error}");
    }
    match report.errors.len() {
        0 => println!("ok"),
        errors => return Err(format!("{errors} error(s)")),
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [_, "--help" | "-h" | "help"] => println!("{}", kakiume_core::runnable(USAGE)),
        [_, "check"] => check(None)?,
        [_, "check", "--settings", path] => check(Some(path.into()))?,
        [_, "commands"] => println!("{}\nmode:<name>\nmode_once:<name>", kakiume_core::command_names().join("\n")),
        // The starting text of a bindings.tsv: one replaces all assignments.
        [_, "default-bindings"] => print!("{}", kakiume_core::default_bindings()),
        [_, "guide"] => guide(None)?,
        [_, "guide", topic] => guide(Some(topic))?,
        [_, "compile", source, target] => {
            let dictionary = Dictionary::load_ipadic(Path::new(source))?;
            dictionary.write_compiled(Path::new(target))?;
            println!("compiled: {target}");
        }
        [_, "compile-mozc", source, target] => {
            let dictionary = Dictionary::load_mozc_oss(Path::new(source))?;
            dictionary.write_compiled(Path::new(target))?;
            println!("compiled: {target}");
        }
        [_, "compile-mozc", source, segmenter, target] => {
            let dictionary = Dictionary::load_mozc_oss_with_segmenter(Path::new(source), Path::new(segmenter))?;
            dictionary.write_compiled(Path::new(target))?;
            println!("compiled with segmenter: {target}");
        }
        [_, "compile-tsv", base, target, tsvs @ ..] if !tsvs.is_empty() => {
            let base_path = Path::new(base);
            let base_dict = if base_path.is_dir() {
                Dictionary::load_mozc_oss(base_path)?
            } else {
                Dictionary::load_compiled(base_path)?
            };
            let tsv_paths: Vec<&Path> = tsvs.iter().map(Path::new).collect();
            let dictionary = Dictionary::from_mozc_tsv(&base_dict, &tsv_paths)?;
            dictionary.write_compiled(Path::new(target))?;
            println!("compiled TSV dictionary: {target}");
        }
        [_, "add-pos", path, source, target] => {
            // Older .kdict files lack the part-of-speech table user words need.
            let mut dictionary = Dictionary::load_compiled(Path::new(path))?;
            dictionary.add_pos(Path::new(source))?;
            dictionary.write_compiled(Path::new(target))?;
            println!("added part-of-speech table: {target}");
        }
        [_, "query", path, reading] => {
            let dictionary = Dictionary::load_compiled(Path::new(path))?;
            for (i, candidate) in dictionary.candidates(reading, 9).iter().enumerate() {
                println!("{}. {candidate}", i + 1);
            }
        }
        [_, "words", path, reading] => {
            let dictionary = Dictionary::load_compiled(Path::new(path))?;
            for (surface, left, right, cost) in dictionary.words_of(reading) {
                println!("{surface}\t{left}\t{right}\t{cost}");
            }
        }
        [_, "query-boundary", path, reading, split] => {
            let split = split.parse::<usize>().map_err(|_| "split must be a character offset")?;
            if split == 0 || split >= reading.chars().count() {
                return Err("split must lie inside the reading".into());
            }
            let dictionary = Dictionary::load_compiled(Path::new(path))?;
            for (i, candidate) in dictionary.candidates_with_boundary(reading, 9, split).iter().enumerate() {
                println!("{}. {candidate}", i + 1);
            }
        }
        _ => return Err(kakiume_core::runnable(USAGE)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command of the guide and its topics is written as `3pino-works` runs it, and is given by the programs'
    /// own names where `3pino-works` does not.
    #[test]
    fn the_guide_names_the_programs_as_they_can_be_run() {
        let pinohub = guide_text(None, true).unwrap();
        assert!(!pinohub.contains("Where the programs are") && !pinohub.contains("{programs}"), "{pinohub}");
        // Which themes are on is written by a command, not by hand
        assert!(!pinohub.contains(r#"{"themes""#), "{pinohub}");
        for command in ["check", "guide theme", "guide <topic>"] {
            let command = format!("3pino-works kakiume {command}");
            assert!(pinohub.contains(&command), "{command}");
        }
        let theme = guide_text(Some("theme"), true).unwrap();
        for command in ["kakiume preview --values", "kakiume preview -o light.png --dark-out dark.png", "kakiume check"] {
            assert!(theme.contains(&format!("3pino-works {command}")), "{command}");
        }
        assert!(theme.contains("3pino-works theme on <name> --app kakiume") && !theme.contains("appThemes"), "{theme}");
        let topics = std::iter::once("theme").chain(TOPICS.iter().map(|(name, _)| *name)).map(Some);
        for topic in std::iter::once(None).chain(topics) {
            let text = guide_text(topic, true).unwrap();
            // The programs' own names are for the line which says what to run without Pinohub
            for line in text.lines().filter(|line| line.contains("kakiume-dict") || line.contains("kakiume-preview")) {
                assert!(line.contains("Pinohub"), "{topic:?}: {line}");
            }
            assert!(!guide_text(topic, false).unwrap().contains("3pino-works kakiume"), "{topic:?}");
        }
        let own = guide_text(None, false).unwrap();
        assert!(own.contains("Where the programs are") && own.contains("`kakiume-dict check`"), "{own}");
        assert!(!own.contains("{programs}"), "{own}");
    }

    #[test]
    fn every_document_is_a_topic() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
        let mut names: Vec<String> = std::fs::read_dir(docs)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let mut topics: Vec<&str> = TOPICS.iter().map(|(name, _)| *name).collect();
        topics.sort_unstable();
        assert_eq!(topics, names);
    }
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
