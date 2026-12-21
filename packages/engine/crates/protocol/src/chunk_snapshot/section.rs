use super::*;

/// Section container kinds. The values are wire-stable and the set is closed:
/// a value this version does not define is rejected rather than repaired.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectionStorage {
    /// One block ID fills the whole section.
    Single,
    /// A palette of block IDs plus bit-packed palette slots.
    Indexed,
    /// Bit-packed block IDs with no palette.
    Direct,
}

impl SectionStorage {
    /// Reads a section container kind from its wire byte.
    pub fn from_wire(value: u8) -> Result<Self, ProtocolError> {
        match value {
            0 => Ok(Self::Single),
            1 => Ok(Self::Indexed),
            2 => Ok(Self::Direct),
            _ => Err(ProtocolError::InvalidEnum),
        }
    }

    /// The wire byte of a section container kind.
    pub fn wire(self) -> u8 {
        match self {
            Self::Single => 0,
            Self::Indexed => 1,
            Self::Direct => 2,
        }
    }
}

/// One paletted section container of a chunk column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectionData {
    /// Section index inside the chunk column, `0..SECTIONS_PER_CHUNK`.
    pub y: i32,
    /// Container kind, which decides which of the remaining fields are live.
    pub storage: SectionStorage,
    /// The single block ID of a `Single` section; zero otherwise.
    pub single: u16,
    /// Bits per packed slot. Zero for `Single`, 4 or 8 for `Indexed`, and 15
    /// for `Direct`.
    pub bits: u8,
    /// Palette of a `Indexed` section, indexed by the packed slots. Empty for
    /// the other kinds.
    pub palette: Vec<u16>,
    /// Packed slots of an `Indexed` or `Direct` section. Empty for `Single`.
    pub packed: Vec<u64>,
}

impl SectionData {
    /// Builds a validated single-block section.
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

    /// Builds a validated paletted section. The caller owns the bits-per-slot
    /// choice, which the validation gate then pins to 4 or 8.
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

    /// Builds a validated direct section, which is always 15 bits per slot.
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

    /// Byte length of the section's compressed payload, the part the Go
    /// `PayloadBytes` counts towards the logical snapshot size.
    pub fn payload_bytes(&self) -> usize {
        if self.storage == SectionStorage::Single {
            2
        } else {
            self.palette.len() * 2 + self.packed.len() * 8
        }
    }

    /// The single validation gate shared by `ChunkSnapshot::new` and
    /// `ChunkSnapshot::decode_logical`.
    ///
    /// A section must not carry a field that does not belong to its container
    /// kind, every packed slot must resolve inside the palette or the
    /// registered block range, and a direct word must not carry bits above its
    /// 15-bit slot. Rejecting the combination instead of ignoring it keeps a
    /// partially described section from being silently reinterpreted.
    ///
    /// A block number that is not registered is the `InvalidEnum` boundary the
    /// registered-block predicate owns. The two value-range boundaries — a
    /// packed slot naming an entry beyond the palette and a direct word
    /// carrying bits above its slot — report `InvalidRange`, matching the Go
    /// validator's own messages for the same conditions
    /// (`palette slot ... exceeds palette length`, `unused high bits`), which
    /// the corpus publishes as the `invalid-value` category.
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
                // Bad lengths are reported before inspecting palette entries.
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

/// Moves one wire section container into the checked domain section.
///
/// The palette and the packed words move between the two representations
/// without expanding the 4096 cells into block IDs, without sorting the
/// palette and without recompressing the slots, so a conversion is lossless
/// and bounded. The wire `y` field is the section's array position and is not
/// part of the domain value; `ChunkSnapshot::validate` pins it to the column
/// order before a conversion runs.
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

/// Moves one checked domain section back into its wire container.
///
/// The caller supplies the section index separately, because the domain
/// carries the column as a fixed array where the position is implicit while
/// the wire states each section's `y`.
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

/// Rejects a declared field count the remaining logical payload cannot back,
/// before the matching buffer is allocated.
fn require_remaining(decoder: &ByteDecoder<'_>, need: u64) -> Result<(), ProtocolError> {
    if need > decoder.remaining() as u64 {
        return Err(ProtocolError::Truncated);
    }
    Ok(())
}

/// Decodes one section container and validates it in place.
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
            // One byte for the word count follows the palette, so the bound
            // covers both before either buffer exists.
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

/// Reads the section's packed words after the caller has proved they fit.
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
