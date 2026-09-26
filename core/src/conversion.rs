//! MeCab IPADIC CSV + matrix.def reader and reading-based Viterbi search.
//! The index is shared between input contexts; no platform APIs are used here.
use crate::segmenter::Segmenter;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Debug, Clone)]
struct Word {
    surface: String,
    left: usize,
    right: usize,
    cost: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Model {
    #[default]
    Ipadic,
    Mozc,
}

#[derive(Debug, Default)]
pub struct Dictionary {
    model: Model,
    segmenter: Option<Segmenter>,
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
    /// Mozc OSS sources: dictionary00..09.txt + connection_single_column.txt + id.def.
    /// IDs and costs belong to the same Mozc model; never combine them with IPADIC IDs.
    pub fn load_mozc_oss_with_segmenter(dir: &Path, segmenter: &Path) -> Result<Self, String> {
        let mut dictionary = Self::load_mozc_oss(dir)?;
        let raw = fs::read(segmenter).map_err(|e| format!("{}: {e}", segmenter.display()))?;
        dictionary.segmenter = Some(
            Segmenter::parse(raw, dictionary.left_count)
                .map_err(|e| format!("{}: {e}", segmenter.display()))?,
        );
        Ok(dictionary)
    }

    pub fn load_mozc_oss(dir: &Path) -> Result<Self, String> {
        let ids = fs::read_to_string(dir.join("id.def"))
            .map_err(|e| format!("{}: {e}", dir.join("id.def").display()))?;
        let size = ids
            .lines()
            .enumerate()
            .try_fold(0usize, |count, (index, line)| {
                let id = line
                    .split_whitespace()
                    .next()
                    .ok_or("id.def: empty entry")?
                    .parse::<usize>()
                    .map_err(|_| "id.def: invalid ID")?;
                if index != id {
                    return Err("id.def: IDs must be consecutive");
                }
                Ok(count + 1)
            })?;
        if size == 0 || size > 10_000 || size > u16::MAX as usize {
            return Err("id.def: invalid number of IDs".into());
        }
        let matrix_path = dir.join("connection_single_column.txt");
        let matrix_file =
            fs::File::open(&matrix_path).map_err(|e| format!("{}: {e}", matrix_path.display()))?;
        let mut lines = BufReader::new(matrix_file).lines();
        let header = lines
            .next()
            .ok_or("connection_single_column.txt: missing header")?
            .map_err(|e| e.to_string())?;
        if header.trim() != size.to_string() {
            return Err("Mozc connection matrix and id.def size mismatch".into());
        }
        let mut matrix = Vec::with_capacity(size * size);
        for line in lines {
            let line = line.map_err(|e| format!("{}: {e}", matrix_path.display()))?;
            if matrix.len() == size * size {
                return Err("Mozc connection matrix has extra costs".into());
            }
            matrix.push(
                line.trim()
                    .parse::<i16>()
                    .map_err(|_| "Mozc connection cost outside i16 range")?,
            );
        }
        if matrix.len() != size * size {
            return Err("Mozc connection matrix is incomplete".into());
        }
        let mut dictionary = Self {
            model: Model::Mozc,
            segmenter: None,
            words: HashMap::new(),
            matrix,
            left_count: size,
            max_reading: 0,
        };
        for index in 0..10 {
            let path = dir.join(format!("dictionary{index:02}.txt"));
            let file = fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            for (number, line) in BufReader::new(file).lines().enumerate() {
                let line = line.map_err(|e| format!("{}: {e}", path.display()))?;
                let fields: Vec<_> = line.split('\t').collect();
                if fields.len() != 5 && !(fields.len() == 6 && fields[5] == "SPELLING_CORRECTION") {
                    return Err(format!(
                        "{}:{}: invalid Mozc dictionary row",
                        path.display(),
                        number + 1
                    ));
                }
                if fields.len() == 6 {
                    continue;
                } // Mozc marks these as spelling suggestions.
                let left = fields[1]
                    .parse::<usize>()
                    .map_err(|_| format!("{}:{}: invalid left ID", path.display(), number + 1))?;
                let right = fields[2]
                    .parse::<usize>()
                    .map_err(|_| format!("{}:{}: invalid right ID", path.display(), number + 1))?;
                let cost = fields[3]
                    .parse::<i32>()
                    .map_err(|_| format!("{}:{}: invalid cost", path.display(), number + 1))?;
                if fields[0].is_empty() || fields[4].is_empty() || left >= size || right >= size {
                    return Err(format!(
                        "{}:{}: invalid Mozc token",
                        path.display(),
                        number + 1
                    ));
                }
                dictionary.max_reading = dictionary.max_reading.max(fields[0].len());
                dictionary
                    .words
                    .entry(fields[0].into())
                    .or_default()
                    .push(Word {
                        surface: fields[4].into(),
                        left,
                        right,
                        cost,
                    });
            }
        }
        Ok(dictionary)
    }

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
            model: Model::Ipadic,
            segmenter: None,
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
                        let mut cost = old.cost
                            + i64::from(word.cost)
                            + i64::from(self.matrix[old.right * self.left_count + word.left]);
                        if let Some(segmenter) = &self.segmenter {
                            if old.right == 0 {
                                cost += segmenter.prefix(word.left);
                            } else if segmenter.boundary(old.right, word.left) {
                                cost += segmenter.suffix(old.right) + segmenter.prefix(word.left);
                            }
                        }
                        next.push(Path {
                            text,
                            right: word.right,
                            cost,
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
        // The BOS context is ID 0; include the transition into EOS (left ID 0).
        complete.sort_by_key(|p| {
            p.cost
                + i64::from(self.matrix[p.right * self.left_count])
                + self.segmenter.as_ref().map_or(0, |s| s.suffix(p.right))
        });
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

// Portable, versioned format: magic, version, model, dimensions, word count,
// matrix (LE i16), sorted UTF-8 reading groups, then (left, right, cost, surface).
// v3 appends an optional Mozc segmenter; v1/v2 remain readable.
// Never deserialize native Rust layouts or trust sizes from the file.
const MAGIC: &[u8; 8] = b"KAKIDIC\0";
const VERSION: u32 = 3;
const MAX_FILE: u64 = 256 * 1024 * 1024;
const MAX_WORDS: u32 = 2_000_000;

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or("dictionary offset overflow")?;
        let slice = self
            .bytes
            .get(self.offset..end)
            .ok_or("truncated dictionary")?;
        self.offset = end;
        Ok(slice)
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len == 0 || len > 4096 {
            return Err("invalid dictionary string length".into());
        }
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| "invalid dictionary UTF-8".into())
    }
}
fn put_text(bytes: &mut Vec<u8>, text: &str) -> Result<(), String> {
    let len = u32::try_from(text.len()).map_err(|_| "dictionary text too long")?;
    if len == 0 || len > 4096 {
        return Err("invalid dictionary string length".into());
    }
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
    Ok(())
}

impl Dictionary {
    pub fn write_compiled(&self, path: &Path) -> Result<(), String> {
        if self.left_count == 0
            || self.matrix.len() % self.left_count != 0
            || self.matrix.is_empty()
            || self.left_count > u16::MAX as usize
            || self.matrix.len() / self.left_count > u16::MAX as usize
        {
            return Err("invalid dictionary dimensions".into());
        }
        let right_count = self.matrix.len() / self.left_count;
        let groups = u32::try_from(self.words.len()).map_err(|_| "too many readings")?;
        let count: usize = self.words.values().map(Vec::len).sum();
        let count = u32::try_from(count).map_err(|_| "too many words")?;
        if count > MAX_WORDS {
            return Err("too many words".into());
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        for value in [
            if self.segmenter.is_some() { VERSION } else { 2 },
            match self.model {
                Model::Ipadic => 0,
                Model::Mozc => 1,
            },
            self.left_count as u32,
            right_count as u32,
            groups,
            count,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for cost in &self.matrix {
            bytes.extend_from_slice(&cost.to_le_bytes());
        }
        let mut readings: Vec<_> = self.words.iter().collect();
        readings.sort_by_key(|(reading, _)| *reading);
        for (reading, words) in readings {
            put_text(&mut bytes, reading)?;
            bytes.extend_from_slice(&(words.len() as u32).to_le_bytes());
            for word in words {
                bytes.extend_from_slice(&(word.left as u16).to_le_bytes());
                bytes.extend_from_slice(&(word.right as u16).to_le_bytes());
                bytes.extend_from_slice(&word.cost.to_le_bytes());
                put_text(&mut bytes, &word.surface)?;
            }
        }
        if let Some(segmenter) = &self.segmenter {
            let raw = segmenter.raw();
            bytes.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            bytes.extend_from_slice(raw);
        }
        if bytes.len() as u64 > MAX_FILE {
            return Err("compiled dictionary too large".into());
        }
        fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn load_compiled(path: &Path) -> Result<Self, String> {
        let size = fs::metadata(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len();
        if size > MAX_FILE {
            return Err(format!("{}: compiled dictionary too large", path.display()));
        }
        let source = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if source.len() as u64 > MAX_FILE {
            return Err("compiled dictionary too large".into());
        }
        Self::decode(&source).map_err(|e| format!("{}: {e}", path.display()))
    }
    fn decode(source: &[u8]) -> Result<Self, String> {
        let mut r = Reader {
            bytes: source,
            offset: 0,
        };
        if r.take(8)? != MAGIC {
            return Err("invalid dictionary magic".into());
        }
        let version = r.u32()?;
        let model = match version {
            1 => Model::Ipadic, // Existing IPADIC .kdict files remain usable.
            2 | VERSION => match r.u32()? {
                0 => Model::Ipadic,
                1 => Model::Mozc,
                _ => return Err("unsupported dictionary model".into()),
            },
            _ => return Err("unsupported dictionary version".into()),
        };
        let left_count = r.u32()? as usize;
        let right_count = r.u32()? as usize;
        let total = left_count
            .checked_mul(right_count)
            .ok_or("dictionary dimensions overflow")?;
        if total == 0
            || total > 10_000_000
            || left_count > u16::MAX as usize
            || right_count > u16::MAX as usize
        {
            return Err("invalid dictionary dimensions".into());
        }
        let groups = r.u32()?;
        let count = r.u32()?;
        if groups > count || count > MAX_WORDS {
            return Err("invalid dictionary word count".into());
        }
        let mut matrix = Vec::with_capacity(total);
        for _ in 0..total {
            matrix.push(r.i16()?);
        }
        let mut dictionary = Self {
            model,
            segmenter: None,
            words: HashMap::new(),
            matrix,
            left_count,
            max_reading: 0,
        };
        let mut remaining = count;
        for _ in 0..groups {
            let reading = r.text()?;
            let len = r.u32()?;
            if len == 0 || len > remaining {
                return Err("invalid dictionary group count".into());
            }
            remaining -= len;
            dictionary.max_reading = dictionary.max_reading.max(reading.len());
            let mut words = Vec::with_capacity(len as usize);
            for _ in 0..len {
                let left = r.u16()? as usize;
                let right = r.u16()? as usize;
                let cost = r.i32()?;
                if left >= left_count || right >= right_count {
                    return Err("invalid dictionary context id".into());
                }
                words.push(Word {
                    surface: r.text()?,
                    left,
                    right,
                    cost,
                });
            }
            if dictionary.words.insert(reading, words).is_some() {
                return Err("duplicate dictionary reading".into());
            }
        }
        if remaining != 0 {
            return Err("invalid dictionary word count".into());
        }
        if version == VERSION {
            if model != Model::Mozc {
                return Err("segmenter requires Mozc model".into());
            }
            let size = r.u32()? as usize;
            let raw = r.take(size)?.to_vec();
            dictionary.segmenter = Some(Segmenter::parse(raw, left_count)?);
        }
        if r.offset != source.len() {
            return Err("invalid dictionary size".into());
        }
        Ok(dictionary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mozc_source_and_eos() {
        let dir = std::env::temp_dir().join(format!("kakiume-mozc-fixture-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("id.def"),
            "0 BOS/EOS,*,*,*,*,*,*\n1 名詞,*,*,*,*,*,*\n2 名詞,*,*,*,*,*,*\n",
        )
        .unwrap();
        // Row-major by previous right ID and next left ID. EOS cost differs by right ID.
        fs::write(
            dir.join("connection_single_column.txt"),
            "3\n0\n5\n5\n30\n0\n0\n0\n0\n0\n",
        )
        .unwrap();
        fs::write(dir.join("dictionary00.txt"), "かんじ\t1\t1\t10\t漢字\nかんじ\t1\t1\t20\t感じ\nかんじ\t1\t1\t0\t誤変換\tSPELLING_CORRECTION\nきょう\t1\t1\t0\t今日\nきょう\t2\t2\t15\t京\n").unwrap();
        for index in 1..10 {
            fs::write(dir.join(format!("dictionary{index:02}.txt")), "").unwrap();
        }
        let mut dic = Dictionary::load_mozc_oss(&dir).unwrap();
        assert_eq!(dic.candidates("かんじ", 9), vec!["漢字", "感じ", "かんじ"]);
        assert_eq!(dic.candidates("きょう", 9)[0], "京"); // EOS 0 vs 30 reverses raw word cost.
        let output = dir.join("mozc.kdict");
        dic.write_compiled(&output).unwrap();
        assert_eq!(
            Dictionary::load_compiled(&output)
                .unwrap()
                .candidates("かんじ", 9),
            dic.candidates("かんじ", 9)
        );
        let mut data = b"MSGM".to_vec();
        for value in [1u32, 2, 2, 3, 3, 1, 6] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0u16, 1, 0, 0, 1, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.push(0b0000_1000); // right ID 1 / left ID 1 is a boundary.
        for value in [0u16, 0, 100, 200, 0, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        dic.segmenter = Some(Segmenter::parse(data, 3).unwrap());
        dic.write_compiled(&output).unwrap(); // v3 stores segmenter data.
        let loaded = Dictionary::load_compiled(&output).unwrap();
        assert_eq!(loaded.candidates("かんじ", 9), dic.candidates("かんじ", 9));
        let bytes = fs::read(&output).unwrap();
        assert!(Dictionary::decode(&bytes[..bytes.len() - 1]).is_err());
        fs::write(
            dir.join("connection_single_column.txt"),
            "3\n0\n5\n5\n30\n0\n0\n0\n0\n",
        )
        .unwrap();
        assert!(Dictionary::load_mozc_oss(&dir)
            .unwrap_err()
            .contains("incomplete"));
        fs::remove_dir_all(dir).unwrap();
    }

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
        let compiled = dir.join("dict.kdict");
        dictionary.write_compiled(&compiled).unwrap();
        let bytes = fs::read(&compiled).unwrap();
        dictionary.write_compiled(&compiled).unwrap();
        assert_eq!(bytes, fs::read(&compiled).unwrap()); // Reproducible across runs.
        let loaded = Dictionary::load_compiled(&compiled).unwrap();
        for reading in ["かんじ", "かんじぶん", "ないもの", ""] {
            assert_eq!(
                dictionary.candidates(reading, 9),
                loaded.candidates(reading, 9)
            );
        }
        for length in [0, 7, 8, 12, bytes.len() - 1] {
            assert!(Dictionary::decode(&bytes[..length]).is_err());
        }
        let mut corrupt = bytes;
        corrupt[8] = 99;
        assert!(Dictionary::decode(&corrupt)
            .unwrap_err()
            .contains("version"));
        let mut v1 = fs::read(&compiled).unwrap();
        v1[8..12].copy_from_slice(&1u32.to_le_bytes());
        v1.drain(12..16); // v1 had no model tag.
        assert_eq!(
            Dictionary::decode(&v1).unwrap().candidates("かんじ", 9),
            loaded.candidates("かんじ", 9)
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
