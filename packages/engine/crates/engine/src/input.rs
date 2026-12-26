use crate::native::contracts::KernelError;

const BLOCKS_BYTES: usize = 27 * 4096 * 2;
const HEIGHTS_PRESENT_BYTES: usize = 9;
const HEIGHTS_BYTES: usize = 9 * 256 * 2;
/// Byte size of one serialized registry entry.
///
/// Little-endian layout (20 bytes total): `id: u16` | `opaque: u8`
/// | `emission: u8` | `material: [u16; 6]` | `fluid_height: u8`
/// | `light_attenuation: u8` | `block_top_raw: u8` | `model: u8`.
///
/// Semantics of the trailing four single-byte fields:
///
/// - `fluid_height`: isolated 4-bit raw fluid height `h_raw` (actual height
///   `(h_raw + 1) / 16`). `0` is the non-fluid sentinel because valid fluids
///   satisfy `h_raw = 14 - level` with `level <= 7`, so real values always fall
///   in `7..=14`. The mesher consumes `h_raw` directly without interpreting
///   fluid levels.
/// - `light_attenuation`: dampening (0 or 1). Water stops direct sun and
///   accepts both propagated channels at the minimum cost of one level.
/// - `block_top_raw`: 4-bit raw top height `(h_raw + 1) / 16` for short blocks
///   using the mesher's constant corner-height path. `0` is the full-cube
///   sentinel; `1..=14` lowers the top edge of visible faces (e.g. farmland
///   uses 14 for 15/16 height); `15` is rejected so non-zero uniquely means
///   short block. Mutually exclusive with `fluid_height` (checked in
///   `RegistryView::validate`).
/// - `model`: closed model tag set. `0` means default (no model override;
///   full cubes, short blocks, fluids, and plants follow their standard paths);
///   `1..=5` select torch forms (1 = standing, 2..=5 = wall +X/-X/+Z/-Z);
///   `6` selects bed half-height slab geometry (orientation is encoded in
///   per-variant face materials); higher values are rejected.
const REGISTRY_ENTRY_BYTES: usize = 20;
/// Maximum number of entries allowed in a mesh registry snapshot.
///
/// 96 is a capacity ceiling with headroom above the active registered block
/// count so adding blocks does not immediately break the wire ABI.
/// Callers encoding the binary mesh input must stay within this limit.
///
/// Note: the factor 27 in `BLOCKS_BYTES = 27 * 4096 * 2` is the 3x3x3 section
/// neighborhood count and is unrelated to this constant.
pub(crate) const MAX_REGISTRY_ENTRIES: usize = 96;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InputError {
    Input,
    Registry,
    Emission,
}

impl From<InputError> for KernelError {
    /// Maps the byte parser's rejection categories onto the typed kernel
    /// error the native lanes surface to callers.
    fn from(error: InputError) -> Self {
        match error {
            InputError::Input => Self::InvalidInput,
            InputError::Registry => Self::InvalidRegistry,
            InputError::Emission => Self::EmissionOutOfRange,
        }
    }
}

/// Structural registry rule shared by the byte parser and the typed lane:
/// `1..=96` entries whose visibility table holds exactly `R * ceil(R / 64)`
/// words — one bit per ordered (id, adjacent id) pair.
///
/// Returns the required total word count. The upper bound is a cross-language
/// hand-synchronized capacity; Go keeps the matching
/// `nativeMaxRegistryEntries` and the capacity sync test feeds a full table
/// through this check.
pub(crate) fn check_registry_shape(count: usize) -> Result<usize, InputError> {
    if count == 0 || count > MAX_REGISTRY_ENTRIES {
        return Err(InputError::Registry);
    }
    Ok(count * count.div_ceil(64))
}

/// One registry entry's semantic fields, decoded from either lane's storage.
///
/// The byte lane decodes the 20-byte record and the typed lane reads the
/// contract fields; both then run the single range check below, so the two
/// lanes cannot drift apart.
pub(crate) struct RegistryEntrySpec {
    pub(crate) id: u16,
    pub(crate) opaque: u8,
    pub(crate) emission: u8,
    pub(crate) fluid_height: u8,
    pub(crate) light_attenuation: u8,
    pub(crate) block_top_raw: u8,
    pub(crate) model: u8,
}

/// Validates one entry in table order plus every semantic range.
///
/// `previous` is the preceding accepted id: ids must strictly increase, which
/// the binary-search lookups rely on. `reject_overbright` is only cleared by
/// the light unit tests' over-bright fixture; production callers keep it set.
///
/// Field domains, in the order they are checked:
///
/// - `opaque` is a two-value flag (`0`/`1`).
/// - `emission` is a 4-bit light level; `16` is out of range.
/// - `fluid_height` is a 4-bit height raw value plus the `0` "not fluid"
///   sentinel, so the legal domain is `0..=14`. `15` is reserved for the
///   mesher's "fluid above too" full-cell case and must never be baked into an
///   entry, which would otherwise paint a full-cell surface from a wrong entry.
/// - `light_attenuation` is either 0 or 1. Both give a propagation cost of 1.
/// - `block_top_raw` is a 4-bit top-height raw value with the `0` "full cube"
///   sentinel; the legal domain is `0..=14` and `15` cannot express any legal
///   geometry (full cubes must write the sentinel).
/// - `fluid_height` and `block_top_raw` are mutually exclusive: fluid corner
///   heights are computed from the neighborhood while short blocks are driven
///   by the constant field, so one entry must not carry both meanings.
/// - `model` is the closed tag set `0..=6` (default, the five torch forms and
///   the bed); unknown tags would silently fall back to default geometry.
pub(crate) fn check_registry_entry(
    previous: Option<u16>,
    entry: RegistryEntrySpec,
    reject_overbright: bool,
) -> Result<(), InputError> {
    if previous.is_some_and(|previous| previous >= entry.id) || entry.opaque > 1 {
        return Err(InputError::Registry);
    }
    if reject_overbright && entry.emission > 15 {
        return Err(InputError::Emission);
    }
    if entry.fluid_height > 14 {
        return Err(InputError::Registry);
    }
    if entry.light_attenuation > 1 {
        return Err(InputError::Registry);
    }
    if entry.block_top_raw > 14 {
        return Err(InputError::Registry);
    }
    if entry.fluid_height != 0 && entry.block_top_raw != 0 {
        return Err(InputError::Registry);
    }
    if entry.model > 6 {
        return Err(InputError::Registry);
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct MeshInput<'a> {
    pub section_origin_y: i32,
    pub air_id: u16,
    pub barrier_id: u16,
    pub blocks: &'a [u8],
    pub heights_present: &'a [u8],
    pub heights: &'a [u8],
    pub registry: RegistryView<'a>,
}

impl<'a> MeshInput<'a> {
    #[cfg(test)]
    pub(crate) fn parse(input: &'a [u8]) -> Result<Self, InputError> {
        let parsed = Self::parse_structural(input)?;
        parsed.validate_registry(true)?;
        Ok(parsed)
    }

    #[cfg(test)]
    pub(crate) fn parse_allowing_overbright(input: &'a [u8]) -> Result<Self, InputError> {
        let parsed = Self::parse_structural(input)?;
        parsed.validate_registry(false)?;
        Ok(parsed)
    }

    pub(crate) fn parse_structural(input: &'a [u8]) -> Result<Self, InputError> {
        if input.len() < 16 || &input[0..4] != b"MGM1" {
            return Err(InputError::Input);
        }
        let registry_count = usize::from(read_u16(input, 8));
        let words_per_row = usize::from(read_u16(input, 10));
        // After the shape check `registry_count <= 96`, so the wire table length
        // `count * words_per_row` cannot overflow this multiplication.
        let required_words = check_registry_shape(registry_count)?;
        if registry_count * words_per_row != required_words {
            return Err(InputError::Registry);
        }
        let registry_bytes = registry_count
            .checked_mul(REGISTRY_ENTRY_BYTES)
            .ok_or(InputError::Input)?;
        let visibility_bytes = registry_count
            .checked_mul(words_per_row)
            .and_then(|words| words.checked_mul(8))
            .ok_or(InputError::Input)?;
        let expected = 16usize
            .checked_add(BLOCKS_BYTES)
            .and_then(|n| n.checked_add(HEIGHTS_PRESENT_BYTES))
            .and_then(|n| n.checked_add(HEIGHTS_BYTES))
            .and_then(|n| n.checked_add(registry_bytes))
            .and_then(|n| n.checked_add(visibility_bytes))
            .ok_or(InputError::Input)?;
        if input.len() != expected {
            return Err(InputError::Input);
        }

        let blocks_end = 16 + BLOCKS_BYTES;
        let present_end = blocks_end + HEIGHTS_PRESENT_BYTES;
        let heights_end = present_end + HEIGHTS_BYTES;
        if input[blocks_end..present_end]
            .iter()
            .any(|&present| present > 1)
        {
            return Err(InputError::Input);
        }
        let entries_end = heights_end + registry_bytes;
        let registry = RegistryView {
            entries: &input[heights_end..entries_end],
            #[cfg(test)]
            visibility: &input[entries_end..],
            count: registry_count,
            #[cfg(test)]
            words_per_row,
        };
        let air_id = read_u16(input, 12);
        let barrier_id = read_u16(input, 14);

        Ok(Self {
            section_origin_y: read_i32(input, 4),
            air_id,
            barrier_id,
            blocks: &input[16..blocks_end],
            heights_present: &input[blocks_end..present_end],
            heights: &input[present_end..heights_end],
            registry,
        })
    }

    pub(crate) fn validate_registry(&self, reject_overbright: bool) -> Result<(), InputError> {
        if self.air_id == self.barrier_id {
            return Err(InputError::Registry);
        }
        self.registry
            .validate(self.air_id, self.barrier_id, reject_overbright)
    }

    pub(crate) fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        match typed_cell_index(x, y, z) {
            Some(index) => read_u16(self.blocks, index * 2),
            None => self.barrier_id,
        }
    }

    pub(crate) fn column_height(&self, x: i32, z: i32) -> Option<i16> {
        let (column, cell) = typed_height_slot(x, z)?;
        (self.heights_present[column] != 0)
            .then(|| read_i16(self.heights, (column * 256 + cell) * 2))
    }
}

#[derive(Debug)]
pub(crate) struct RegistryView<'a> {
    entries: &'a [u8],
    #[cfg(test)]
    visibility: &'a [u8],
    count: usize,
    #[cfg(test)]
    words_per_row: usize,
}

impl RegistryView<'_> {
    fn validate(
        &self,
        air_id: u16,
        barrier_id: u16,
        reject_overbright: bool,
    ) -> Result<(), InputError> {
        let mut previous = None;
        let mut has_air = false;
        let mut has_barrier = false;
        for index in 0..self.count {
            let offset = index * REGISTRY_ENTRY_BYTES;
            let id = read_u16(self.entries, offset);
            // Every per-field range lives in `check_registry_entry` so the byte
            // lane and the typed lane reject exactly the same tables.
            check_registry_entry(
                previous,
                RegistryEntrySpec {
                    id,
                    opaque: self.entries[offset + 2],
                    emission: self.entries[offset + 3],
                    fluid_height: self.entries[offset + 16],
                    light_attenuation: self.entries[offset + 17],
                    block_top_raw: self.entries[offset + 18],
                    model: self.entries[offset + 19],
                },
                reject_overbright,
            )?;
            has_air |= id == air_id;
            has_barrier |= id == barrier_id;
            previous = Some(id);
        }
        if !has_air || !has_barrier {
            return Err(InputError::Registry);
        }
        Ok(())
    }
}

#[cfg(test)]
impl RegistryView<'_> {
    fn index(&self, id: u16) -> Option<usize> {
        let mut low = 0;
        let mut high = self.count;
        while low < high {
            let middle = low + (high - low) / 2;
            match read_u16(self.entries, middle * REGISTRY_ENTRY_BYTES).cmp(&id) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }

    pub(crate) fn opaque(&self, id: u16) -> bool {
        self.index(id)
            .is_some_and(|index| self.entries[index * REGISTRY_ENTRY_BYTES + 2] != 0)
    }

    /// Returns the isolated 4-bit raw fluid height `h_raw` for `id`, or `None`
    /// for non-fluid or unregistered block IDs (`0` is the non-fluid sentinel;
    /// valid fluids lie in `7..=14`).
    pub(crate) fn fluid_height(&self, id: u16) -> Option<u8> {
        let index = self.index(id)?;
        match self.entries[index * REGISTRY_ENTRY_BYTES + 16] {
            0 => None,
            raw => Some(raw),
        }
    }

    /// Returns the 4-bit raw top height for short blocks, or `None` for full
    /// cubes (`0` sentinel) and unregistered block IDs.
    pub(crate) fn block_top_raw(&self, id: u16) -> Option<u8> {
        let index = self.index(id)?;
        match self.entries[index * REGISTRY_ENTRY_BYTES + 18] {
            0 => None,
            raw => Some(raw),
        }
    }

    /// Returns the closed model tag for `id` (`0` = default, `1..=5` = torch
    /// forms, `6` = bed). Higher values are rejected during `validate`;
    /// unregistered block IDs default to `0`.
    pub(crate) fn model(&self, id: u16) -> u8 {
        self.index(id)
            .map_or(0, |index| self.entries[index * REGISTRY_ENTRY_BYTES + 19])
    }

    pub(crate) fn material(&self, id: u16, face: usize) -> Option<u16> {
        if face >= 6 {
            return None;
        }
        let index = self.index(id)?;
        Some(read_u16(
            self.entries,
            index * REGISTRY_ENTRY_BYTES + 4 + face * 2,
        ))
    }

    pub(crate) fn face_visible(&self, id: u16, adjacent: u16) -> bool {
        let Some(row) = self.index(id) else {
            return false;
        };
        let Some(column) = self.index(adjacent) else {
            return false;
        };
        let offset = (row * self.words_per_row + column / 64) * 8;
        read_u64(self.visibility, offset) & (1 << (column % 64)) != 0
    }
}

mod typed_view;
pub(crate) use typed_view::*;

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_i16(bytes: &[u8], offset: usize) -> i16 {
    i16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

#[cfg(test)]
#[path = "input_tests.rs"]
pub(crate) mod tests;
