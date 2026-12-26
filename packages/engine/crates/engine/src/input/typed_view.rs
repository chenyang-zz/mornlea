use super::{REGISTRY_ENTRY_BYTES, RegistryView, read_u16};
use crate::native::contracts::{MeshModel, MeshRegistryEntry};

impl RegistryView<'_> {
    /// Decode the validated records once per consumer, including unaligned byte inputs.
    pub(crate) fn entries(&self) -> impl ExactSizeIterator<Item = MeshRegistryEntry> + '_ {
        self.entries
            .chunks_exact(REGISTRY_ENTRY_BYTES)
            .map(|record| MeshRegistryEntry {
                id: read_u16(record, 0),
                opaque: record[2] != 0,
                emission: record[3],
                material: std::array::from_fn(|face| read_u16(record, 4 + 2 * face)),
                fluid_height: record[16],
                light_attenuation: record[17],
                block_top_raw: record[18],
                model: match record[19] {
                    0 => MeshModel::Default,
                    1 => MeshModel::StandingTorch,
                    2 => MeshModel::WallTorchPosX,
                    3 => MeshModel::WallTorchNegX,
                    4 => MeshModel::WallTorchPosZ,
                    5 => MeshModel::WallTorchNegZ,
                    6 => MeshModel::Bed,
                    _ => unreachable!("validated mesh model"),
                },
            })
    }
}

/// Resolves a neighborhood coordinate onto the 27-section cell index.
///
/// The byte lane and the typed lane share this rule: sections are ordered
/// `(cx * 3 + cy) * 3 + cz` and a section cell packs `(ly << 8) | (lz << 4) | lx`
/// with the low nibble per axis relative to its section. `None` means the
/// coordinate lies outside the owned `-16..=31` neighborhood.
pub(crate) fn typed_cell_index(x: i32, y: i32, z: i32) -> Option<usize> {
    let (cx, lx) = neighbor_cell(x)?;
    let (cy, ly) = neighbor_cell(y)?;
    let (cz, lz) = neighbor_cell(z)?;
    Some(((cx * 3 + cy) * 3 + cz) * 4096 + ((ly << 8) | (lz << 4) | lx))
}

/// Resolves a column coordinate onto `(column, cell)` of the 9x256 height
/// tables; `None` means the coordinate lies outside the owned neighborhood.
pub(crate) fn typed_height_slot(x: i32, z: i32) -> Option<(usize, usize)> {
    let (cx, lx) = neighbor_cell(x)?;
    let (cz, lz) = neighbor_cell(z)?;
    Some((cx * 3 + cz, (lz << 4) | lx))
}

pub(super) fn neighbor_cell(value: i32) -> Option<(usize, usize)> {
    if !(-16..=31).contains(&value) {
        return None;
    }
    let shifted = value + 16;
    Some(((shifted >> 4) as usize, (shifted & 15) as usize))
}

#[cfg(test)]
pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}
