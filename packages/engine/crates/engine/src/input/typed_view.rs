use super::*;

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

/// Read accessor over one validated typed registry snapshot.
///
/// Mirrors the query surface of `RegistryView` so both lanes answer the same
/// questions for the light and mesh rules: ids are unique and sorted, absent
/// ids fall back to the same neutral answers, and a face outside `0..6` has no
/// material.
pub(crate) struct TypedRegistryView<'a> {
    entries: &'a [MeshRegistryEntry],
}

impl<'a> TypedRegistryView<'a> {
    pub(crate) fn new(registry: &'a MeshRegistry) -> Self {
        Self {
            entries: registry.entries(),
        }
    }

    fn index(&self, id: u16) -> Option<usize> {
        self.entries
            .binary_search_by(|entry| entry.id.cmp(&id))
            .ok()
    }

    /// `contains` reports whether the id has an explicit entry; light uses it
    /// to close unknown ids.
    pub(crate) fn contains(&self, id: u16) -> bool {
        self.index(id).is_some()
    }

    pub(crate) fn opaque(&self, id: u16) -> bool {
        self.index(id)
            .is_some_and(|index| self.entries[index].opaque)
    }

    pub(crate) fn emission(&self, id: u16) -> u8 {
        self.index(id)
            .map_or(0, |index| self.entries[index].emission)
    }

    pub(crate) fn light_attenuation(&self, id: u16) -> u8 {
        self.index(id)
            .map_or(0, |index| self.entries[index].light_attenuation)
    }

    pub(crate) fn material(&self, id: u16, face: usize) -> Option<u16> {
        if face >= 6 {
            return None;
        }
        self.index(id)
            .map(|index| self.entries[index].material[face])
    }
}

/// Read accessor over one validated typed section view.
///
/// Ownership: the accessor copies the view (its references are `Copy`) and owns
/// no cells. Coordinates resolve through the same `typed_cell_index` /
/// `typed_height_slot` rules as the byte lane, and a coordinate outside the
/// owned 3x3x3 neighborhood answers the barrier id exactly like `MeshInput`.
pub(crate) struct MeshViewAccess<'a> {
    view: MeshView<'a>,
    registry: TypedRegistryView<'a>,
}

impl<'a> MeshViewAccess<'a> {
    pub(crate) fn new(view: &MeshView<'a>) -> Self {
        Self {
            view: *view,
            registry: TypedRegistryView::new(view.registry),
        }
    }

    pub(crate) fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        match typed_cell_index(x, y, z) {
            Some(index) => self.view.blocks[index],
            None => self.view.registry.barrier(),
        }
    }

    pub(crate) fn sky_light(&self, x: i32, y: i32, z: i32) -> u8 {
        let Some((column, cell)) = typed_height_slot(x, z) else {
            return 0;
        };
        if neighbor_cell(y).is_none() || !self.view.heights_present[column] {
            return 0;
        }
        u8::from(self.view.section_origin_y + y > i32::from(self.view.heights[column][cell])) * 15
    }

    pub(crate) fn air_id(&self) -> u16 {
        self.view.registry.air()
    }

    pub(crate) fn contains(&self, id: u16) -> bool {
        self.registry.contains(id)
    }

    pub(crate) fn opaque(&self, id: u16) -> bool {
        self.registry.opaque(id)
    }

    pub(crate) fn emission(&self, id: u16) -> u8 {
        self.registry.emission(id)
    }

    pub(crate) fn light_attenuation(&self, id: u16) -> u8 {
        self.registry.light_attenuation(id)
    }

    pub(crate) fn material(&self, id: u16, face: usize) -> Option<u16> {
        self.registry.material(id, face)
    }
}

pub(super) fn neighbor_cell(value: i32) -> Option<(usize, usize)> {
    if !(-16..=31).contains(&value) {
        return None;
    }
    let shifted = value + 16;
    Some(((shifted >> 4) as usize, (shifted & 15) as usize))
}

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
