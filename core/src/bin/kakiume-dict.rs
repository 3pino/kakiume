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
        [_, "query", path, reading] => {
            let dictionary = Dictionary::load_compiled(Path::new(path))?;
            for (i, candidate) in dictionary.candidates(reading, 9).iter().enumerate() {
                println!("{}. {candidate}", i + 1);
            }
        }
        _ => return Err("usage: kakiume-dict compile <UTF-8 IPADIC directory> <output.kdict>\n       kakiume-dict compile-mozc <Mozc dictionary_oss directory> [matching segmenter.dat] <output.kdict>\n       kakiume-dict query <dictionary.kdict> <hiragana reading>".into()),
    }
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
