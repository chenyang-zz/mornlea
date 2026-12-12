use super::*;

pub(super) fn section_key(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
) -> Result<SectionKey, RenderWorldError> {
    if !(0..SECTIONS_PER_CHUNK).contains(&y) {
        return Err(RenderWorldError::Invalid);
    }
    Ok(SectionKey { dimension, x, y, z })
}

pub(super) fn column_key(
    storage_kind: u8,
    bits: u8,
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
) -> Result<ColumnKey, RenderWorldError> {
    if storage_kind != 0 || bits != 0 || y != 0 {
        return Err(RenderWorldError::Invalid);
    }
    Ok(ColumnKey { dimension, x, z })
}

pub(super) fn parse_section(
    storage_kind: u8,
    bits: u8,
    payload: &[u8],
) -> Result<SectionData, RenderWorldError> {
    let mut reader = Reader::new(payload);
    let meta = reader.take(SECTION_META_BYTES)?;
    let mut meta = Reader::new(meta);
    let single = meta.read_u16()?;
    let palette_count = usize::from(meta.read_u16()?);
    let packed_word_count = usize::from(meta.read_u16()?);
    if meta.read_u16()? != 0 || !meta.is_finished() {
        return Err(RenderWorldError::Invalid);
    }

    match storage_kind {
        STORAGE_SINGLE => {
            if bits != 0 || palette_count != 0 || packed_word_count != 0 || !reader.is_finished() {
                return Err(RenderWorldError::Invalid);
            }
            Ok(SectionData::Single(single))
        }
        STORAGE_INDEXED => {
            let expected_words = match bits {
                4 => 256,
                8 => 512,
                _ => return Err(RenderWorldError::Invalid),
            };
            let palette_limit = 1usize
                .checked_shl(u32::from(bits))
                .ok_or(RenderWorldError::Invalid)?;
            if palette_count == 0
                || palette_count > palette_limit
                || packed_word_count != expected_words
            {
                return Err(RenderWorldError::Invalid);
            }
            let palette = read_u16_values(&mut reader, palette_count)?;
            let packed_words = read_u64_values(&mut reader, packed_word_count)?;
            if !reader.is_finished() || !indexed_slots_are_valid(&packed_words, bits, palette_count)
            {
                return Err(RenderWorldError::Invalid);
            }
            Ok(SectionData::Indexed {
                bits,
                palette: Arc::from(palette.into_boxed_slice()),
                packed_words: Arc::from(packed_words.into_boxed_slice()),
            })
        }
        STORAGE_DIRECT => {
            if bits != 15 || single != 0 || palette_count != 0 || packed_word_count != 1024 {
                return Err(RenderWorldError::Invalid);
            }
            let packed_words = read_u64_values(&mut reader, packed_word_count)?;
            if !reader.is_finished()
                || packed_words
                    .iter()
                    .any(|word| word & 0xf000_0000_0000_0000 != 0)
            {
                return Err(RenderWorldError::Invalid);
            }
            Ok(SectionData::Direct {
                packed_words: Arc::from(packed_words.into_boxed_slice()),
            })
        }
        _ => Err(RenderWorldError::Invalid),
    }
}

pub(super) fn parse_column(payload: &[u8]) -> Result<Arc<[i16; COLUMN_HEIGHTS]>, RenderWorldError> {
    if payload.len() != COLUMN_PAYLOAD_BYTES {
        return Err(RenderWorldError::Invalid);
    }
    let mut reader = Reader::new(payload);
    let mut heights = [0; COLUMN_HEIGHTS];
    for height in &mut heights {
        *height = reader.read_i16()?;
    }
    if !reader.is_finished() {
        return Err(RenderWorldError::Invalid);
    }
    Ok(Arc::new(heights))
}

pub(super) fn read_u16_values(
    reader: &mut Reader<'_>,
    count: usize,
) -> Result<Vec<u16>, RenderWorldError> {
    let byte_count = count
        .checked_mul(size_of::<u16>())
        .ok_or(RenderWorldError::Invalid)?;
    let mut values = Vec::with_capacity(count);
    let mut values_reader = Reader::new(reader.take(byte_count)?);
    for _ in 0..count {
        values.push(values_reader.read_u16()?);
    }
    Ok(values)
}

pub(super) fn read_u64_values(
    reader: &mut Reader<'_>,
    count: usize,
) -> Result<Vec<u64>, RenderWorldError> {
    let byte_count = count
        .checked_mul(size_of::<u64>())
        .ok_or(RenderWorldError::Invalid)?;
    let mut values = Vec::with_capacity(count);
    let mut values_reader = Reader::new(reader.take(byte_count)?);
    for _ in 0..count {
        values.push(values_reader.read_u64()?);
    }
    Ok(values)
}

pub(super) fn indexed_slots_are_valid(words: &[u64], bits: u8, palette_count: usize) -> bool {
    let slots_per_word = 64 / usize::from(bits);
    let mask = (1u64 << bits) - 1;
    words.iter().all(|word| {
        (0..slots_per_word).all(|slot| {
            let shift = slot * usize::from(bits);
            usize::try_from((word >> shift) & mask).is_ok_and(|index| index < palette_count)
        })
    })
}

pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    pub(super) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    pub(super) fn take(&mut self, length: usize) -> Result<&'a [u8], RenderWorldError> {
        let end = self
            .offset
            .checked_add(length)
            .ok_or(RenderWorldError::Invalid)?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or(RenderWorldError::Invalid)?;
        self.offset = end;
        Ok(value)
    }

    pub(super) fn read_u8(&mut self) -> Result<u8, RenderWorldError> {
        self.take(1)?
            .first()
            .copied()
            .ok_or(RenderWorldError::Invalid)
    }

    pub(super) fn read_u16(&mut self) -> Result<u16, RenderWorldError> {
        let mut bytes = [0; size_of::<u16>()];
        bytes.copy_from_slice(self.take(size_of::<u16>())?);
        Ok(u16::from_le_bytes(bytes))
    }

    pub(super) fn read_i16(&mut self) -> Result<i16, RenderWorldError> {
        let mut bytes = [0; size_of::<i16>()];
        bytes.copy_from_slice(self.take(size_of::<i16>())?);
        Ok(i16::from_le_bytes(bytes))
    }

    pub(super) fn read_u32(&mut self) -> Result<u32, RenderWorldError> {
        let mut bytes = [0; size_of::<u32>()];
        bytes.copy_from_slice(self.take(size_of::<u32>())?);
        Ok(u32::from_le_bytes(bytes))
    }

    pub(super) fn read_i32(&mut self) -> Result<i32, RenderWorldError> {
        let mut bytes = [0; size_of::<i32>()];
        bytes.copy_from_slice(self.take(size_of::<i32>())?);
        Ok(i32::from_le_bytes(bytes))
    }

    pub(super) fn read_u64(&mut self) -> Result<u64, RenderWorldError> {
        let mut bytes = [0; size_of::<u64>()];
        bytes.copy_from_slice(self.take(size_of::<u64>())?);
        Ok(u64::from_le_bytes(bytes))
    }

    pub(super) fn is_finished(&self) -> bool {
        self.offset == self.bytes.len()
    }
}
