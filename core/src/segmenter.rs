//! Optional Mozc-style boundary model compiled from the same id.def as the lexicon.
//! Accepts MSGM v1, the documented segmenter data emitted by JapaneseKeyboard's
//! Mozc rule compiler. Data is bundled inside a .kdict; the IME needs no extra file.
#[derive(Debug, Clone)]
pub struct Segmenter {
    raw: Vec<u8>,
    l_classes: Vec<u16>, // previous token's right ID
    r_classes: Vec<u16>, // next token's left ID
    l_count: usize,
    bits: Vec<u8>,
    penalties: Vec<u16>, // prefix[2*id], suffix[2*id+1]
}

impl Segmenter {
    pub fn parse(raw: Vec<u8>, word_ids: usize) -> Result<Self, String> {
        if raw.len() > 256 * 1024 {
            return Err("segmenter data too large".into());
        }
        let mut offset = 0;
        fn take<'a>(data: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8], String> {
            let end = pos.checked_add(len).ok_or("segmenter size overflow")?;
            let bytes = data.get(*pos..end).ok_or("truncated segmenter data")?;
            *pos = end;
            Ok(bytes)
        }
        fn u32_at(data: &[u8], pos: &mut usize) -> Result<usize, String> {
            Ok(u32::from_le_bytes(take(data, pos, 4)?.try_into().unwrap()) as usize)
        }
        if take(&raw, &mut offset, 4)? != b"MSGM" || u32_at(&raw, &mut offset)? != 1 {
            return Err("unsupported Mozc segmenter data".into());
        }
        let l_count = u32_at(&raw, &mut offset)?;
        let r_count = u32_at(&raw, &mut offset)?;
        let l_size = u32_at(&raw, &mut offset)?;
        let r_size = u32_at(&raw, &mut offset)?;
        let bits_size = u32_at(&raw, &mut offset)?;
        let penalty_size = u32_at(&raw, &mut offset)?;
        if word_ids == 0
            || l_size < word_ids
            || r_size < word_ids
            || l_size > word_ids + 16
            || r_size > word_ids + 16
            || l_count == 0
            || r_count == 0
            || l_count > 512
            || r_count > 512
            || bits_size < (l_count * r_count).div_ceil(8)
            || bits_size > 65536
            || penalty_size < 2 * word_ids
            || penalty_size > 2 * l_size
            || l_size != r_size
        {
            return Err("segmenter dimensions do not match dictionary IDs".into());
        }
        fn read_u16s(raw: &[u8], pos: &mut usize, count: usize) -> Result<Vec<u16>, String> {
            let bytes = take(raw, pos, count * 2)?;
            Ok(bytes
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect())
        }
        let l_classes = read_u16s(&raw, &mut offset, l_size)?;
        let r_classes = read_u16s(&raw, &mut offset, r_size)?;
        if l_classes.iter().any(|&v| v as usize >= l_count)
            || r_classes.iter().any(|&v| v as usize >= r_count)
        {
            return Err("invalid segmenter class".into());
        }
        let bits = take(&raw, &mut offset, bits_size)?.to_vec();
        let penalties = read_u16s(&raw, &mut offset, penalty_size)?;
        if offset != raw.len() {
            return Err("unexpected segmenter trailing bytes".into());
        }
        Ok(Self {
            raw,
            l_classes,
            r_classes,
            l_count,
            bits,
            penalties,
        })
    }
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }
    pub fn boundary(&self, right: usize, left: usize) -> bool {
        let index = self.l_classes[right] as usize + self.l_count * self.r_classes[left] as usize;
        self.bits[index / 8] & (1 << (index % 8)) != 0
    }
    pub fn prefix(&self, left: usize) -> i64 {
        i64::from(self.penalties[2 * left])
    }
    pub fn suffix(&self, right: usize) -> i64 {
        i64::from(self.penalties[2 * right + 1])
    }

    /// Bundled default Mozc segmenter for standard `id.def` (2672 POS IDs).
    /// Used when an existing Mozc `.kdict` was compiled without `MSGM` data.
    pub fn mozc_default(word_ids: usize) -> Option<Self> {
        const DEFAULT_MSGM: &[u8] = include_bytes!("mozc_segmenter.msgm");
        if word_ids != 2672 {
            return None;
        }
        Self::parse(DEFAULT_MSGM.to_vec(), word_ids).ok()
    }

    /// Compiles Mozc `id.def`, `special_pos.def`, `segmenter.def`, and `boundary.def`
    /// into an MSGM v1 segmenter matching `gen_segmenter_code.py` / `gen_boundary_data.py`.
    pub fn compile_mozc_rules(
        id_def: &str,
        special_pos_def: &str,
        segmenter_def: &str,
        boundary_def: &str,
    ) -> Result<Self, String> {
        let mut features: Vec<String> = Vec::new();
        for (idx, line) in id_def.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let mut fields = trimmed.split_whitespace();
            let id_str = fields.next().ok_or("id.def: missing POS ID")?;
            let feature = fields.next().ok_or("id.def: missing POS feature")?;
            let id: usize = id_str.parse().map_err(|_| "id.def: invalid POS ID")?;
            if id != idx && id != features.len() {
                return Err(format!("id.def: non-sequential POS ID {id}"));
            }
            features.push(feature.to_owned());
        }
        let word_ids = features.len();
        if word_ids == 0 {
            return Err("id.def: empty POS table".into());
        }
        for line in special_pos_def.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let feature = trimmed
                .split_whitespace()
                .next()
                .ok_or("special_pos.def: invalid line")?;
            features.push(feature.to_owned());
        }
        let total_ids = features.len();
        if total_ids > word_ids + 16 {
            return Err("special_pos.def: too many special POS entries".into());
        }

        // Parse segmenter.def rules in order (first match wins, default true).
        let mut seg_rules: Vec<(Option<Pattern>, Option<Pattern>, bool)> = Vec::new();
        for line in segmenter_def.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if parts.len() != 3 {
                return Err(format!("segmenter.def: invalid rule: {trimmed}"));
            }
            let left = (parts[0] != "*")
                .then(|| Pattern::parse(parts[0], false))
                .transpose()?;
            let right = (parts[1] != "*")
                .then(|| Pattern::parse(parts[1], false))
                .transpose()?;
            let is_boundary = match parts[2].to_ascii_lowercase().as_str() {
                "true" => true,
                "false" => false,
                _ => return Err(format!("segmenter.def: invalid bool: {}", parts[2])),
            };
            seg_rules.push((left, right, is_boundary));
        }

        let mut left_matches = Vec::with_capacity(total_ids);
        let mut right_matches = Vec::with_capacity(total_ids);
        for feature in &features {
            left_matches.push(
                seg_rules
                    .iter()
                    .map(|(l, _, _)| l.as_ref().is_none_or(|p| p.matches(feature)))
                    .collect::<Vec<_>>(),
            );
            right_matches.push(
                seg_rules
                    .iter()
                    .map(|(_, r, _)| r.as_ref().is_none_or(|p| p.matches(feature)))
                    .collect::<Vec<_>>(),
            );
        }

        // Evaluate the full boundary matrix and compress identical rows/columns.
        let mut matrix = vec![true; total_ids * total_ids];
        for rid in 1..total_ids {
            for lid in 1..total_ids {
                let b = seg_rules
                    .iter()
                    .enumerate()
                    .find(|(k, _)| left_matches[rid][*k] && right_matches[lid][*k])
                    .is_none_or(|(_, (_, _, res))| *res);
                matrix[rid * total_ids + lid] = b;
            }
        }

        let mut l_rows: Vec<Vec<bool>> = Vec::new();
        let mut l_classes: Vec<u16> = Vec::with_capacity(total_ids);
        for rid in 0..total_ids {
            let row = matrix[rid * total_ids..(rid + 1) * total_ids].to_vec();
            let class = if let Some(pos) = l_rows.iter().position(|r| *r == row) {
                pos
            } else {
                l_rows.push(row);
                l_rows.len() - 1
            };
            l_classes.push(u16::try_from(class).map_err(|_| "l_class overflow")?);
        }

        let mut r_cols: Vec<Vec<bool>> = Vec::new();
        let mut r_classes: Vec<u16> = Vec::with_capacity(total_ids);
        for lid in 0..total_ids {
            let col: Vec<bool> = (0..total_ids).map(|rid| matrix[rid * total_ids + lid]).collect();
            let class = if let Some(pos) = r_cols.iter().position(|c| *c == col) {
                pos
            } else {
                r_cols.push(col);
                r_cols.len() - 1
            };
            r_classes.push(u16::try_from(class).map_err(|_| "r_class overflow")?);
        }

        let l_count = l_rows.len();
        let r_count = r_cols.len();
        if l_count > 512 || r_count > 512 {
            return Err(format!(
                "segmenter classes exceed 512 limit ({l_count} x {r_count})"
            ));
        }

        let bits_size = (l_count * r_count).div_ceil(8);
        let mut bits = vec![0u8; bits_size];
        for (l_class, row) in l_rows.iter().enumerate() {
            for (lid, &is_b) in row.iter().enumerate() {
                if is_b {
                    let index = l_class + l_count * r_classes[lid] as usize;
                    bits[index / 8] |= 1 << (index % 8);
                }
            }
        }

        // Compile boundary.def PREFIX and SUFFIX penalties.
        let mut prefix_rules: Vec<(Pattern, u16)> = Vec::new();
        let mut suffix_rules: Vec<(Pattern, u16)> = Vec::new();
        for line in boundary_def.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if parts.len() != 3 {
                return Err(format!("boundary.def: invalid rule: {trimmed}"));
            }
            let cost: u16 = parts[2]
                .parse()
                .map_err(|_| format!("boundary.def: invalid penalty: {}", parts[2]))?;
            let pat = Pattern::parse(parts[1], true)?;
            match parts[0] {
                "PREFIX" => prefix_rules.push((pat, cost)),
                "SUFFIX" => suffix_rules.push((pat, cost)),
                _ => return Err(format!("boundary.def: unknown label: {}", parts[0])),
            }
        }

        let mut penalties = Vec::with_capacity(2 * total_ids);
        for feature in &features[..word_ids] {
            let p_cost = prefix_rules
                .iter()
                .find(|(pat, _)| pat.matches(feature))
                .map_or(0, |(_, cost)| *cost);
            let s_cost = suffix_rules
                .iter()
                .find(|(pat, _)| pat.matches(feature))
                .map_or(0, |(_, cost)| *cost);
            penalties.push(p_cost);
            penalties.push(s_cost);
        }
        penalties.resize(2 * total_ids, 0);

        let mut raw = Vec::new();
        raw.extend_from_slice(b"MSGM");
        for v in [
            1u32,
            l_count as u32,
            r_count as u32,
            total_ids as u32,
            total_ids as u32,
            bits_size as u32,
            (2 * total_ids) as u32,
        ] {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        for v in l_classes.iter().chain(r_classes.iter()) {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        raw.extend_from_slice(&bits);
        for v in &penalties {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        Self::parse(raw, word_ids)
    }
}

#[derive(Debug, Clone)]
enum PatToken {
    Literal(String),
    WildField, // `[^,]+`
    AnyOf(Vec<Vec<PatToken>>),
    CommaOrEnd, // `(?:,|$)`
    End,        // `$`
}

#[derive(Debug, Clone)]
struct Pattern {
    tokens: Vec<PatToken>,
}

impl Pattern {
    fn parse(raw: &str, boundary_mode: bool) -> Result<Self, String> {
        let s = raw.strip_prefix('^').unwrap_or(raw);
        let has_trailing_comma = boundary_mode && s.ends_with(',');
        let (mut tokens, rest) = Self::parse_seq(s, false)?;
        if !rest.is_empty() {
            return Err(format!("unexpected trailing character in pattern: {raw}"));
        }
        if boundary_mode && !has_trailing_comma {
            tokens.push(PatToken::CommaOrEnd);
        }
        Ok(Self { tokens })
    }

    fn parse_seq(mut s: &str, in_group: bool) -> Result<(Vec<PatToken>, &str), String> {
        let mut tokens = Vec::new();
        let mut lit = String::new();
        while let Some(ch) = s.chars().next() {
            if in_group && (ch == '|' || ch == ')') {
                break;
            }
            s = &s[ch.len_utf8()..];
            match ch {
                '*' => {
                    if !lit.is_empty() {
                        tokens.push(PatToken::Literal(std::mem::take(&mut lit)));
                    }
                    tokens.push(PatToken::WildField);
                }
                '$' => {
                    if !lit.is_empty() {
                        tokens.push(PatToken::Literal(std::mem::take(&mut lit)));
                    }
                    tokens.push(PatToken::End);
                }
                '(' => {
                    if !lit.is_empty() {
                        tokens.push(PatToken::Literal(std::mem::take(&mut lit)));
                    }
                    let mut alts = Vec::new();
                    loop {
                        let (alt, rest) = Self::parse_seq(s, true)?;
                        alts.push(alt);
                        if let Some(after) = rest.strip_prefix('|') {
                            s = after;
                        } else if let Some(after) = rest.strip_prefix(')') {
                            s = after;
                            break;
                        } else {
                            return Err("unclosed '(' in pattern".into());
                        }
                    }
                    tokens.push(PatToken::AnyOf(alts));
                }
                _ => lit.push(ch),
            }
        }
        if !lit.is_empty() {
            tokens.push(PatToken::Literal(lit));
        }
        Ok((tokens, s))
    }

    fn matches(&self, text: &str) -> bool {
        Self::match_seq(&self.tokens, text)
    }

    fn match_seq(tokens: &[PatToken], text: &str) -> bool {
        let Some((first, rest)) = tokens.split_first() else {
            return true;
        };
        match first {
            PatToken::Literal(lit) => text
                .strip_prefix(lit.as_str())
                .is_some_and(|tail| Self::match_seq(rest, tail)),
            PatToken::WildField => {
                // Match non-empty span of non-comma characters (greedy backtracking).
                let max = text.find(',').unwrap_or(text.len());
                if max == 0 {
                    return false;
                }
                for (idx, _) in text[..max].char_indices().rev() {
                    let end = idx + text[idx..].chars().next().unwrap().len_utf8();
                    if Self::match_seq(rest, &text[end..]) {
                        return true;
                    }
                }
                false
            }
            PatToken::AnyOf(alts) => alts.iter().any(|alt| {
                let mut combined = Vec::with_capacity(alt.len() + rest.len());
                combined.extend_from_slice(alt);
                combined.extend_from_slice(rest);
                Self::match_seq(&combined, text)
            }),
            PatToken::CommaOrEnd => {
                if text.is_empty() {
                    Self::match_seq(rest, "")
                } else if let Some(tail) = text.strip_prefix(',') {
                    Self::match_seq(rest, tail)
                } else {
                    false
                }
            }
            PatToken::End => text.is_empty() && Self::match_seq(rest, ""),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut bytes = b"MSGM".to_vec();
        for value in [1u32, 2, 2, 3, 3, 1, 6] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0u16, 1, 0, 0, 1, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.push(0b0000_1000); // boundary between right ID 1 and left ID 1
        for value in [0u16, 0, 100, 200, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn parser_and_lookup() {
        let bytes = fixture();
        let data = Segmenter::parse(bytes.clone(), 2).unwrap();
        assert!(data.boundary(1, 1));
        assert!(!data.boundary(0, 1));
        assert_eq!(data.prefix(1), 100);
        assert_eq!(data.suffix(1), 200);
        assert!(Segmenter::parse(bytes[..bytes.len() - 1].to_vec(), 2).is_err());
        assert!(Segmenter::parse(bytes, 4).is_err());
    }

    #[test]
    fn mozc_default_loads_and_merges_verb_auxiliary() {
        assert!(Segmenter::mozc_default(100).is_none());
        let seg = Segmenter::mozc_default(2672).expect("bundled Mozc segmenter");
        // BOS/EOS always allow boundary; verb (694: 一段未然 / 698: 一段未然・出) + ない (204) merges.
        assert!(seg.boundary(0, 204));
        assert!(seg.boundary(694, 0));
        assert!(!seg.boundary(694, 204));
        assert!(!seg.boundary(698, 204));
        // 格助詞「で」(370) heading a bunsetsu carries a strong prefix penalty.
        assert!(seg.prefix(370) >= 2000);
    }

    #[test]
    fn compile_mozc_rules_matches_mozc_semantics() {
        let id_def = "\
0 BOS/EOS,*,*,*,*,*,*
1 動詞,自立,*,*,一段,未然形,*
2 助動詞,*,*,*,特殊・ナイ,基本形,ない
3 助動詞,*,*,*,形容詞・イ段,*,無い
4 名詞,一般,*,*,*,*,*
";
        let special_pos = "特殊,郵便番号\n";
        let segmenter_def = "\
# Empty and comment lines are ignored.
* 助動詞,*,*,*,形容詞・イ段,*,無い true
* ^(助詞|助動詞) false
^名詞 * true
";
        let boundary_def = "\
PREFIX 動詞,自立 100
PREFIX 助動詞,*,*,*,*,基本形,* 1310
SUFFIX 名詞,一般, 463
";
        let seg = Segmenter::compile_mozc_rules(id_def, special_pos, segmenter_def, boundary_def)
            .unwrap();
        assert!(seg.boundary(0, 2)); // BOS -> anything
        assert!(seg.boundary(1, 0)); // anything -> EOS
        assert!(!seg.boundary(1, 2)); // verb + ない -> same bunsetsu
        assert!(seg.boundary(1, 3)); // verb + 無い -> first rule (split) wins
        assert!(seg.boundary(4, 4)); // noun + noun -> split
        assert_eq!(seg.prefix(1), 100);
        assert_eq!(seg.prefix(2), 1310);
        assert_eq!(seg.prefix(4), 0);
        assert_eq!(seg.suffix(4), 463);
        assert_eq!(seg.prefix(5), 0); // special POS has zero penalties
    }
}
