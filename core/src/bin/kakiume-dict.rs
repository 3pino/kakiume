use kakiume_core::Dictionary;
use std::path::Path;

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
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
        _ => return Err("usage: kakiume-dict compile <UTF-8 IPADIC directory> <output.kdict>\n       kakiume-dict compile-mozc <Mozc dictionary_oss directory> [matching segmenter.dat] <output.kdict>\n       kakiume-dict compile-tsv <base.kdict | Mozc dictionary_oss directory> <output.kdict> <tsv>...\n       kakiume-dict add-pos <dictionary.kdict> <Mozc id.def | UTF-8 IPADIC directory> <output.kdict>\n       kakiume-dict query <dictionary.kdict> <hiragana reading>\n       kakiume-dict words <dictionary.kdict> <hiragana reading>\n       kakiume-dict query-boundary <dictionary.kdict> <hiragana reading> <split character offset>".into()),
    }
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
