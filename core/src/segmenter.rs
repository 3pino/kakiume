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
}
