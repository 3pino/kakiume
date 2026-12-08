//! Parsers for primary-source extra dictionaries (Mozc auxiliaries, KAMPO, medical, JMdict English).
use super::{csv_fields, hiragana, Dictionary, Word};
use std::collections::HashMap;

const ONSET_VOWEL: u32 = 1 << 0;
const ONSET_K: u32 = 1 << 1;
const ONSET_G: u32 = 1 << 2;
const ONSET_S: u32 = 1 << 3;
const ONSET_Z: u32 = 1 << 4;
const ONSET_T: u32 = 1 << 5;
const ONSET_D: u32 = 1 << 6;
const ONSET_N: u32 = 1 << 7;
const ONSET_H: u32 = 1 << 8;
const ONSET_B: u32 = 1 << 9;
const ONSET_P: u32 = 1 << 10;
const ONSET_M: u32 = 1 << 11;
const ONSET_Y: u32 = 1 << 12;
const ONSET_R: u32 = 1 << 13;
const ONSET_W: u32 = 1 << 14;
const ONSET_F: u32 = 1 << 15;
const ONSET_V: u32 = 1 << 16;

fn is_valid_kana_char(ch: char) -> bool {
    matches!(ch, 'ぁ'..='ん' | 'ゔ' | 'ー' | 'ゝ' | 'ゞ')
}

/// Normalizes a kana reading to hiragana and rejects readings with unsupported characters.
pub(super) fn normalize_kana_reading(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    for ch in hiragana(raw.trim()).chars() {
        match ch {
            '～' => out.push('ー'),
            '・' | ' ' | '\u{3000}' | '\t' => continue,
            c if is_valid_kana_char(c) => out.push(c),
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

fn empty_from_base(base: &Dictionary) -> Result<Dictionary, String> {
    if base.left_count == 0
        || base.matrix.is_empty()
        || !base.matrix.len().is_multiple_of(base.left_count)
    {
        return Err("base dictionary has invalid dimensions".into());
    }
    Ok(Dictionary {
        model: base.model,
        segmenter: base.segmenter.clone(),
        words: HashMap::new(),
        matrix: base.matrix.clone(),
        left_count: base.left_count,
        max_reading: 0,
        pos: base.pos,
    })
}

fn push_word(dict: &mut Dictionary, reading: String, surface: &str, left: usize, right: usize, cost: i32) {
    if reading.is_empty() || surface.is_empty() {
        return;
    }
    dict.max_reading = dict.max_reading.max(reading.len());
    dict.words.entry(reading).or_default().push(Word {
        surface: surface.into(),
        left,
        right,
        cost,
    });
}

/// Splits UTF-8 CSV text into logical lines keeping quoted embedded newlines together.
fn csv_records(source: &str) -> Result<Vec<Vec<String>>, String> {
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut records = Vec::new();
    let mut buffer = String::new();
    let mut in_quotes = false;
    for raw_line in text.lines() {
        let mut chars = raw_line.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '"' {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
        }
        if !buffer.is_empty() {
            buffer.push('\n');
        }
        buffer.push_str(raw_line);
        if !in_quotes {
            if !buffer.trim().is_empty() {
                records.push(csv_fields(&buffer)?);
            }
            buffer.clear();
        }
    }
    if in_quotes {
        return Err("unterminated CSV quote".into());
    }
    Ok(records)
}

fn finish(mut dict: Dictionary, label: &str) -> Result<Dictionary, String> {
    if dict.words.is_empty() {
        return Err(format!("{label}: no valid dictionary entries found"));
    }
    dict.normalize_words();
    Ok(dict)
}

impl Dictionary {
    fn from_mozc_reading_list(
        base: &Dictionary,
        sources: &[&str],
        header_prefix: Option<&str>,
        surface_col: usize,
        reading_col: usize,
        cost: i32,
        label: &str,
    ) -> Result<Self, String> {
        let mut dict = empty_from_base(base)?;
        let (left, right) = base.pos_ids_for_label("名詞");
        for source in sources {
            let text = source.strip_prefix('\u{feff}').unwrap_or(source);
            for (idx, line) in text.lines().enumerate() {
                let line = line.trim_end_matches('\r');
                if line.trim().is_empty() || line.starts_with('#') {
                    continue;
                }
                if idx == 0 {
                    if let Some(prefix) = header_prefix {
                        if line.starts_with(prefix) {
                            continue;
                        }
                    }
                }
                let fields: Vec<_> = line.split('\t').collect();
                let Some(surface) = fields.get(surface_col).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let Some(readings) = fields.get(reading_col) else {
                    continue;
                };
                for raw_reading in readings.split_whitespace() {
                    if let Some(reading) = normalize_kana_reading(raw_reading) {
                        push_word(&mut dict, reading, surface, left, right, cost);
                    }
                }
            }
        }
        finish(dict, label)
    }

    /// Builds a single-kanji dictionary from Mozc's `single_kanji.tsv`.
    pub fn from_mozc_single_kanji(base: &Dictionary, tsv: &str) -> Result<Self, String> {
        let mut dict = empty_from_base(base)?;
        let (left, right) = base.pos_ids_for_label("名詞");
        let text = tsv.strip_prefix('\u{feff}').unwrap_or(tsv);
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((raw_reading, rest)) = line.split_once('\t') else {
                continue;
            };
            let cleaned_reading = raw_reading.trim().strip_suffix("(表外)").unwrap_or(raw_reading);
            let Some(reading) = normalize_kana_reading(cleaned_reading) else {
                continue;
            };
            let kanjis = rest.split('\t').next().unwrap_or("");
            // Mozc's single_kanji.tsv concatenates all kanji for a reading without spaces.
            let mut buf = [0u8; 4];
            for (rank, ch) in kanjis.chars().filter(|c| !c.is_whitespace()).enumerate() {
                let kanji = ch.encode_utf8(&mut buf);
                let cost = (8500i32 + (rank as i32) * 25).min(16_000);
                push_word(&mut dict, reading.clone(), kanji, left, right, cost);
            }
        }
        finish(dict, "single_kanji.tsv")
    }

    /// Builds an emoji dictionary from Mozc's `emoji_data.tsv` and `manual_emoji_data.tsv`.
    pub fn from_mozc_emoji(base: &Dictionary, tsvs: &[&str]) -> Result<Self, String> {
        Self::from_mozc_reading_list(base, tsvs, None, 1, 2, 9500, "emoji")
    }

    /// Builds an emoticon dictionary from Mozc's `emoticon.tsv`.
    pub fn from_mozc_emoticon(base: &Dictionary, tsv: &str) -> Result<Self, String> {
        Self::from_mozc_reading_list(base, &[tsv], Some("\tkeys"), 0, 1, 10_000, "emoticon.tsv")
    }

    /// Builds a symbol dictionary from Mozc's `symbol.tsv`.
    pub fn from_mozc_symbol(base: &Dictionary, tsv: &str) -> Result<Self, String> {
        Self::from_mozc_reading_list(base, &[tsv], Some("POS\t"), 1, 2, 9500, "symbol.tsv")
    }

    /// Builds a reading-correction dictionary from Mozc's `reading_correction.tsv`.
    /// Infers part-of-speech IDs and baseline cost from `(correct_reading, word)` in `base`.
    pub fn from_mozc_reading_correction(base: &Dictionary, tsv: &str) -> Result<Self, String> {
        const CORRECTION_PENALTY: i32 = 3000;
        let mut dict = empty_from_base(base)?;
        let default_ids = base.pos_ids_for_label("名詞");
        let default_cost = base.median_word_cost().saturating_add(CORRECTION_PENALTY);
        let text = tsv.strip_prefix('\u{feff}').unwrap_or(tsv);
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<_> = line.split('\t').collect();
            if fields.len() < 3 {
                continue;
            }
            let surface = fields[0].trim();
            let Some(error_reading) = normalize_kana_reading(fields[1]) else {
                continue;
            };
            if surface.is_empty() {
                continue;
            }
            let (left, right, cost) = normalize_kana_reading(fields[2])
                .and_then(|correct| base.words.get(&correct))
                .and_then(|words| words.iter().filter(|w| w.surface == surface).min_by_key(|w| w.cost))
                .map_or((default_ids.0, default_ids.1, default_cost), |w| {
                    (w.left, w.right, w.cost.saturating_add(CORRECTION_PENALTY))
                });
            push_word(&mut dict, error_reading, surface, left, right, cost);
        }
        finish(dict, "reading_correction.tsv")
    }

    /// Builds a Kampo prescription and crude-drug dictionary from KNApSAcK KAMPO UTF-8 CSV texts.
    pub fn from_kampo_csv(base: &Dictionary, csvs: &[&str]) -> Result<Self, String> {
        let mut dict = empty_from_base(base)?;
        let (left, right) = base.pos_ids_for_label("名詞");
        for csv in csvs {
            let records = csv_records(csv)?;
            let Some(header) = records.first() else {
                continue;
            };
            let kana_col = if header.first().is_some_and(|h| h.contains("漢方名")) {
                2
            } else {
                1
            };
            for row in records.iter().skip(1) {
                let Some(surface) = row.first().map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "-") else {
                    continue;
                };
                let Some(raw_kana) = row.get(kana_col) else {
                    continue;
                };
                let Some(reading) = normalize_kana_reading(raw_kana) else {
                    continue;
                };
                push_word(&mut dict, reading, surface, left, right, 5500);
            }
        }
        finish(dict, "KNApSAcK KAMPO")
    }

    /// Builds a clinical disease/drug dictionary from NAIST MANBYO and HYAKUYAKU UTF-8 CSV texts.
    pub fn from_medical_csv(base: &Dictionary, csvs: &[&str]) -> Result<Self, String> {
        let mut dict = empty_from_base(base)?;
        let (left, right) = base.pos_ids_for_label("名詞");
        for csv in csvs {
            let records = csv_records(csv)?;
            let Some(header) = records.first() else {
                continue;
            };
            let surface_col = header.iter().position(|h| h.trim() == "出現形").unwrap_or(0);
            let reading_col = header.iter().position(|h| h.trim() == "出現形よみ").unwrap_or(1);
            let level_col = header.iter().position(|h| h.trim() == "信頼度レベル");
            for row in records.iter().skip(1) {
                let Some(surface) = row.get(surface_col).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let Some(raw_reading) = row.get(reading_col) else {
                    continue;
                };
                let Some(reading) = normalize_kana_reading(raw_reading) else {
                    continue;
                };
                let level = level_col.and_then(|c| row.get(c)).map(|s| s.trim()).unwrap_or("");
                let cost = match level {
                    "S" | "A" => 5200,
                    "B" => 6000,
                    "C" => 6800,
                    _ => 7800,
                };
                push_word(&mut dict, reading, surface, left, right, cost);
            }
        }
        finish(dict, "MANBYO/HYAKUYAKU")
    }

    /// Builds an English loanword reading dictionary from EDRDG `JMdict_e` XML and `cmudict.dict`.
    pub fn from_jmdict_english_readings(
        base: &Dictionary,
        jmdict_xml: &str,
        cmudict_txt: &str,
    ) -> Result<Self, String> {
        let mut dict = empty_from_base(base)?;
        let (left, right) = base.pos_ids_for_label("名詞");
        let onsets = parse_cmudict_onsets(cmudict_txt);
        let mut pos = 0;
        while let Some(rel_start) = jmdict_xml[pos..].find("<entry>") {
            let start = pos + rel_start + "<entry>".len();
            let Some(rel_end) = jmdict_xml[start..].find("</entry>") else {
                break;
            };
            let entry = &jmdict_xml[start..start + rel_end];
            pos = start + rel_end + "</entry>".len();
            process_jmdict_entry(entry, &onsets, &mut dict, left, right);
        }
        finish(dict, "JMdict_e")
    }
}

fn cmu_phoneme_mask(phoneme: &str) -> u32 {
    let base = phoneme.trim_end_matches(|c: char| c.is_ascii_digit());
    match base {
        "AA" | "AE" | "AH" | "AO" | "AW" | "AY" | "EH" | "ER" | "EY" | "IH" | "IY" | "OW"
        | "OY" | "UH" | "UW" => ONSET_VOWEL,
        "K" => ONSET_K,
        "G" => ONSET_G,
        "S" | "SH" | "TH" => ONSET_S,
        "Z" | "ZH" | "JH" | "DH" => ONSET_Z,
        "T" | "CH" => ONSET_T,
        "D" => ONSET_D,
        "N" => ONSET_N,
        "HH" => ONSET_H,
        "F" => ONSET_F,
        "P" => ONSET_P,
        "B" => ONSET_B,
        "V" => ONSET_V,
        "M" => ONSET_M,
        "Y" => ONSET_Y,
        "L" | "R" => ONSET_R,
        "W" => ONSET_W,
        _ => 0,
    }
}

fn parse_cmudict_onsets(cmudict_txt: &str) -> HashMap<String, u32> {
    let mut map: HashMap<String, u32> = HashMap::with_capacity(140_000);
    for line in cmudict_txt.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(";;;") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(head) = parts.next() else {
            continue;
        };
        let Some(first_ph) = parts.next() else {
            continue;
        };
        let word = head.split('(').next().unwrap_or(head).to_ascii_lowercase();
        let mask = cmu_phoneme_mask(first_ph);
        if mask != 0 {
            *map.entry(word).or_default() |= mask;
        }
    }
    map
}

fn kana_onset_mask(first: char) -> u32 {
    match first {
        'あ' | 'お' | 'え' => ONSET_VOWEL | ONSET_H,
        'い' => ONSET_VOWEL | ONSET_Y | ONSET_H,
        'う' => ONSET_VOWEL | ONSET_W | ONSET_H,
        'か' | 'き' | 'く' | 'け' | 'こ' => ONSET_K | ONSET_T,
        'が' | 'ぎ' | 'ぐ' | 'げ' | 'ご' => ONSET_G,
        'さ' | 'し' | 'す' | 'せ' | 'そ' => ONSET_S,
        'ざ' | 'じ' | 'ず' | 'ぜ' | 'ぞ' => ONSET_Z | ONSET_D,
        'た' | 'ち' | 'つ' | 'て' | 'と' => ONSET_T | ONSET_S,
        'だ' | 'ぢ' | 'づ' | 'で' | 'ど' => ONSET_D | ONSET_Z,
        'な' | 'に' | 'ぬ' | 'ね' | 'の' => ONSET_N,
        'は' | 'ひ' | 'へ' | 'ほ' => ONSET_H | ONSET_F | ONSET_P,
        'ふ' => ONSET_H | ONSET_F | ONSET_P | ONSET_W,
        'ば' | 'び' | 'ぶ' | 'べ' | 'ぼ' | 'ゔ' => ONSET_B | ONSET_V,
        'ぱ' | 'ぴ' | 'ぷ' | 'ぺ' | 'ぽ' => ONSET_P,
        'ま' | 'み' | 'む' | 'め' | 'も' => ONSET_M,
        'や' | 'ゆ' | 'よ' => ONSET_Y | ONSET_VOWEL,
        'ら' | 'り' | 'る' | 'れ' | 'ろ' => ONSET_R,
        'わ' | 'を' => ONSET_W | ONSET_V | ONSET_VOWEL,
        _ => u32::MAX,
    }
}

fn has_non_english_lsource(entry: &str) -> bool {
    let mut pos = 0;
    while let Some(rel) = entry[pos..].find("<lsource") {
        let start = pos + rel;
        let Some(end) = entry[start..].find('>') else {
            break;
        };
        let tag = &entry[start..start + end + 1];
        if tag.contains("ls_wasei=\"y\"")
            || (tag.contains("xml:lang=\"") && !tag.contains("xml:lang=\"eng\""))
        {
            return true;
        }
        pos = start + end + 1;
    }
    false
}

fn extract_tag_texts<'a>(block: &'a str, open_prefix: &str, close: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = block[pos..].find(open_prefix) {
        let start = pos + rel;
        let Some(gt) = block[start..].find('>') else {
            break;
        };
        let attr_slice = &block[start..start + gt];
        let content_start = start + gt + 1;
        let Some(rel_end) = block[content_start..].find(close) else {
            break;
        };
        if !attr_slice.contains("g_type=\"expl\"") && !attr_slice.ends_with('/') {
            out.push(&block[content_start..content_start + rel_end]);
        }
        pos = content_start + rel_end + close.len();
    }
    out
}

fn is_valid_english_gloss(gloss: &str) -> bool {
    let bytes = gloss.as_bytes();
    if bytes.len() < 2 || bytes.len() > 28 || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'.'))
}

fn process_jmdict_entry(
    entry: &str,
    onsets: &HashMap<String, u32>,
    dict: &mut Dictionary,
    left: usize,
    right: usize,
) {
    if entry.contains("<k_ele>")
        || (!entry.contains("<re_pri>gai1</re_pri>") && !entry.contains("<re_pri>gai2</re_pri>"))
        || has_non_english_lsource(entry)
    {
        return;
    }
    let mut readings = Vec::new();
    for r_ele in extract_tag_texts(entry, "<r_ele", "</r_ele>") {
        if r_ele.contains("<re_inf>&sk;</re_inf>") {
            continue;
        }
        for reb in extract_tag_texts(r_ele, "<reb", "</reb>") {
            let trimmed = reb.trim();
            let all_katakana = !trimmed.is_empty()
                && trimmed
                    .chars()
                    .all(|c| matches!(c, 'ァ'..='ヶ' | 'ー' | '・'));
            if !all_katakana {
                continue;
            }
            if let Some(hira) = normalize_kana_reading(trimmed) {
                if hira.chars().count() >= 2 {
                    readings.push(hira);
                }
            }
        }
    }
    if readings.is_empty() {
        return;
    }
    let glosses = extract_tag_texts(entry, "<gloss", "</gloss>");
    for gloss in glosses {
        let surface = gloss.trim();
        if !is_valid_english_gloss(surface) {
            continue;
        }
        let lower = surface.to_ascii_lowercase().replace('-', " ");
        let words: Vec<_> = lower.split_whitespace().collect();
        if words.is_empty() || words.len() > 2 {
            continue;
        }
        if matches!(
            words[0],
            "a" | "an" | "the" | "to" | "of" | "in" | "on" | "at" | "for"
        ) {
            continue;
        }
        if !words.iter().all(|w| onsets.contains_key(*w)) {
            continue;
        }
        let Some(&first_onset) = onsets.get(words[0]) else {
            continue;
        };
        for reading in &readings {
            let Some(first_ch) = reading.chars().next() else {
                continue;
            };
            if (kana_onset_mask(first_ch) & first_onset) != 0 {
                push_word(dict, reading.clone(), surface, left, right, 8000);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary::Model;

    fn base_mozc() -> Dictionary {
        let mut dict = Dictionary {
            model: Model::Mozc,
            left_count: 3,
            matrix: vec![0, 5, 5, 10, 0, 0, 10, 0, 0],
            ..Default::default()
        };
        dict.pos[0] = Some((1, 1));
        dict.pos[4] = Some((2, 2));
        dict.max_reading = 12;
        dict.words.insert(
            "ふんいき".into(),
            vec![Word {
                surface: "雰囲気".into(),
                left: 1,
                right: 1,
                cost: 3400,
            }],
        );
        dict.words.insert(
            "いちおう".into(),
            vec![Word {
                surface: "一応".into(),
                left: 2,
                right: 2,
                cost: 4200,
            }],
        );
        dict
    }

    #[test]
    fn parses_mozc_single_kanji_emoji_emoticon_symbol_and_reading_correction() {
        let base = base_mozc();
        let sk = Dictionary::from_mozc_single_kanji(
            &base,
            "# header\nあ\t亜唖𠮟\nはｎ\t判\nびん(表外)\t民\n",
        )
        .unwrap();
        assert_eq!(sk.words_of("あ")[0], ("亜".into(), 1, 1, 8500));
        assert_eq!(sk.words_of("あ")[1], ("唖".into(), 1, 1, 8525));
        assert_eq!(sk.words_of("あ")[2], ("𠮟".into(), 1, 1, 8550));
        assert!(sk.words_of("はｎ").is_empty());
        assert_eq!(sk.words_of("びん")[0].0, "民");

        let emoji = Dictionary::from_mozc_emoji(
            &base,
            &[
                "23 FE0F\t#️⃣\t# しゃーぷ\tNAME\tシャープ\tdesc\tE0.6\n",
                "1F600\t😀\tえがお ニコニコ\tGRINNING FACE\t笑顔\tdesc\tE1.0\n",
            ],
        )
        .unwrap();
        assert_eq!(emoji.words_of("しゃーぷ")[0].0, "#️⃣");
        assert_eq!(emoji.words_of("にこにこ")[0].0, "😀");

        let emoticon = Dictionary::from_mozc_emoticon(
            &base,
            "\tkeys (space separated)\tcategories\n(^^)\tにこっ わ～い\tSMILE\n",
        )
        .unwrap();
        assert_eq!(emoticon.words_of("わーい")[0].0, "(^^)");

        let sym = Dictionary::from_mozc_symbol(
            &base,
            "POS\tCHAR\tReading\n記号\t※\tこめ かっちょ\n",
        )
        .unwrap();
        assert_eq!(sym.words_of("こめ")[0].0, "※");

        let rc = Dictionary::from_mozc_reading_correction(
            &base,
            "# word\terror_reading\tcorrect_reading\n\
             雰囲気\tふいんき\tふんいき\n\
             一応\tいちよう\tいちおう\n\
             この期に及んで\tこのきにおよんで\tこのごにおよんで\n",
        )
        .unwrap();
        assert_eq!(rc.words_of("ふいんき"), vec![("雰囲気".into(), 1, 1, 6400)]);
        assert_eq!(rc.words_of("いちよう"), vec![("一応".into(), 2, 2, 7200)]);
        assert_eq!(rc.words_of("このきにおよんで")[0].0, "この期に及んで");
    }

    #[test]
    fn parses_kampo_medical_and_jmdict_english_readings() {
        let base = base_mozc();
        let kampo = Dictionary::from_kampo_csv(
            &base,
            &[
                "漢方名[Kampo Name],漢方名[Rome],漢方名[Kana],文献\n安中散,anchusan,アンチュウサン,\"multi\nline\"\n",
                "生薬名 (漢字),生薬名 (カナ),慣用名\n阿膠,アキョウ,Asini\n",
            ],
        )
        .unwrap();
        assert_eq!(kampo.words_of("あんちゅうさん")[0].0, "安中散");
        assert_eq!(kampo.words_of("あきょう")[0].0, "阿膠");

        let med = Dictionary::from_medical_csv(
            &base,
            &[
                "出現形,出現形よみ,ICDコード,標準病名,信頼度レベル,頻度レベル\n\
                 糖尿病,とうにょうびょう,E14,糖尿病,S,95-100%\n\
                 間質性膀胱炎（ハンナ型）,かんしつせいぼうこうえん（はんながた）,N301,x,A,1%\n",
                "出現形,出現形よみ,一般名,信頼度レベル,頻度レベル\n\
                 ＰＳＬ,ぴーえすえる,プレドニゾロン,C,95-100%\n\
                 ＳＢＴ／ＡＢＰＣ,えすびーてぃー\u{3000}えいびーぴーしー,[AMB],B,5%\n",
            ],
        )
        .unwrap();
        assert_eq!(med.words_of("とうにょうびょう")[0], ("糖尿病".into(), 1, 1, 5200));
        assert!(med.words.values().flatten().all(|w| !w.surface.contains("ハンナ型")));
        assert_eq!(med.words_of("ぴーえすえる")[0], ("ＰＳＬ".into(), 1, 1, 6800));
        assert_eq!(
            med.words_of("えすびーてぃーえいびーぴーしー")[0],
            ("ＳＢＴ／ＡＢＰＣ".into(), 1, 1, 6000)
        );

        let xml = "\
<JMdict>
<entry>
  <r_ele><reb>アップル</reb><re_pri>gai2</re_pri></r_ele>
  <sense><gloss>apple</gloss></sense>
</entry>
<entry>
  <r_ele><reb>アース</reb><re_pri>gai1</re_pri></r_ele>
  <sense><gloss>earth</gloss><gloss>ground</gloss></sense>
</entry>
<entry>
  <r_ele><reb>アッサリ</reb><re_pri>ichi1</re_pri></r_ele>
  <sense><gloss>easily</gloss></sense>
</entry>
</JMdict>";
        let cmu = ";;; header\nAPPLE AE1 P AH0 L\nEARTH ER1 TH\nGROUND G R AW1 N D\nEASILY IY1 Z AH0 L IY0\n";
        let eng = Dictionary::from_jmdict_english_readings(&base, xml, cmu).unwrap();
        assert_eq!(eng.words_of("あっぷる")[0].0, "apple");
        assert_eq!(eng.words_of("あーす"), vec![("earth".into(), 1, 1, 8000)]);
        assert!(eng.words_of("あっさり").is_empty());
    }
}
