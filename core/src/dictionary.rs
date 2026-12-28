//! Offline IPADIC/Mozc dictionary import and portable .kdict serialization.
//! The shared reading-based search is implemented in search.rs.
#[path = "dictionary_extras.rs"]
mod extras;
use crate::kanji;
use crate::segmenter::Segmenter;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub(super) struct Word {
    pub(super) surface: String,
    pub(super) left: usize,
    pub(super) right: usize,
    pub(super) cost: i32,
}

enum TsvRow<'a> {
    Mozc {
        reading: &'a str,
        left: usize,
        right: usize,
        cost: i32,
        surface: &'a str,
    },
    User {
        reading: String,
        surface: &'a str,
        pos: &'a str,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Model {
    #[default]
    Ipadic,
    Mozc,
}

/// Parts of speech a user dictionary word can take, by their dictionary
/// features (IPADIC style; Mozc's id.def uses the same names).
pub(crate) const POS_FEATURES: [&[&str]; 5] = [
    &["名詞", "一般"],
    &["名詞", "固有名詞", "一般"],
    &["名詞", "固有名詞", "人名", "一般"],
    &["名詞", "固有名詞", "地域", "一般"],
    &["名詞", "サ変接続"],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ScriptFilter {
    pub(super) english: bool,
    pub(super) numbers: bool,
}

impl Default for ScriptFilter {
    fn default() -> Self {
        Self {
            english: true,
            numbers: true,
        }
    }
}

impl ScriptFilter {
    pub(super) fn allows(self, reading: &str, surface: &str) -> bool {
        keep_surface(
            !self.english && contains_latin(reading),
            !self.numbers && contains_digit(reading),
            surface,
            self.english,
            self.numbers,
        )
    }
}

#[derive(Clone, Debug)]
pub(super) struct CompiledShard {
    data: Vec<u8>,
    groups: Vec<u32>,
    filter: ScriptFilter,
}

struct ParsedShard {
    shard: CompiledShard,
    model: Model,
    matrix_range: std::ops::Range<usize>,
    left_count: usize,
    max_reading: usize,
    segmenter: Option<Segmenter>,
    pos: PosTable,
}

enum ShardLoad {
    Indexed(ParsedShard),
    Fallback(Vec<u8>),
}

#[derive(Debug, Default)]
pub struct Dictionary {
    model: Model,
    pub(super) segmenter: Option<Segmenter>,
    pub(super) words: HashMap<String, Vec<Word>>,
    pub(super) shards: Vec<CompiledShard>,
    pub(super) filter: ScriptFilter,
    pub(super) matrix: Vec<i16>,
    pub(super) left_count: usize,
    pub(super) max_reading: usize,
    /// Context IDs (left, right) of each `POS_FEATURES` entry, if known.
    pub(super) pos: [Option<(usize, usize)>; POS_FEATURES.len()],
    /// Readings of single kanji, for kanji typed without one.
    kanji: kanji::Table,
}

// Whether `features` (comma separated) is exactly this part of speech: the
// named fields followed only by "*" (no conjugation or lexical form).
fn pos_class<'a>(features: impl IntoIterator<Item = &'a str>) -> Option<usize> {
    let features: Vec<_> = features.into_iter().collect();
    POS_FEATURES.iter().position(|pos| {
        features.len() >= pos.len()
            && features[..pos.len()] == pos[..]
            && features[pos.len()..].iter().all(|field| *field == "*")
    })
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

fn normalize_bucket(words: &mut Vec<Word>) {
    words.sort_unstable_by(|a, b| {
        (&a.surface, a.left, a.right, a.cost).cmp(&(&b.surface, b.left, b.right, b.cost))
    });
    words.dedup_by(|next, first| {
        next.surface == first.surface && next.left == first.left && next.right == first.right
    });
}

fn contains_latin(text: &str) -> bool {
    text.chars().any(|ch| {
        ch.is_ascii_alphabetic() || ('Ａ'..='Ｚ').contains(&ch) || ('ａ'..='ｚ').contains(&ch)
    })
}

fn contains_digit(text: &str) -> bool {
    text.chars()
        .any(|ch| ch.is_ascii_digit() || ('０'..='９').contains(&ch))
}

fn keep_surface(
    reading_latin: bool,
    reading_digit: bool,
    surface: &str,
    english: bool,
    numbers: bool,
) -> bool {
    (english || reading_latin || !contains_latin(surface))
        && (numbers || reading_digit || !contains_digit(surface))
}

impl Dictionary {
    // Lattice arcs with the same surface and context IDs differ only in word cost.
    // Normalize once at import/load time instead of rebuilding this map for every query.
    fn normalize_words(&mut self) {
        for words in self.words.values_mut() {
            normalize_bucket(words);
        }
    }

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

    /// Mozc OSS sources plus `special_pos.def`, `segmenter.def`, and `boundary.def` in `dir`.
    pub fn load_mozc_oss_with_rules(dir: &Path) -> Result<Self, String> {
        let mut dictionary = Self::load_mozc_oss(dir)?;
        let read = |name: &str| {
            let path = dir.join(name);
            fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let segmenter = Segmenter::compile_mozc_rules(
            &read("id.def")?,
            &read("special_pos.def")?,
            &read("segmenter.def")?,
            &read("boundary.def")?,
        )?;
        dictionary.segmenter = Some(segmenter);
        Ok(dictionary)
    }

    pub(crate) fn allows_surface(&self, reading: &str, surface: &str) -> bool {
        self.filter.allows(reading, surface)
    }

    pub(crate) fn set_script_filter(&mut self, english: bool, numbers: bool) {
        self.filter = ScriptFilter { english, numbers };
    }

    /// The words that read `reading`. Kanji in it were typed without a reading:
    /// words read in any of their ways, with the kanji kept, are found too.
    pub(crate) fn get_words(&self, reading: &str) -> Cow<'_, [Word]> {
        let typed = self.typed_words(reading);
        if !kanji::has_kanji(reading) {
            return typed;
        }
        let spelled = self.kanji_words(reading);
        if spelled.is_empty() {
            return typed;
        }
        let mut words = typed.into_owned();
        words.extend(spelled.iter().map(|spelled| spelled.word.clone()));
        normalize_bucket(&mut words);
        Cow::Owned(words)
    }

    /// The words found under the readings of the kanji in `text`.
    pub(crate) fn kanji_words(&self, text: &str) -> Arc<[kanji::Spelled]> {
        self.kanji.words(self, text)
    }

    /// Whether `surface` read as `spoken` is a word for the typed `text`.
    pub(crate) fn kanji_reads(&self, text: &str, spoken: &str, surface: &str) -> bool {
        self.kanji.matches(self, text, spoken, surface)
    }

    /// Calls `f` with the reading and surface of every word.
    pub(crate) fn for_each_surface(&self, mut f: impl FnMut(&str, &str)) {
        for (reading, words) in &self.words {
            for word in words {
                f(reading, &word.surface);
            }
        }
        for shard in &self.shards {
            shard.for_each_surface(&mut f);
        }
    }

    /// Whether a word of a compiled dictionary has a reading that begins with `prefix`.
    pub(crate) fn shard_has_prefix(&self, prefix: &str) -> bool {
        self.shards.iter().any(|shard| shard.has_prefix(prefix))
    }

    /// The words stored under exactly this reading.
    pub(crate) fn typed_words(&self, reading: &str) -> Cow<'_, [Word]> {
        let mem = self.words.get(reading);
        if self.shards.is_empty() {
            return Cow::Borrowed(mem.map_or(&[], Vec::as_slice));
        }
        let mut out = Vec::new();
        let mut hit_shards = 0usize;
        for shard in &self.shards {
            if shard.push_words(reading, &mut out) {
                hit_shards += 1;
            }
        }
        if hit_shards == 0 {
            return Cow::Borrowed(mem.map_or(&[], Vec::as_slice));
        }
        if let Some(words) = mem {
            out.extend_from_slice(words);
        }
        if !out.is_empty() {
            normalize_bucket(&mut out);
        }
        Cow::Owned(out)
    }

    #[cfg(test)]
    pub(crate) fn contains_reading(&self, reading: &str) -> bool {
        self.words.contains_key(reading) || self.shards.iter().any(|s| s.contains(reading))
    }

    pub(crate) fn ensure_default_mozc_segmenter(&mut self) {
        if self.model == Model::Mozc && self.segmenter.is_none() {
            self.segmenter = Segmenter::mozc_default(self.left_count);
        }
    }

    fn push_mozc_row(
        &mut self,
        fields: &[&str],
        left_count: usize,
        right_count: usize,
        default_zero_ids: Option<(usize, usize)>,
        location: &str,
    ) -> Result<(), String> {
        if fields.len() != 5 && !(fields.len() == 6 && fields[5] == "SPELLING_CORRECTION") {
            return Err(format!("{location}: invalid Mozc dictionary row"));
        }
        if fields.len() == 6 {
            return Ok(()); // Mozc marks these as spelling suggestions.
        }
        let mut left = fields[1]
            .parse::<usize>()
            .map_err(|_| format!("{location}: invalid left ID"))?;
        let mut right = fields[2]
            .parse::<usize>()
            .map_err(|_| format!("{location}: invalid right ID"))?;
        let cost = fields[3]
            .parse::<i32>()
            .map_err(|_| format!("{location}: invalid cost"))?;
        if (left, right) == (0, 0) {
            if let Some((dl, dr)) = default_zero_ids {
                left = dl;
                right = dr;
            }
        }
        if fields[0].is_empty() || fields[4].is_empty() || left >= left_count || right >= right_count {
            return Err(format!("{location}: invalid Mozc token"));
        }
        self.max_reading = self.max_reading.max(fields[0].len());
        self.words.entry(fields[0].into()).or_default().push(Word {
            surface: fields[4].into(),
            left,
            right,
            cost,
        });
        Ok(())
    }

    pub fn load_mozc_oss(dir: &Path) -> Result<Self, String> {
        let ids = fs::read_to_string(dir.join("id.def"))
            .map_err(|e| format!("{}: {e}", dir.join("id.def").display()))?;
        let (size, pos) = mozc_ids(&ids)?;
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
            matrix,
            left_count: size,
            pos,
            ..Default::default()
        };
        for index in 0..10 {
            let path = dir.join(format!("dictionary{index:02}.txt"));
            let file = fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            for (number, line) in BufReader::new(file).lines().enumerate() {
                let line = line.map_err(|e| format!("{}: {e}", path.display()))?;
                let fields: Vec<_> = line.split('\t').collect();
                dictionary.push_mozc_row(
                    &fields,
                    size,
                    size,
                    None,
                    &format!("{}:{}", path.display(), number + 1),
                )?;
            }
        }
        dictionary.normalize_words();
        Ok(dictionary)
    }

    /// Initializes a minimal standalone dictionary when custom TSV files are loaded without a base.
    pub(crate) fn empty_custom_base() -> Self {
        Self {
            model: Model::Mozc,
            matrix: vec![0],
            left_count: 1,
            pos: [Some((0, 0)); POS_FEATURES.len()],
            ..Default::default()
        }
    }

    /// Validates a custom dictionary TSV file (UTF-8; 2+ columns `reading\tsurface[\tpos...]` or 5-column Mozc TSV).
    pub fn validate_custom_tsv(path: &Path) -> Result<usize, String> {
        let raw = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = String::from_utf8(raw)
            .map_err(|_| format!("{}: UTF-8 として読み込めません", path.display()))?;
        Self::validate_custom_tsv_str(&path.display().to_string(), &text)
    }

    /// Validates custom dictionary TSV text and returns the number of dictionary entries.
    pub fn validate_custom_tsv_str(source_name: &str, text: &str) -> Result<usize, String> {
        let mut count = 0usize;
        for (number, raw) in text.lines().enumerate() {
            let line = if number == 0 {
                raw.strip_prefix('\u{feff}').unwrap_or(raw)
            } else {
                raw
            };
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                continue;
            }
            let location = format!("{source_name}:{}", number + 1);
            if Self::parse_tsv_entry(line, true, &location)?.is_some() {
                count += 1;
            }
        }
        Ok(count)
    }

    fn parse_tsv_entry<'a>(
        line: &'a str,
        allow_two_columns: bool,
        location: &str,
    ) -> Result<Option<TsvRow<'a>>, String> {
        let fields: Vec<_> = line.split('\t').collect();
        if fields.len() >= 5 {
            if let (Ok(left), Ok(right)) = (fields[1].parse::<usize>(), fields[2].parse::<usize>()) {
                if fields.len() == 6 && fields[5] == "SPELLING_CORRECTION" {
                    return Ok(None);
                }
                if fields.len() != 5 {
                    return Err(format!("{location}: invalid Mozc dictionary row"));
                }
                let cost = fields[3]
                    .parse::<i32>()
                    .map_err(|_| format!("{location}: invalid cost"))?;
                if fields[0].trim().is_empty() || fields[4].trim().is_empty() {
                    return Err(format!("{location}: invalid Mozc token"));
                }
                return Ok(Some(TsvRow::Mozc {
                    reading: fields[0].trim(),
                    left,
                    right,
                    cost,
                    surface: fields[4].trim(),
                }));
            }
        }
        let min_cols = if allow_two_columns { 2 } else { 3 };
        if fields.len() >= min_cols {
            let raw_reading = fields[0].trim();
            let surface = fields[1].trim();
            if raw_reading.is_empty() || surface.is_empty() {
                return Err(format!("{location}: empty reading or surface"));
            }
            let pos = fields
                .get(2)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("名詞");
            return Ok(Some(TsvRow::User {
                reading: hiragana(raw_reading),
                surface,
                pos,
            }));
        }
        Err(format!(
            "{location}: expected 5 Mozc TSV columns or {}+ user-dictionary TSV columns",
            min_cols
        ))
    }

    pub(crate) fn merge_custom_tsv(
        &mut self,
        path: &Path,
        english: bool,
        numbers: bool,
        dirty: &mut HashSet<String>,
    ) -> Result<(), String> {
        if self.left_count == 0
            || self.matrix.is_empty()
            || !self.matrix.len().is_multiple_of(self.left_count)
        {
            return Err("primary dictionary has invalid dimensions".into());
        }
        let right_count = self.matrix.len() / self.left_count;
        let default_noun_ids = self.pos_ids_for_label("名詞");
        let mut default_cost = None;
        let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        for (number, line) in BufReader::new(file).lines().enumerate() {
            let raw = line.map_err(|e| format!("{}: {e}", path.display()))?;
            let line = if number == 0 {
                raw.strip_prefix('\u{feff}').unwrap_or(&raw)
            } else {
                raw.as_str()
            };
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                continue;
            }
            let location = format!("{}:{}", path.display(), number + 1);
            let Some(row) = Self::parse_tsv_entry(line, true, &location)? else {
                continue;
            };
            let (reading, surface, left, right, cost) = match row {
                TsvRow::Mozc {
                    reading,
                    mut left,
                    mut right,
                    cost,
                    surface,
                } => {
                    if (left, right) == (0, 0) {
                        (left, right) = default_noun_ids;
                    }
                    if left >= self.left_count || right >= right_count {
                        return Err(format!("{location}: invalid Mozc context ID"));
                    }
                    (hiragana(reading), surface, left, right, cost)
                }
                TsvRow::User {
                    reading,
                    surface,
                    pos,
                } => {
                    let (left, right) = self.pos_ids_for_label(pos);
                    let base_cost = *default_cost.get_or_insert_with(|| self.median_word_cost());
                    let cost = if pos == "抑制単語" {
                        base_cost.saturating_add(5000)
                    } else {
                        base_cost
                    };
                    (reading, surface, left, right, cost)
                }
            };
            if !keep_surface(
                !english && contains_latin(&reading),
                !numbers && contains_digit(&reading),
                surface,
                english,
                numbers,
            ) {
                continue;
            }
            self.max_reading = self.max_reading.max(reading.len());
            let word = Word {
                surface: surface.into(),
                left,
                right,
                cost,
            };
            match self.words.get_mut(&reading) {
                Some(target) => {
                    target.push(word);
                    dirty.insert(reading);
                }
                None => {
                    self.words.insert(reading, vec![word]);
                }
            }
        }
        Ok(())
    }

    /// Builds a dictionary from Mozc-compatible UTF-8 TSV files using `base` for the connection
    /// matrix, POS IDs, and segmenter. Accepts 5-column Mozc entries (reading, left, right, cost,
    /// surface) as the canonical format and 3+ column user-dictionary subset rows (reading,
    /// surface, pos[, comment...]).
    pub fn from_mozc_tsv(base: &Dictionary, sources: &[&Path]) -> Result<Self, String> {
        if base.left_count == 0
            || base.matrix.is_empty()
            || !base.matrix.len().is_multiple_of(base.left_count)
        {
            return Err("base dictionary has invalid dimensions".into());
        }
        let right_count = base.matrix.len() / base.left_count;
        if sources.is_empty() {
            return Err("at least one dictionary TSV is required".into());
        }
        let default_cost = base.median_word_cost();
        let default_noun_ids = base.pos_ids_for_label("名詞");
        let mut dictionary = Self {
            model: base.model,
            segmenter: base.segmenter.clone(),
            matrix: base.matrix.clone(),
            left_count: base.left_count,
            pos: base.pos,
            ..Default::default()
        };
        for &path in sources {
            let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            for (number, line) in BufReader::new(file).lines().enumerate() {
                let raw = line.map_err(|e| format!("{}: {e}", path.display()))?;
                let line = if number == 0 {
                    raw.strip_prefix('\u{feff}').unwrap_or(&raw)
                } else {
                    raw.as_str()
                };
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                    continue;
                }
                let location = format!("{}:{}", path.display(), number + 1);
                let Some(row) = Self::parse_tsv_entry(line, false, &location)? else {
                    continue;
                };
                match row {
                    TsvRow::Mozc {
                        reading,
                        mut left,
                        mut right,
                        cost,
                        surface,
                    } => {
                        if (left, right) == (0, 0) {
                            (left, right) = default_noun_ids;
                        }
                        if left >= dictionary.left_count || right >= right_count {
                            return Err(format!("{location}: invalid Mozc token"));
                        }
                        dictionary.max_reading = dictionary.max_reading.max(reading.len());
                        dictionary.words.entry(reading.into()).or_default().push(Word {
                            surface: surface.into(),
                            left,
                            right,
                            cost,
                        });
                    }
                    TsvRow::User {
                        reading,
                        surface,
                        pos,
                    } => {
                        let (left, right) = base.pos_ids_for_label(pos);
                        let cost = if pos == "抑制単語" {
                            default_cost.saturating_add(5000)
                        } else {
                            default_cost
                        };
                        dictionary.max_reading = dictionary.max_reading.max(reading.len());
                        dictionary.words.entry(reading.into()).or_default().push(Word {
                            surface: surface.into(),
                            left,
                            right,
                            cost,
                        });
                    }
                }
            }
        }
        dictionary.normalize_words();
        Ok(dictionary)
    }

    fn median_word_cost(&self) -> i32 {
        self.cost_distribution()
            .map_or(5000, |(median, _)| median.round() as i32)
    }

    fn cost_distribution(&self) -> Option<(f64, f64)> {
        let mut costs: Vec<i32> = self
            .words
            .values()
            .flat_map(|list| list.iter().map(|w| w.cost))
            .collect();
        for shard in &self.shards {
            shard.for_each_cost(|cost| costs.push(cost));
        }
        sorted_cost_distribution(costs)
    }

    fn pos_ids_for_label(&self, pos: &str) -> (usize, usize) {
        let class = match pos {
            "固有名詞" | "組織名" | "商品名" => 1,
            "人名" | "姓" | "名" => 2,
            "地名" | "駅名" => 3,
            "名詞サ変" | "サ変名詞" | "サ変接続" => 4,
            _ => 0,
        };
        let fallback_order = match class {
            2 | 3 => [Some(class), Some(1), Some(0)],
            1 | 4 => [Some(class), Some(0), None],
            _ => [Some(0), None, None],
        };
        fallback_order
            .into_iter()
            .flatten()
            .find_map(|c| self.pos_ids(c))
            .unwrap_or((0, 0))
    }

    pub(crate) fn finish_merged(&mut self, dirty: HashSet<String>) {
        for reading in dirty {
            if let Some(words) = self.words.get_mut(&reading) {
                normalize_bucket(words);
            }
        }
    }

    pub(crate) fn merge_owned(
        &mut self,
        mut other: Dictionary,
        dirty: &mut HashSet<String>,
    ) -> Result<(), String> {
        if self.left_count == 0
            || self.matrix.is_empty()
            || !self.matrix.len().is_multiple_of(self.left_count)
        {
            return Err("primary dictionary has invalid dimensions".into());
        }
        if other.words.is_empty() {
            return Ok(());
        }
        let compatible_ids = other.model == self.model
            && other.left_count == self.left_count
            && other.matrix == self.matrix;
        let left_count = self.left_count;
        let right_count = self.matrix.len() / self.left_count;
        let self_pos = self.pos;
        let other_pos = other.pos;
        let map_ids = |left: usize, right: usize| -> (usize, usize) {
            if compatible_ids {
                return (left, right);
            }
            for class in 0..POS_FEATURES.len() {
                if other_pos[class] == Some((left, right)) {
                    if let Some(mapped) = self_pos[class] {
                        if mapped.0 < left_count && mapped.1 < right_count {
                            return mapped;
                        }
                    }
                }
            }
            self_pos[0]
                .filter(|&(l, r)| l < left_count && r < right_count)
                .unwrap_or((0, 0))
        };
        let (scale, offset) = if compatible_ids {
            (1.0, 0.0)
        } else {
            calibrate_cost(self, &other)
        };
        for (reading, mut words) in other.words.drain() {
            self.max_reading = self.max_reading.max(reading.len());
            if !compatible_ids {
                for word in &mut words {
                    let (left, right) = map_ids(word.left, word.right);
                    word.left = left;
                    word.right = right;
                    word.cost = (scale * f64::from(word.cost) + offset)
                        .round()
                        .clamp(f64::from(i32::MIN), f64::from(i32::MAX))
                        as i32;
                }
            }
            match self.words.get_mut(&reading) {
                Some(target) => {
                    target.extend(words);
                    dirty.insert(reading);
                }
                None => {
                    normalize_bucket(&mut words);
                    self.words.insert(reading, words);
                }
            }
        }
        if compatible_ids {
            if self.segmenter.is_none() && other.segmenter.is_some() {
                self.segmenter = other.segmenter.take();
            }
            for class in 0..POS_FEATURES.len() {
                if self.pos[class].is_none() {
                    self.pos[class] = other_pos[class];
                }
            }
        }
        Ok(())
    }

    /// Merges entries from `other` into `self`, calibrating `other`'s costs against `self`
    /// (from overlapping `(reading, surface)` pairs when available, or cost distributions
    /// otherwise) and keeping the minimum cost on duplicate `(reading, surface, left, right)`.
    pub fn merge(&mut self, other: &Dictionary) -> Result<(), String> {
        if self.left_count == 0
            || self.matrix.is_empty()
            || !self.matrix.len().is_multiple_of(self.left_count)
        {
            return Err("primary dictionary has invalid dimensions".into());
        }
        if other.words.is_empty() {
            return Ok(());
        }
        let compatible_ids = other.model == self.model
            && other.left_count == self.left_count
            && other.matrix == self.matrix;
        let left_count = self.left_count;
        let right_count = self.matrix.len() / self.left_count;
        let self_pos = self.pos;
        let default_ids = self_pos[0]
            .filter(|&(l, r)| l < left_count && r < right_count)
            .unwrap_or((0, 0));
        let map_ids = |left: usize, right: usize| -> (usize, usize) {
            if compatible_ids {
                return (left, right);
            }
            for class in 0..POS_FEATURES.len() {
                if other.pos_ids(class) == Some((left, right)) {
                    if let Some(mapped) = self_pos[class] {
                        if mapped.0 < left_count && mapped.1 < right_count {
                            return mapped;
                        }
                    }
                }
            }
            default_ids
        };
        let (scale, offset) = if compatible_ids {
            (1.0, 0.0)
        } else {
            calibrate_cost(self, other)
        };
        for (reading, words) in &other.words {
            self.max_reading = self.max_reading.max(reading.len());
            let target = self.words.entry(reading.clone()).or_default();
            for word in words {
                let (left, right) = map_ids(word.left, word.right);
                let cost = (scale * f64::from(word.cost) + offset)
                    .round()
                    .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
                target.push(Word {
                    surface: word.surface.clone(),
                    left,
                    right,
                    cost,
                });
            }
            normalize_bucket(target);
        }
        if compatible_ids {
            if self.segmenter.is_none() && other.segmenter.is_some() {
                self.segmenter = other.segmenter.clone();
            }
            for class in 0..POS_FEATURES.len() {
                if self.pos[class].is_none() {
                    self.pos[class] = other.pos[class];
                }
            }
        }
        Ok(())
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
            matrix,
            left_count,
            ..Default::default()
        };
        // The most common context IDs of each user part of speech.
        let mut pos_counts: Vec<HashMap<(usize, usize), usize>> =
            vec![HashMap::new(); POS_FEATURES.len()];
        let mut files: Vec<_> = fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .into_iter()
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
                if let Some(class) = pos_class(fields[4..10].iter().map(String::as_str)) {
                    *pos_counts[class].entry((left, right)).or_default() += 1;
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
        for (class, counts) in pos_counts.into_iter().enumerate() {
            dictionary.pos[class] = counts
                .into_iter()
                .max_by_key(|&(ids, count)| (count, std::cmp::Reverse(ids)))
                .map(|(ids, _)| ids);
        }
        dictionary.normalize_words();
        Ok(dictionary)
    }

    /// Context IDs of a user part of speech (an index into `POS_FEATURES`).
    pub(crate) fn pos_ids(&self, class: usize) -> Option<(usize, usize)> {
        self.pos.get(class).copied().flatten()
    }

    /// Adds the part-of-speech table to a dictionary compiled without one,
    /// from the id.def (Mozc) or CSV directory (IPADIC) it was built from.
    pub fn add_pos(&mut self, source: &Path) -> Result<(), String> {
        let pos = if source.is_dir() {
            let ipadic = Self::load_ipadic(source)?;
            if ipadic.model != self.model || ipadic.left_count != self.left_count {
                return Err("the IPADIC source does not match the dictionary".into());
            }
            ipadic.pos
        } else {
            let ids =
                fs::read_to_string(source).map_err(|e| format!("{}: {e}", source.display()))?;
            let (size, pos) = mozc_ids(&ids)?;
            if self.model != Model::Mozc || size != self.left_count {
                return Err("id.def does not match the dictionary".into());
            }
            pos
        };
        if pos.iter().all(Option::is_none) {
            return Err("no user part of speech found in the source".into());
        }
        self.pos = pos;
        Ok(())
    }

    /// String-only view of the shared lattice search (also used by the CLI).
    /// Zenz uses that same search with reading alignment and prefix constraints.
    /// Dictionary words of one reading: (surface, left ID, right ID, cost),
    /// cheapest first. For inspecting a dictionary (`kakiume-dict words`).
    pub fn words_of(&self, reading: &str) -> Vec<(String, usize, usize, i32)> {
        let mut words: Vec<_> = self
            .get_words(reading)
            .iter()
            .map(|word| (word.surface.clone(), word.left, word.right, word.cost))
            .collect();
        words.sort_by_key(|word| word.3);
        words
    }

    /// Drop the words whose surface is Latin letters (`english` false) or
    /// digits (`numbers` false). A word whose own reading already contains
    /// them is kept: the user typed those characters, nothing is converted.
    pub fn restrict_scripts(&mut self, english: bool, numbers: bool) {
        self.set_script_filter(english, numbers);
        if english && numbers {
            return;
        }
        let filter = self.filter;
        self.words.retain(|reading, words| {
            let reading_latin = !english && contains_latin(reading);
            let reading_digit = !numbers && contains_digit(reading);
            words.retain(|word| {
                keep_surface(reading_latin, reading_digit, &word.surface, english, numbers)
            });
            !words.is_empty()
        });
        for shard in &mut self.shards {
            shard.restrict_scripts(filter);
        }
    }

    pub fn candidates(&self, reading: &str, limit: usize) -> Vec<String> {
        crate::search::candidates(self, reading, limit)
    }

    /// Enforce a segment boundary after `split` reading characters.
    /// Both sides must contain at least one character; otherwise convert normally.
    pub fn candidates_with_boundary(
        &self,
        reading: &str,
        limit: usize,
        split: usize,
    ) -> Vec<String> {
        crate::search::candidates_with_boundary(self, reading, limit, Some(split))
    }
}

// Mozc id.def: consecutive "ID features" lines. Returns the number of IDs and
// the user parts of speech found.
type PosTable = [Option<(usize, usize)>; POS_FEATURES.len()];
fn mozc_ids(ids: &str) -> Result<(usize, PosTable), String> {
    let mut pos: PosTable = Default::default();
    let mut size = 0;
    for (index, line) in ids.lines().enumerate() {
        let mut fields = line.split_whitespace();
        let id = fields
            .next()
            .ok_or("id.def: empty entry")?
            .parse::<usize>()
            .map_err(|_| "id.def: invalid ID")?;
        if index != id {
            return Err("id.def: IDs must be consecutive".into());
        }
        if let Some(class) = fields
            .next()
            .and_then(|features| pos_class(features.split(',')))
        {
            pos[class].get_or_insert((id, id));
        }
        size += 1;
    }
    if size == 0 || size > 10_000 || size > u16::MAX as usize {
        return Err("id.def: invalid number of IDs".into());
    }
    Ok((size, pos))
}

// Portable, versioned format: magic, version, model, dimensions, word count,
// matrix (LE i16), sorted UTF-8 reading groups, then (left, right, cost, surface).
// v3 appends an optional Mozc segmenter; v4 always has a segmenter length
// (0 = none) followed by the user part-of-speech table. v1-v3 remain readable.
// Never deserialize native Rust layouts or trust sizes from the file.
const MAGIC: &[u8; 8] = b"KAKIDIC\0";
const VERSION: u32 = 4;
const SEGMENTER_VERSION: u32 = 3;
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_WORDS: u32 = 10_000_000;

fn sorted_median(sorted: &[f64]) -> f64 {
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) * 0.5
    } else {
        sorted[mid]
    }
}

fn sorted_cost_distribution(mut costs: Vec<i32>) -> Option<(f64, f64)> {
    if costs.is_empty() {
        return None;
    }
    costs.sort_unstable();
    let n = costs.len();
    let median = if n.is_multiple_of(2) {
        (f64::from(costs[n / 2 - 1]) + f64::from(costs[n / 2])) * 0.5
    } else {
        f64::from(costs[n / 2])
    };
    let q1 = f64::from(costs[n / 4]);
    let q3 = f64::from(costs[(n * 3) / 4]);
    Some((median, (q3 - q1).max(0.0)))
}

fn calibrate_cost(base: &Dictionary, extra: &Dictionary) -> (f64, f64) {
    let mut pairs: Vec<(f64, f64)> = Vec::new();
    let mut readings: Vec<&String> = extra.words.keys().collect();
    readings.sort();
    for reading in readings {
        let base_words = base.get_words(reading);
        if base_words.is_empty() {
            continue;
        }
        let mut extra_min: HashMap<&str, i32> = HashMap::new();
        for w in &extra.words[reading] {
            extra_min
                .entry(w.surface.as_str())
                .and_modify(|c| *c = (*c).min(w.cost))
                .or_insert(w.cost);
        }
        let mut surfaces: Vec<(&str, i32)> = extra_min.into_iter().collect();
        surfaces.sort_by_key(|(surface, _)| *surface);
        for (surface, e_cost) in surfaces {
            if let Some(b_cost) = base_words
                .iter()
                .filter(|w| w.surface == surface)
                .map(|w| w.cost)
                .min()
            {
                pairs.push((f64::from(e_cost), f64::from(b_cost)));
            }
        }
    }
    if !pairs.is_empty() {
        let mut diffs: Vec<f64> = pairs.iter().map(|(x, y)| y - x).collect();
        let mut abs_diffs: Vec<f64> = diffs.iter().map(|d| d.abs()).collect();
        diffs.sort_by(f64::total_cmp);
        abs_diffs.sort_by(f64::total_cmp);
        if sorted_median(&abs_diffs) < 50.0 && pairs.len() < 8 {
            return (1.0, 0.0);
        }
        if pairs.len() >= 8 {
            let n = pairs.len() as f64;
            let mean_x = pairs.iter().map(|(x, _)| *x).sum::<f64>() / n;
            let mean_y = pairs.iter().map(|(_, y)| *y).sum::<f64>() / n;
            let mut var_x = 0.0;
            let mut cov_xy = 0.0;
            for (x, y) in &pairs {
                let dx = *x - mean_x;
                var_x += dx * dx;
                cov_xy += dx * (*y - mean_y);
            }
            if var_x > n {
                let scale = cov_xy / var_x;
                if scale.is_finite() && (0.25..=4.0).contains(&scale) {
                    let offset = mean_y - scale * mean_x;
                    if (scale - 1.0).abs() < 0.05 && sorted_median(&abs_diffs) < 50.0 {
                        return (1.0, 0.0);
                    }
                    return (scale, offset);
                }
            }
        }
        let med_diff = sorted_median(&diffs);
        return if med_diff.abs() < 50.0 {
            (1.0, 0.0)
        } else {
            (1.0, med_diff)
        };
    }
    let (Some((med_b, iqr_b)), Some((med_e, iqr_e))) = (
        base.cost_distribution(),
        extra.cost_distribution(),
    ) else {
        return (1.0, 0.0);
    };
    if iqr_e > 1.0 && iqr_b > 1.0 {
        let scale = (iqr_b / iqr_e).clamp(0.25, 4.0);
        let offset = med_b - scale * med_e;
        if (scale - 1.0).abs() < 0.05 && offset.abs() < 50.0 {
            (1.0, 0.0)
        } else {
            (scale, offset)
        }
    } else {
        (1.0, med_b - med_e)
    }
}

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
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn text_str(&mut self) -> Result<&'a str, String> {
        let len = self.u32()? as usize;
        if len == 0 || len > 4096 {
            return Err("invalid dictionary string length".into());
        }
        std::str::from_utf8(self.take(len)?).map_err(|_| "invalid dictionary UTF-8".into())
    }
    fn text(&mut self) -> Result<String, String> {
        self.text_str().map(str::to_owned)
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
            || !self.matrix.len().is_multiple_of(self.left_count)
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
        let has_pos = self.pos.iter().any(Option::is_some);
        for value in [
            if has_pos {
                VERSION
            } else if self.segmenter.is_some() {
                SEGMENTER_VERSION
            } else {
                2
            },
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
        } else if has_pos {
            bytes.extend_from_slice(&0u32.to_le_bytes());
        }
        if has_pos {
            let known: Vec<_> = self
                .pos
                .iter()
                .enumerate()
                .filter_map(|(class, ids)| ids.map(|ids| (class, ids)))
                .collect();
            bytes.extend_from_slice(&(known.len() as u32).to_le_bytes());
            for (class, (left, right)) in known {
                bytes.extend_from_slice(&(class as u32).to_le_bytes());
                bytes.extend_from_slice(&(left as u16).to_le_bytes());
                bytes.extend_from_slice(&(right as u16).to_le_bytes());
            }
        }
        if bytes.len() as u64 > MAX_FILE {
            return Err("compiled dictionary too large".into());
        }
        fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Whether a compiled dictionary has the part-of-speech table user words
    /// need. Reads only the header.
    pub fn compiled_has_pos(path: &Path) -> Result<bool, String> {
        use std::io::Read;
        let mut header = [0u8; 12];
        fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut header))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if &header[..8] != MAGIC {
            return Err(format!("{}: invalid dictionary magic", path.display()));
        }
        Ok(u32::from_le_bytes(header[8..].try_into().unwrap()) >= VERSION)
    }

    pub fn load_compiled(path: &Path) -> Result<Self, String> {
        Self::load_compiled_filtered(path, true, true)
    }

    pub(crate) fn load_compiled_filtered(
        path: &Path,
        english: bool,
        numbers: bool,
    ) -> Result<Self, String> {
        let source = read_compiled_bytes(path)?;
        Self::decode_filtered(&source, english, numbers)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub(crate) fn load_compiled_indexed(
        path: &Path,
        english: bool,
        numbers: bool,
    ) -> Result<Self, String> {
        let source = read_compiled_bytes(path)?;
        match CompiledShard::parse(source, None, english, numbers)
            .map_err(|e| format!("{}: {e}", path.display()))?
        {
            ShardLoad::Indexed(parsed) => {
                let matrix = parsed.shard.data[parsed.matrix_range]
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]))
                    .collect();
                Ok(Self {
                    model: parsed.model,
                    segmenter: parsed.segmenter,
                    words: HashMap::new(),
                    shards: vec![parsed.shard],
                    filter: ScriptFilter { english, numbers },
                    matrix,
                    left_count: parsed.left_count,
                    max_reading: parsed.max_reading,
                    pos: parsed.pos,
                    kanji: Default::default(),
                })
            }
            ShardLoad::Fallback(source) => Self::decode_filtered(&source, english, numbers)
                .map_err(|e| format!("{}: {e}", path.display())),
        }
    }

    /// Indexes multiple compiled `.kdict` files in parallel without allocating heap strings or
    /// buckets, falling back to decode+merge only if a file's matrix or reading order differs.
    pub(crate) fn merge_compiled_shards(
        &mut self,
        paths: &[&Path],
        english: bool,
        numbers: bool,
        dirty: &mut HashSet<String>,
    ) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        if self.left_count == 0
            || self.matrix.is_empty()
            || !self.matrix.len().is_multiple_of(self.left_count)
        {
            return Err("primary dictionary has invalid dimensions".into());
        }
        let right_count = self.matrix.len() / self.left_count;
        let mut base_matrix_le = Vec::with_capacity(self.matrix.len() * 2);
        for &cost in &self.matrix {
            base_matrix_le.extend_from_slice(&cost.to_le_bytes());
        }
        let expected = (self.model, self.left_count, right_count, base_matrix_le.as_slice());
        let results: Vec<Result<ShardLoad, String>> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(paths.len());
            for &path in paths {
                handles.push(scope.spawn(move || {
                    let source = read_compiled_bytes(path)?;
                    CompiledShard::parse(source, Some(expected), english, numbers)
                        .map_err(|e| format!("{}: {e}", path.display()))
                }));
            }
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err("dictionary loader panicked".into())))
                .collect()
        });
        for (&path, res) in paths.iter().zip(results) {
            match res? {
                ShardLoad::Indexed(parsed) => {
                    self.max_reading = self.max_reading.max(parsed.max_reading);
                    if self.segmenter.is_none() && parsed.segmenter.is_some() {
                        self.segmenter = parsed.segmenter;
                    }
                    for class in 0..POS_FEATURES.len() {
                        if self.pos[class].is_none() {
                            self.pos[class] = parsed.pos[class];
                        }
                    }
                    self.shards.push(parsed.shard);
                }
                ShardLoad::Fallback(source) => {
                    let other = Self::decode_filtered(&source, english, numbers)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    self.merge_owned(other, dirty)?;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn decode(source: &[u8]) -> Result<Self, String> {
        Self::decode_filtered(source, true, true)
    }

    fn decode_filtered(source: &[u8], english: bool, numbers: bool) -> Result<Self, String> {
        let mut r = Reader {
            bytes: source,
            offset: 0,
        };
        let hdr = read_compiled_header(&mut r)?;
        let matrix: Vec<i16> = r
            .take(hdr.total * 2)?
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let min_payload = u64::from(hdr.groups) * 9 + u64::from(hdr.count) * 13;
        if min_payload > (r.bytes.len() - r.offset) as u64 {
            return Err("truncated dictionary".into());
        }
        let mut dictionary = Self {
            model: hdr.model,
            segmenter: None,
            words: HashMap::with_capacity(hdr.groups as usize),
            shards: Vec::new(),
            filter: ScriptFilter { english, numbers },
            matrix,
            left_count: hdr.left_count,
            max_reading: 0,
            pos: Default::default(),
            kanji: Default::default(),
        };
        let mut remaining = hdr.count;
        for _ in 0..hdr.groups {
            let reading = r.text()?;
            let len = r.u32()?;
            if len == 0 || len > remaining {
                return Err("invalid dictionary group count".into());
            }
            remaining -= len;
            let reading_latin = !english && contains_latin(&reading);
            let reading_digit = !numbers && contains_digit(&reading);
            let mut words = Vec::with_capacity((len as usize).min(1024));
            for _ in 0..len {
                let left = r.u16()? as usize;
                let right = r.u16()? as usize;
                let cost = r.i32()?;
                if left >= hdr.left_count || right >= hdr.right_count {
                    return Err("invalid dictionary context id".into());
                }
                let surface = r.text_str()?;
                if keep_surface(reading_latin, reading_digit, surface, english, numbers) {
                    words.push(Word {
                        surface: surface.to_owned(),
                        left,
                        right,
                        cost,
                    });
                }
            }
            let reading_len = reading.len();
            if words.is_empty() {
                if dictionary.words.contains_key(&reading) {
                    return Err("duplicate dictionary reading".into());
                }
                continue;
            }
            normalize_bucket(&mut words);
            dictionary.max_reading = dictionary.max_reading.max(reading_len);
            if dictionary.words.insert(reading, words).is_some() {
                return Err("duplicate dictionary reading".into());
            }
        }
        if remaining != 0 {
            return Err("invalid dictionary word count".into());
        }
        let (segmenter, pos) = read_compiled_tail(&mut r, &hdr)?;
        dictionary.segmenter = segmenter;
        dictionary.pos = pos;
        if r.offset != source.len() {
            return Err("invalid dictionary size".into());
        }
        Ok(dictionary)
    }
}

fn read_compiled_tail(
    r: &mut Reader<'_>,
    hdr: &CompiledHeader,
) -> Result<(Option<Segmenter>, PosTable), String> {
    let mut segmenter = None;
    let mut pos = PosTable::default();
    if hdr.version >= SEGMENTER_VERSION {
        let size = r.u32()? as usize;
        if size > 0 || hdr.version == SEGMENTER_VERSION {
            if hdr.model != Model::Mozc {
                return Err("segmenter requires Mozc model".into());
            }
            let raw = r.take(size)?.to_vec();
            segmenter = Some(Segmenter::parse(raw, hdr.left_count)?);
        }
    }
    if hdr.version >= VERSION {
        read_pos_table(r, hdr.left_count, hdr.right_count, &mut pos)?;
    }
    Ok((segmenter, pos))
}

impl CompiledShard {
    fn group_reading(data: &[u8], off: u32) -> &[u8] {
        let off = off as usize;
        let len = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
        &data[off + 4..off + 4 + len]
    }

    fn find(&self, reading: &str) -> Option<u32> {
        let key = reading.as_bytes();
        let idx = self
            .groups
            .binary_search_by(|&off| Self::group_reading(&self.data, off).cmp(key))
            .ok()?;
        Some(self.groups[idx])
    }

    #[cfg(test)]
    fn contains(&self, reading: &str) -> bool {
        self.find(reading).is_some()
    }

    fn push_words(&self, reading: &str, out: &mut Vec<Word>) -> bool {
        let Some(off) = self.find(reading) else {
            return false;
        };
        let mut r = Reader {
            bytes: &self.data,
            offset: off as usize,
        };
        let rlen = r.u32().unwrap() as usize;
        r.offset += rlen;
        let len = r.u32().unwrap();
        let reading_latin = !self.filter.english && contains_latin(reading);
        let reading_digit = !self.filter.numbers && contains_digit(reading);
        out.reserve((len as usize).min(64));
        for _ in 0..len {
            let left = r.u16().unwrap() as usize;
            let right = r.u16().unwrap() as usize;
            let cost = r.i32().unwrap();
            let surface = r.text_str().unwrap();
            if keep_surface(
                reading_latin,
                reading_digit,
                surface,
                self.filter.english,
                self.filter.numbers,
            ) {
                out.push(Word {
                    surface: surface.to_owned(),
                    left,
                    right,
                    cost,
                });
            }
        }
        true
    }

    fn for_each_cost(&self, mut f: impl FnMut(i32)) {
        for &off in &self.groups {
            let mut r = Reader {
                bytes: &self.data,
                offset: off as usize,
            };
            let reading = r.text_str().unwrap();
            let len = r.u32().unwrap();
            let reading_latin = !self.filter.english && contains_latin(reading);
            let reading_digit = !self.filter.numbers && contains_digit(reading);
            for _ in 0..len {
                let _left = r.u16().unwrap();
                let _right = r.u16().unwrap();
                let cost = r.i32().unwrap();
                let surface = r.text_str().unwrap();
                if keep_surface(
                    reading_latin,
                    reading_digit,
                    surface,
                    self.filter.english,
                    self.filter.numbers,
                ) {
                    f(cost);
                }
            }
        }
    }

    fn has_prefix(&self, prefix: &str) -> bool {
        let key = prefix.as_bytes();
        let at = self
            .groups
            .partition_point(|&off| Self::group_reading(&self.data, off) < key);
        self.groups
            .get(at)
            .is_some_and(|&off| Self::group_reading(&self.data, off).starts_with(key))
    }

    fn for_each_surface(&self, f: &mut impl FnMut(&str, &str)) {
        for &off in &self.groups {
            let mut r = Reader {
                bytes: &self.data,
                offset: off as usize,
            };
            let reading = r.text_str().unwrap();
            let len = r.u32().unwrap();
            for _ in 0..len {
                let _left = r.u16().unwrap();
                let _right = r.u16().unwrap();
                let _cost = r.i32().unwrap();
                let surface = r.text_str().unwrap();
                if self.filter.allows(reading, surface) {
                    f(reading, surface);
                }
            }
        }
    }

    fn restrict_scripts(&mut self, filter: ScriptFilter) {
        self.filter = filter;
        if filter.english && filter.numbers {
            return;
        }
        let data = &self.data;
        self.groups.retain(|&off| {
            let mut r = Reader {
                bytes: data,
                offset: off as usize,
            };
            let reading = r.text_str().unwrap();
            let len = r.u32().unwrap();
            let reading_latin = !filter.english && contains_latin(reading);
            let reading_digit = !filter.numbers && contains_digit(reading);
            let mut kept = false;
            for _ in 0..len {
                let _ = r.u16().unwrap();
                let _ = r.u16().unwrap();
                let _ = r.i32().unwrap();
                let surface = r.text_str().unwrap();
                if keep_surface(reading_latin, reading_digit, surface, filter.english, filter.numbers) {
                    kept = true;
                }
            }
            kept
        });
    }

    fn parse(
        source: Vec<u8>,
        expected_matrix: Option<(Model, usize, usize, &[u8])>,
        english: bool,
        numbers: bool,
    ) -> Result<ShardLoad, String> {
        let mut r = Reader {
            bytes: &source,
            offset: 0,
        };
        let hdr = read_compiled_header(&mut r)?;
        let matrix_start = r.offset;
        let matrix_bytes = r.take(hdr.total * 2)?;
        let matrix_range = matrix_start..r.offset;
        if let Some((model, left, right, base_bytes)) = expected_matrix {
            if hdr.model != model
                || hdr.left_count != left
                || hdr.right_count != right
                || matrix_bytes != base_bytes
            {
                return Ok(ShardLoad::Fallback(source));
            }
        }
        let min_payload = u64::from(hdr.groups) * 9 + u64::from(hdr.count) * 13;
        if min_payload > (r.bytes.len() - r.offset) as u64 {
            return Err("truncated dictionary".into());
        }
        let filter = ScriptFilter { english, numbers };
        let mut groups = Vec::with_capacity(hdr.groups as usize);
        let mut max_reading = 0usize;
        let mut prev_range: Option<std::ops::Range<usize>> = None;
        let mut sorted = true;
        let mut remaining = hdr.count;
        for _ in 0..hdr.groups {
            let group_offset = u32::try_from(r.offset).map_err(|_| "compiled dictionary too large")?;
            let r_start = r.offset + 4;
            let reading = r.text_str()?;
            let r_end = r.offset;
            if let Some(prev) = &prev_range {
                let prev_bytes = &source[prev.clone()];
                if prev_bytes == reading.as_bytes() {
                    return Err("duplicate dictionary reading".into());
                }
                if prev_bytes > reading.as_bytes() {
                    sorted = false;
                }
            }
            prev_range = Some(r_start..r_end);
            let len = r.u32()?;
            if len == 0 || len > remaining {
                return Err("invalid dictionary group count".into());
            }
            remaining -= len;
            let mut kept = false;
            for _ in 0..len {
                let left = r.u16()? as usize;
                let right = r.u16()? as usize;
                let _cost = r.i32()?;
                if left >= hdr.left_count || right >= hdr.right_count {
                    return Err("invalid dictionary context id".into());
                }
                let surface = r.text_str()?;
                if !kept && filter.allows(reading, surface) {
                    kept = true;
                }
            }
            if kept {
                max_reading = max_reading.max(reading.len());
                groups.push(group_offset);
            }
        }
        if remaining != 0 {
            return Err("invalid dictionary word count".into());
        }
        let (segmenter, pos) = read_compiled_tail(&mut r, &hdr)?;
        if r.offset != source.len() {
            return Err("invalid dictionary size".into());
        }
        if !sorted {
            return Ok(ShardLoad::Fallback(source));
        }
        Ok(ShardLoad::Indexed(ParsedShard {
            shard: CompiledShard {
                data: source,
                groups,
                filter,
            },
            model: hdr.model,
            matrix_range,
            left_count: hdr.left_count,
            max_reading,
            segmenter,
            pos,
        }))
    }
}

struct CompiledHeader {
    version: u32,
    model: Model,
    left_count: usize,
    right_count: usize,
    total: usize,
    groups: u32,
    count: u32,
}

fn read_compiled_bytes(path: &Path) -> Result<Vec<u8>, String> {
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
    Ok(source)
}

fn read_compiled_header(r: &mut Reader<'_>) -> Result<CompiledHeader, String> {
    if r.take(8)? != MAGIC {
        return Err("invalid dictionary magic".into());
    }
    let version = r.u32()?;
    let model = match version {
        1 => Model::Ipadic, // Existing IPADIC .kdict files remain usable.
        2 | SEGMENTER_VERSION | VERSION => match r.u32()? {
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
    Ok(CompiledHeader {
        version,
        model,
        left_count,
        right_count,
        total,
        groups,
        count,
    })
}

fn read_pos_table(
    r: &mut Reader<'_>,
    left_count: usize,
    right_count: usize,
    pos: &mut PosTable,
) -> Result<(), String> {
    let count = r.u32()? as usize;
    if count > POS_FEATURES.len() {
        return Err("invalid part-of-speech table".into());
    }
    for _ in 0..count {
        let class = r.u32()? as usize;
        let left = r.u16()? as usize;
        let right = r.u16()? as usize;
        if class >= POS_FEATURES.len()
            || pos[class].is_some()
            || left >= left_count
            || right >= right_count
        {
            return Err("invalid part-of-speech table".into());
        }
        pos[class] = Some((left, right));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sahen_nouns_are_found_in_id_def_by_their_plain_feature_string() {
        let ids = "0 BOS/EOS,*,*,*,*,*,*\n1 名詞,一般,*,*,*,*,*\n2 名詞,サ変接続,*,*,*,*,する\n3 名詞,サ変接続,*,*,*,*,*\n";
        let (size, pos) = mozc_ids(ids).unwrap();
        assert_eq!(size, 4);
        assert_eq!(pos[0], Some((1, 1)));
        assert_eq!(pos[4], Some((3, 3)));
        assert_eq!(pos[1], None);
    }
    #[test]
    fn mozc_source_and_eos() {
        let dir = std::env::temp_dir().join(format!("kakiume-mozc-fixture-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("id.def"),
            "0 BOS/EOS,*,*,*,*,*,*\n1 名詞,一般,*,*,*,*,*\n2 名詞,一般,*,*,*,*,京\n",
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
        // Only the plain feature string is the user noun; 京 is a lexical form.
        assert_eq!(dic.pos_ids(0), Some((1, 1)));
        assert_eq!(dic.pos_ids(2), None);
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
        assert!(loaded.segmenter.is_some());
        assert_eq!(loaded.pos_ids(0), Some((1, 1)));
        let bytes = fs::read(&output).unwrap();
        assert!(Dictionary::decode(&bytes[..bytes.len() - 1]).is_err());
        // A dictionary compiled before the table (v3) gets it from id.def.
        dic.pos = Default::default();
        dic.write_compiled(&output).unwrap();
        assert!(!Dictionary::compiled_has_pos(&output).unwrap());
        let mut old = Dictionary::load_compiled(&output).unwrap();
        assert_eq!(old.pos_ids(0), None);
        old.add_pos(&dir.join("id.def")).unwrap();
        old.write_compiled(&output).unwrap();
        assert!(Dictionary::compiled_has_pos(&output).unwrap());
        let upgraded = Dictionary::load_compiled(&output).unwrap();
        assert_eq!(upgraded.pos_ids(0), Some((1, 1)));
        assert!(upgraded.segmenter.is_some());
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
    fn duplicate_arcs_keep_cheapest_cost_on_import_and_load() {
        let mut dictionary = Dictionary {
            left_count: 1,
            matrix: vec![0],
            ..Default::default()
        };
        dictionary.words.insert(
            "あ".into(),
            vec![
                Word {
                    surface: "亜".into(),
                    left: 0,
                    right: 0,
                    cost: 20,
                },
                Word {
                    surface: "阿".into(),
                    left: 0,
                    right: 0,
                    cost: 10,
                },
                Word {
                    surface: "亜".into(),
                    left: 0,
                    right: 0,
                    cost: 5,
                },
            ],
        );
        dictionary.normalize_words();
        assert_eq!(dictionary.words["あ"].len(), 2);
        assert_eq!(
            dictionary.words["あ"]
                .iter()
                .find(|w| w.surface == "亜")
                .unwrap()
                .cost,
            5
        );
        dictionary.words.get_mut("あ").unwrap().push(Word {
            surface: "亜".into(),
            left: 0,
            right: 0,
            cost: 20,
        });
        let path =
            std::env::temp_dir().join(format!("kakiume-duplicate-{}.kdict", std::process::id()));
        dictionary.write_compiled(&path).unwrap(); // Older .kdict may contain duplicates.
        let loaded = Dictionary::load_compiled(&path).unwrap();
        assert_eq!(loaded.words["あ"].len(), 2);
        assert_eq!(loaded.candidates("あ", 3), vec!["亜", "阿", "あ"]);
        fs::remove_file(path).unwrap();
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
        // IPADIC rows give the most common context IDs of each part of speech.
        assert_eq!(dictionary.pos_ids(0), Some((1, 1)));
        assert_eq!(loaded.pos_ids(0), dictionary.pos_ids(0));
        let mut plain = Dictionary::load_ipadic(&dir).unwrap();
        plain.pos = Default::default();
        plain.write_compiled(&compiled).unwrap();
        let mut v1 = fs::read(&compiled).unwrap();
        v1[8..12].copy_from_slice(&1u32.to_le_bytes());
        v1.drain(12..16); // v1 had no model tag.
        assert_eq!(
            Dictionary::decode(&v1).unwrap().candidates("かんじ", 9),
            loaded.candidates("かんじ", 9)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    fn mozc_test_base() -> Dictionary {
        let mut dict = Dictionary {
            model: Model::Mozc,
            left_count: 3,
            matrix: vec![0, 5, 5, 10, 0, 0, 10, 0, 0],
            ..Default::default()
        };
        dict.pos[0] = Some((1, 1)); // 名詞 一般
        dict.pos[1] = Some((2, 2)); // 固有名詞
        dict.pos[4] = Some((2, 2)); // 名詞サ変
        for (i, (r, s, cost)) in [
            ("あ", "亜", 1000),
            ("い", "胃", 2000),
            ("う", "鵜", 3000),
            ("え", "絵", 4000),
            ("お", "尾", 5000),
            ("か", "蚊", 6000),
            ("き", "木", 7000),
            ("く", "区", 8000),
        ]
        .into_iter()
        .enumerate()
        {
            let _ = i;
            dict.max_reading = dict.max_reading.max(r.len());
            dict.words.entry(r.into()).or_default().push(Word {
                surface: s.into(),
                left: 1,
                right: 1,
                cost,
            });
        }
        dict.normalize_words();
        dict
    }

    #[test]
    fn from_mozc_tsv_keeps_mozc_costs_and_promotes_user_subset_columns() {
        let dir = std::env::temp_dir().join(format!("kakiume-tsv-dict-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let base = mozc_test_base();
        let sys_tsv = dir.join("ut.tsv");
        let user_tsv = dir.join("meme.tsv");
        fs::write(
            &sys_tsv,
            "\u{feff}# header comment\n!Microsoft IME Dictionary Tool\n\n\
             かきうめ\t1\t1\t3210\t書埋\n\
             ゆーてぃー\t0000\t0000\t8000\tUT単語\n\
             かんじ\t1\t1\t0\t誤変換\tSPELLING_CORRECTION\n",
        )
        .unwrap();
        fs::write(
            &user_tsv,
            "ねっとみーむ\tネットミーム\t固有名詞\tメモ\n\
             べんきょう\t勉強\t名詞サ変\n\
             よろしこ\tよろしくお\t顔文字\t挨拶ちかんかいわい\t痴漢界隈\t名詞\t界隈名\n\
             イキスギ\t逝き過ぎ\t感動詞\tネット用語\n",
        )
        .unwrap();
        let compiled = Dictionary::from_mozc_tsv(&base, &[&sys_tsv, &user_tsv]).unwrap();
        assert_eq!(compiled.words_of("かきうめ"), vec![("書埋".into(), 1, 1, 3210)]);
        assert_eq!(compiled.words_of("ゆーてぃー"), vec![("UT単語".into(), 1, 1, 8000)]);
        assert!(compiled.words_of("かんじ").is_empty());
        assert_eq!(compiled.words_of("ねっとみーむ")[0].0, "ネットミーム");
        assert_eq!(compiled.words_of("ねっとみーむ")[0].1, 2); // 固有名詞 ID
        assert_eq!(compiled.words_of("べんきょう")[0].1, 2); // 名詞サ変 ID
        assert_eq!(compiled.words_of("べんきょう")[0].3, 4500); // median of base [1000..8000]
        assert_eq!(compiled.words_of("よろしこ")[0].0, "よろしくお");
        assert_eq!(compiled.words_of("いきすぎ")[0].0, "逝き過ぎ");

        let bad_tsv = dir.join("bad.tsv");
        fs::write(&bad_tsv, "only_two\tcolumns\n").unwrap();
        assert!(Dictionary::from_mozc_tsv(&base, &[&bad_tsv]).is_err());

        // Custom TSV allows 2 columns as well as 3+ and 5 columns, and respects english/numbers filters.
        let custom_tsv = dir.join("custom.tsv");
        fs::write(
            &custom_tsv,
            "\u{feff}# comment\n! comment2\nてすと\tテスト\nえいご\tRust\nすうじ\t2026年\nカタカナ\t片仮名\t名詞\n",
        )
        .unwrap();
        assert_eq!(Dictionary::validate_custom_tsv(&custom_tsv).unwrap(), 4);
        let mut filtered = mozc_test_base();
        let mut dirty = HashSet::new();
        filtered
            .merge_custom_tsv(&custom_tsv, false, false, &mut dirty)
            .unwrap();
        filtered.finish_merged(dirty);
        assert_eq!(filtered.words_of("てすと")[0].0, "テスト");
        assert_eq!(filtered.words_of("かたかな")[0].0, "片仮名");
        assert!(filtered.words_of("えいご").is_empty());
        assert!(filtered.words_of("すうじ").is_empty());
        let bad_single = dir.join("single.tsv");
        fs::write(&bad_single, "missing_tab\n").unwrap();
        assert!(Dictionary::validate_custom_tsv(&bad_single).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn merge_calibrates_overlapping_and_disjoint_cost_scales_and_incompatible_ids() {
        // 1. Overlapping linear cost scale (extra is half of base and uses a distinct matrix).
        let mut base = mozc_test_base();
        let mut scaled = Dictionary {
            model: Model::Mozc,
            left_count: 3,
            matrix: vec![0; 9],
            pos: base.pos,
            ..Default::default()
        };
        for (r, s, cost) in [
            ("あ", "亜", 100),
            ("い", "胃", 200),
            ("う", "鵜", 300),
            ("え", "絵", 400),
            ("お", "尾", 500),
            ("か", "蚊", 600),
            ("き", "木", 700),
            ("く", "区", 800),
            ("しんご", "新語", 250),
        ] {
            scaled.max_reading = scaled.max_reading.max(r.len());
            scaled.words.entry(r.into()).or_default().push(Word {
                surface: s.into(),
                left: 1,
                right: 1,
                cost,
            });
        }
        // OLS slope = 10 -> clamped to 4.0? Wait: 4.0 max clamp! Check with 2x scale first:
        // Actually adjust base/extra ratio within 4x (e.g. 2x + 500):
        scaled.words.values_mut().flatten().for_each(|w| w.cost *= 5); // [500..4000] = 0.5x base!
        base.merge(&scaled).unwrap();
        // 1250 * 2 = 2500 (same scale as base [1000..8000])
        assert_eq!(base.words_of("しんご"), vec![("新語".into(), 1, 1, 2500)]);

        // 2. Disjoint dictionary with flat 0 costs does not overpower normal words.
        let mut base2 = mozc_test_base();
        let mut disjoint = Dictionary {
            model: Model::Ipadic, // Different model/dimensions too!
            left_count: 1,
            matrix: vec![0],
            ..Default::default()
        };
        disjoint.words.insert(
            "あ".into(),
            vec![Word {
                surface: "唖".into(),
                left: 0,
                right: 0,
                cost: 0,
            }],
        );
        // Zero overlap with ("あ", "亜") because reading matches "あ", wait - "亜" != "唖"!
        // Plus disjoint has flat cost 0 -> shifted to base median (4500) so "亜"(1000) still leads!
        base2.merge(&disjoint).unwrap();
        assert_eq!(base2.candidates("あ", 5), vec!["亜", "唖", "あ"]);
        assert_eq!(base2.words_of("あ")[1], ("唖".into(), 1, 1, 4500));
    }

    #[test]
    fn indexed_shards_merge_dedup_filter_and_fallback_consistently() {
        let dir = std::env::temp_dir().join(format!("kakiume-shard-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let base = mozc_test_base();
        let base_path = dir.join("base.kdict");
        base.write_compiled(&base_path).unwrap();

        let mut extra = Dictionary {
            model: Model::Mozc,
            left_count: 3,
            matrix: base.matrix.clone(),
            pos: base.pos,
            ..Default::default()
        };
        extra.words.insert(
            "あ".into(),
            vec![Word {
                surface: "亜".into(),
                left: 1,
                right: 1,
                cost: 100, // cheaper than base's 1000 -> dedup keeps min cost
            }],
        );
        extra.words.insert(
            "ご".into(),
            vec![
                Word {
                    surface: "後".into(),
                    left: 1,
                    right: 1,
                    cost: 500,
                },
                Word {
                    surface: "5".into(),
                    left: 1,
                    right: 1,
                    cost: 200,
                },
            ],
        );
        extra.words.insert(
            "てすと".into(),
            vec![Word {
                surface: "TEST".into(),
                left: 1,
                right: 1,
                cost: 200,
            }],
        );
        let extra_path = dir.join("extra.kdict");
        extra.write_compiled(&extra_path).unwrap();

        let mut incompat = Dictionary {
            model: Model::Ipadic,
            left_count: 1,
            matrix: vec![0],
            ..Default::default()
        };
        incompat.words.insert(
            "い".into(),
            vec![Word {
                surface: "異".into(),
                left: 0,
                right: 0,
                cost: 1500,
            }],
        );
        let incompat_path = dir.join("incompat.kdict");
        incompat.write_compiled(&incompat_path).unwrap();

        let mut indexed = Dictionary::load_compiled_indexed(&base_path, false, false).unwrap();
        let mut dirty = HashSet::new();
        indexed
            .merge_compiled_shards(&[&extra_path, &incompat_path], false, false, &mut dirty)
            .unwrap();
        indexed.finish_merged(dirty);

        assert_eq!(indexed.words_of("あ"), vec![("亜".into(), 1, 1, 100)]);
        assert_eq!(indexed.words_of("ご"), vec![("後".into(), 1, 1, 500)]);
        assert!(!indexed.contains_reading("てすと"));
        assert!(indexed.words_of("い").iter().any(|w| w.0 == "異"));

        fs::remove_dir_all(dir).unwrap();
    }
}
