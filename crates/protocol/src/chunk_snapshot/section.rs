use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectionStorage {
    Single,
    Indexed,
    Direct,
}

impl SectionStorage {
    pub fn from_wire(value: u8) -> Result<Self, ProtocolError> {
        match value {
            0 => Ok(Self::Single),
            1 => Ok(Self::Indexed),
            2 => Ok(Self::Direct),
            _ => Err(ProtocolError::InvalidEnum),
        }
    }

    pub fn wire(self) -> u8 {
        match self {
            Self::Single => 0,
            Self::Indexed => 1,
            Self::Direct => 2,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectionData {
    pub y: i32,
    pub storage: SectionStorage,
    pub single: u16,
    pub bits: u8,
    pub palette: Vec<u16>,
    pub packed: Vec<u64>,
}

impl SectionData {
    pub fn single(y: i32, block: u16) -> Self {
        Self {
            y,
            storage: SectionStorage::Single,
            single: block,
            bits: 0,
            palette: Vec::new(),
            packed: Vec::new(),
        }
    }

    pub fn indexed(y: i32, bits: u8, palette: Vec<u16>, packed: Vec<u64>) -> Self {
        Self {
            y,
            storage: SectionStorage::Indexed,
            single: 0,
            bits,
            palette,
            packed,
        }
    }

    pub fn direct(y: i32, packed: Vec<u64>) -> Self {
        Self {
            y,
            storage: SectionStorage::Direct,
            single: 0,
            bits: 15,
            palette: Vec::new(),
            packed,
        }
    }

    pub fn payload_bytes(&self) -> usize {
        if self.storage == SectionStorage::Single {
            2
        } else {
            self.palette.len() * 2 + self.packed.len() * 8
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.validate_shape()?;
        match self.storage {
            SectionStorage::Single => SectionView::single(self.single),
            SectionStorage::Indexed => SectionView::indexed(self.bits, &self.palette, &self.packed),
            SectionStorage::Direct => SectionView::direct(&self.packed),
        }
        .map(|_| ())
        .map_err(section_error_to_wire)
    }

    fn validate_shape(&self) -> Result<(), ProtocolError> {
        if !(0..SECTIONS_PER_CHUNK as i32).contains(&self.y) {
            return Err(ProtocolError::InvalidRange);
        }
        match self.storage {
            SectionStorage::Single => {
                if self.bits != 0 || !self.palette.is_empty() || !self.packed.is_empty() {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            SectionStorage::Indexed => {
                if !matches!(self.bits, 4 | 8) {
                    return Err(ProtocolError::InvalidEnum);
                }
                if self.single != 0
                    || self.palette.is_empty()
                    || self.palette.len() > 1 << self.bits
                    || Some(self.packed.len()) != section_words(self.bits)
                {
                    return Err(ProtocolError::InvalidRange);
                }
            }
            SectionStorage::Direct => {
                if self.bits != 15 || self.single != 0 || !self.palette.is_empty() {
                    return Err(ProtocolError::InvalidEnum);
                }
            }
        }
        Ok(())
    }
}

fn section_error_to_wire(error: DomainError) -> ProtocolError {
    match error {
        DomainError::InvalidBlock | DomainError::InvalidSectionPalette => {
            ProtocolError::InvalidEnum
        }
        _ => ProtocolError::InvalidRange,
    }
}

impl TryFrom<SectionData> for PalettedSection {
    type Error = ProtocolError;

    fn try_from(section: SectionData) -> Result<Self, ProtocolError> {
        section.validate_shape()?;
        match section.storage {
            SectionStorage::Single => PalettedSection::single(section.single),
            SectionStorage::Indexed => PalettedSection::indexed(
                section.bits,
                section.palette.into_boxed_slice(),
                section.packed.into_boxed_slice(),
            ),
            SectionStorage::Direct => PalettedSection::direct(section.packed.into_boxed_slice()),
        }
        .map_err(section_error_to_wire)
    }
}

impl TryFrom<(PalettedSection, i32)> for SectionData {
    type Error = ProtocolError;

    fn try_from((section, y): (PalettedSection, i32)) -> Result<Self, ProtocolError> {
        if !(0..SECTIONS_PER_CHUNK as i32).contains(&y) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(match section.into_parts() {
            SectionParts::Single(block) => Self::single(y, block),
            SectionParts::Indexed {
                bits,
                palette,
                words,
            } => Self::indexed(y, bits, palette.into_vec(), words.into_vec()),
            SectionParts::Direct { words } => Self::direct(y, words.into_vec()),
        })
    }
}

fn require_remaining(decoder: &ByteDecoder<'_>, need: u64) -> Result<(), ProtocolError> {
    if need > decoder.remaining() as u64 {
        return Err(ProtocolError::Truncated);
    }
    Ok(())
}

pub(super) fn decode_logical_section(
    decoder: &mut ByteDecoder<'_>,
    index: usize,
) -> Result<SectionData, ProtocolError> {
    let y = decoder.u8()?;
    if y as usize != index {
        return Err(ProtocolError::InvalidRange);
    }
    let storage = SectionStorage::from_wire(decoder.u8()?)?;
    let mut section = SectionData {
        y: i32::from(y),
        storage,
        single: 0,
        bits: 0,
        palette: Vec::new(),
        packed: Vec::new(),
    };
    match storage {
        SectionStorage::Single => {
            section.single = decoder.u16()?;
        }
        SectionStorage::Indexed => {
            section.bits = decoder.u8()?;
            if section.bits != 4 && section.bits != 8 {
                return Err(ProtocolError::InvalidEnum);
            }
            let palette_count = decoder.uvarint()?;
            if palette_count == 0 || palette_count > 1 << section.bits {
                return Err(ProtocolError::InvalidRange);
            }
            require_remaining(decoder, u64::from(palette_count) * 2 + 1)?;
            let mut seen = [false; BLOCKS_PER_SECTION];
            let mut palette = Vec::with_capacity(palette_count as usize);
            for _ in 0..palette_count {
                let id = decoder.u16()?;
                if !registered_block(id) || seen[id as usize] {
                    return Err(ProtocolError::InvalidEnum);
                }
                seen[id as usize] = true;
                palette.push(id);
            }
            let word_count = decoder.uvarint()?;
            if Some(word_count as usize) != section_words(section.bits) {
                return Err(ProtocolError::InvalidRange);
            }
            require_remaining(decoder, u64::from(word_count) * 8)?;
            section.palette = palette;
            section.packed = read_packed_words(decoder, word_count as usize)?;
        }
        SectionStorage::Direct => {
            section.bits = decoder.u8()?;
            if section.bits != 15 {
                return Err(ProtocolError::InvalidEnum);
            }
            let word_count = decoder.uvarint()?;
            if Some(word_count as usize) != section_words(15) {
                return Err(ProtocolError::InvalidRange);
            }
            require_remaining(decoder, u64::from(word_count) * 8)?;
            section.packed = read_packed_words(decoder, word_count as usize)?;
        }
    }
    section.validate()?;
    Ok(section)
}

fn read_packed_words(
    decoder: &mut ByteDecoder<'_>,
    count: usize,
) -> Result<Vec<u64>, ProtocolError> {
    let mut packed = Vec::with_capacity(count);
    for _ in 0..count {
        packed.push(decoder.u64()?);
    }
    Ok(packed)
}
