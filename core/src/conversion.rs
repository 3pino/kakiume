//! MeCab IPADIC CSV + matrix.def reader and reading-based Viterbi search.
//! The index is shared between input contexts; no platform APIs are used here.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
struct Word {
    surface: String,
    left: usize,
    right: usize,
    cost: i32,
}

#[derive(Debug, Default)]
pub struct Dictionary {
    words: HashMap<String, Vec<Word>>,
    matrix: Vec<i16>,
    left_count: usize,
    max_reading: usize,
}

fn csv_fields(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    let mut closed = false;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                    closed = true;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' if field.is_empty() && !closed => quoted = true,
                ',' => {
                    fields.push(std::mem::take(&mut field));
                    closed = false;
                }
                '\r' if chars.peek().is_none() => (),
                '"' => return Err("unexpected quote in CSV".into()),
                _ if closed => return Err("characters after CSV quote".into()),
                _ => field.push(ch),
            }
        }
    }
    if quoted {
        return Err("unterminated CSV quote".into());
    }
    fields.push(field);
    Ok(fields)
}

// IPADIC readings are katakana; convert only the katakana syllabary, not punctuation.
fn hiragana(reading: &str) -> String {
    reading
        .chars()
        .map(|c| {
            if ('ァ'..='ヶ').contains(&c) {
                char::from_u32(c as u32 - 0x60).unwrap()
            } else {
                c
            }
        })
        .collect()
}

impl Dictionary {
    pub fn load_ipadic(dir: &Path) -> Result<Self, String> {
        let matrix_path = dir.join("matrix.def");
        let matrix_source = fs::read_to_string(&matrix_path)
            .map_err(|e| format!("{}: {e} (UTF-8 matrix.def required)", matrix_path.display()))?;
        let mut lines = matrix_source
            .lines()
            .filter(|s| !s.trim().is_empty() && !s.starts_with('#'));
        let header = lines.next().ok_or("matrix.def: missing dimensions")?;
        let dims: Vec<_> = header.split_whitespace().collect();
        if dims.len() != 2 {
            return Err("matrix.def: expected left/right dimensions".into());
        }
        let left_count = dims[0]
            .parse::<usize>()
            .map_err(|_| "matrix.def: invalid left count")?;
        let right_count = dims[1]
            .parse::<usize>()
            .map_err(|_| "matrix.def: invalid right count")?;
        let total = left_count
            .checked_mul(right_count)
            .ok_or("matrix.def: dimensions overflow")?;
        if total == 0 || total > 10_000_000 {
            return Err("matrix.def: invalid dimensions".into());
        }
        let mut matrix = vec![0i16; total];
        let mut seen = vec![false; total];
        for line in lines {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() != 3 {
                return Err(format!("matrix.def: invalid line {line:?}"));
            }
            let left = fields[0]
                .parse::<usize>()
                .map_err(|_| "matrix.def: invalid left id")?;
            let right = fields[1]
                .parse::<usize>()
                .map_err(|_| "matrix.def: invalid right id")?;
            let cost = fields[2]
                .parse::<i16>()
                .map_err(|_| "matrix.def: invalid cost")?;
            if left >= left_count || right >= right_count {
                return Err("matrix.def: context id out of range".into());
            }
            let index = right * left_count + left;
            if seen[index] {
                return Err("matrix.def: duplicate connection".into());
            }
            matrix[index] = cost;
            seen[index] = true;
        }
        if seen.iter().any(|&v| !v) {
            return Err("matrix.def: incomplete connection matrix".into());
        }
        let mut dictionary = Self {
            words: HashMap::new(),
            matrix,
            left_count,
            max_reading: 0,
        };
        let mut files: Vec<_> = fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|s| s == "csv"))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(format!("{}: no IPADIC CSV files", dir.display()));
        }
        for file in files {
            let source = fs::read_to_string(&file).map_err(|e| {
                format!(
                    "{}: {e} (convert EUC-JP CSV to UTF-8 first)",
                    file.display()
                )
            })?;
            for (number, line) in source.lines().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let fields = csv_fields(line)
                    .map_err(|e| format!("{}:{}: {e}", file.display(), number + 1))?;
                if fields.len() != 13 {
                    return Err(format!(
                        "{}:{}: expected 13 IPADIC CSV fields",
                        file.display(),
                        number + 1
                    ));
                }
                let left = fields[1]
                    .parse::<usize>()
                    .map_err(|_| format!("{}:{}: invalid left id", file.display(), number + 1))?;
                let right = fields[2]
                    .parse::<usize>()
                    .map_err(|_| format!("{}:{}: invalid right id", file.display(), number + 1))?;
                let cost = fields[3]
                    .parse::<i32>()
                    .map_err(|_| format!("{}:{}: invalid word cost", file.display(), number + 1))?;
                if left >= left_count || right >= right_count {
                    return Err(format!(
                        "{}:{}: context id out of range",
                        file.display(),
                        number + 1
                    ));
                }
                if fields[11] == "*" || fields[11].is_empty() || fields[0].is_empty() {
                    continue;
                }
                let reading = hiragana(&fields[11]);
                dictionary.max_reading = dictionary.max_reading.max(reading.len());
                dictionary.words.entry(reading).or_default().push(Word {
                    surface: fields[0].clone(),
                    left,
                    right,
                    cost,
                });
            }
        }
        Ok(dictionary)
    }

    pub fn candidates(&self, reading: &str, limit: usize) -> Vec<String> {
        #[derive(Clone)]
        struct Path {
            text: String,
            right: usize,
            cost: i64,
        }
        if reading.is_empty() {
            return Vec::new();
        }
        let mut positions: Vec<usize> = reading.char_indices().map(|(i, _)| i).collect();
        positions.push(reading.len());
        let mut paths: HashMap<usize, Vec<Path>> = HashMap::new();
        paths.insert(
            0,
            vec![Path {
                text: String::new(),
                right: 0,
                cost: 0,
            }],
        );
        for (index, &start) in positions.iter().enumerate().take(positions.len() - 1) {
            let Some(previous) = paths.get(&start).cloned() else {
                continue;
            };
            let mut matched = false;
            for &end in positions.iter().skip(index + 1) {
                if end - start > self.max_reading {
                    break;
                }
                let Some(words) = self.words.get(&reading[start..end]) else {
                    continue;
                };
                matched = true;
                let next = paths.entry(end).or_default();
                for word in words {
                    for old in &previous {
                        let mut text = old.text.clone();
                        text.push_str(&word.surface);
                        next.push(Path {
                            text,
                            right: word.right,
                            cost: old.cost
                                + i64::from(word.cost)
                                + i64::from(self.matrix[old.right * self.left_count + word.left]),
                        });
                    }
                }
                // Keep several alternatives per right-context ID; pruning only by text would
                // lose paths whose different context costs matter to the next word.
                next.sort_by_key(|p| p.cost);
                let mut counts = HashMap::new();
                next.retain(|p| {
                    let count = counts.entry(p.right).or_insert(0usize);
                    *count += 1;
                    *count <= limit
                });
            }
            if !matched {
                let end = positions[index + 1];
                let next = paths.entry(end).or_default();
                for old in &previous {
                    let mut text = old.text.clone();
                    text.push_str(&reading[start..end]);
                    next.push(Path {
                        text,
                        right: 0,
                        cost: old.cost + 10_000,
                    });
                }
                next.sort_by_key(|p| p.cost);
                next.truncate(limit);
            }
        }
        let mut complete = paths.remove(&reading.len()).unwrap_or_default();
        complete.sort_by_key(|p| p.cost);
        let mut result = Vec::new();
        let mut unique = HashSet::new();
        for path in complete {
            if unique.insert(path.text.clone()) {
                result.push(path.text);
            }
            if result.len() >= limit.saturating_sub(1) {
                break;
            }
        }
        if unique.insert(reading.to_owned()) {
            result.push(reading.to_owned());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_and_rank() {
        let dir = std::env::temp_dir().join(format!("kakiume-ipadic-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("matrix.def"),
            "2 2\n0 0 0\n1 0 -10\n0 1 5\n1 1 0\n",
        )
        .unwrap();
        fs::write(dir.join("noun.csv"),
            "漢字,1,1,10,名詞,一般,*,*,*,*,漢字,カンジ,カンジ\n感じ,1,1,20,名詞,一般,*,*,*,*,感じ,カンジ,カンジ\n文,1,1,1,名詞,一般,*,*,*,*,文,ブン,ブン\n").unwrap();
        let dictionary = Dictionary::load_ipadic(&dir).unwrap();
        assert_eq!(
            dictionary.candidates("かんじ", 9),
            vec!["漢字", "感じ", "かんじ"]
        );
        assert_eq!(
            dictionary.candidates("かんじぶん", 9).first().unwrap(),
            "漢字文"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
