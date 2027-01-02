use kakiume_core::Dictionary;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: kakiume-dict check [--settings <settings.jsonc>]
       kakiume-dict commands
       kakiume-dict default-bindings
       kakiume-dict guide [<topic>]
       kakiume-dict compile <UTF-8 IPADIC directory> <output.kdict>
       kakiume-dict compile-mozc <Mozc dictionary_oss directory> [matching segmenter.dat] <output.kdict>
       kakiume-dict compile-tsv <base.kdict | Mozc dictionary_oss directory> <output.kdict> <tsv>...
       kakiume-dict add-pos <dictionary.kdict> <Mozc id.def | UTF-8 IPADIC directory> <output.kdict>
       kakiume-dict query <dictionary.kdict> <hiragana reading>
       kakiume-dict words <dictionary.kdict> <hiragana reading>
       kakiume-dict query-boundary <dictionary.kdict> <hiragana reading> <split character offset>
Guide for AI and scripts: kakiume-dict guide";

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

fn guide(topic: Option<&str>) -> Result<(), String> {
    let names: Vec<&str> = TOPICS.iter().map(|(name, _)| *name).collect();
    match topic {
        None => println!("{GUIDE}\nTopics (kakiume-dict guide <topic>): {}", names.join(", ")),
        Some(topic) => {
            let (_, text) = TOPICS
                .iter()
                .find(|(name, _)| *name == topic)
                .ok_or_else(|| format!("no topic {topic:?}; topics: {}", names.join(", ")))?;
            println!("{text}");
        }
    }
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
        [_, "--help" | "-h" | "help"] => println!("{USAGE}"),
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
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
