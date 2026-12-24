use crate::input::MeshInput;
use crate::native::contracts::{MeshModel, MeshRegistry, MeshView};
use crate::quad::plant_material;

#[derive(Clone, Copy)]
pub(crate) struct AxialProps {
    pub(crate) material: u16,
    pub(crate) fluid: bool,
    pub(crate) top_raw: Option<u8>,
}

/// Read capability the shared geometry core needs from one section lane.
///
/// The byte ABI lane (`MeshInput` plus its borrowed `RegistryView`) and the
/// typed lane (`MeshView` plus its validated contract registry) answer the
/// same geometry questions, so emission runs once for both lanes.
pub(crate) trait MeshAccess {
    fn block(&self, x: i32, y: i32, z: i32) -> u16;
    fn air_id(&self) -> u16;
    fn face_visible(&self, id: u16, adjacent: u16) -> bool;
    fn material(&self, id: u16, face: usize) -> Option<u16>;
    fn model(&self, id: u16) -> u8;
    fn fluid_height(&self, id: u16) -> Option<u8>;
    fn block_top_raw(&self, id: u16) -> Option<u8>;
    fn opaque(&self, id: u16) -> bool;

    #[inline]
    fn may_emit_axial(&self, id: u16) -> bool {
        self.model(id) == 0
    }

    #[inline]
    fn is_plant_block(&self, id: u16) -> bool {
        matches!(self.material(id, 0), Some(material) if plant_material(material))
    }

    #[inline]
    fn axial_cell(&self, id: u16, face: usize) -> Option<AxialProps> {
        if self.model(id) != 0 {
            return None;
        }
        let material = self.material(id, face)?;
        let fluid = self.fluid_height(id).is_some();
        let top_raw = self.block_top_raw(id);
        Some(AxialProps {
            material,
            fluid,
            top_raw,
        })
    }
}

impl MeshAccess for MeshInput<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        MeshInput::block(self, x, y, z)
    }

    fn air_id(&self) -> u16 {
        self.air_id
    }

    fn face_visible(&self, id: u16, adjacent: u16) -> bool {
        self.registry.face_visible(id, adjacent)
    }

    fn material(&self, id: u16, face: usize) -> Option<u16> {
        self.registry.material(id, face)
    }

    fn model(&self, id: u16) -> u8 {
        self.registry.model(id)
    }

    fn fluid_height(&self, id: u16) -> Option<u8> {
        self.registry.fluid_height(id)
    }

    fn block_top_raw(&self, id: u16) -> Option<u8> {
        self.registry.block_top_raw(id)
    }

    fn opaque(&self, id: u16) -> bool {
        self.registry.opaque(id)
    }
}

/// Read access over one validated typed section view.
///
/// Mirrors the byte lane's query surface exactly: unknown ids answer the same
/// neutral values `RegistryView` returns, faces outside `0..6` have no
/// material, and `0` in `fluid_height`/`block_top_raw` is the default sentinel.
/// Inline 96-bit masks avoid heap allocations while classifying axial, plant,
/// and opaque entries in O(1).
pub(crate) struct TypedMeshAccess<'a> {
    blocks: &'a [u16; 110592],
    registry: &'a MeshRegistry,
    axial_mask: [u64; 2],
    plant_mask: [u64; 2],
    opaque_mask: [u64; 2],
}

#[inline]
fn set_bit(mask: &mut [u64; 2], row: usize) {
    mask[row >> 6] |= 1_u64 << (row & 63);
}

#[inline]
fn test_bit(mask: &[u64; 2], row: usize) -> bool {
    mask[row >> 6] & (1_u64 << (row & 63)) != 0
}

impl<'a> TypedMeshAccess<'a> {
    pub(crate) fn new(view: &MeshView<'a>) -> Self {
        let registry = view.registry;
        let entries = registry.entries();
        let visibility = registry.visibility();
        let words_per_row = registry.words_per_row();
        let mut axial_mask = [0_u64; 2];
        let mut plant_mask = [0_u64; 2];
        let mut opaque_mask = [0_u64; 2];
        for (row, entry) in entries.iter().enumerate() {
            let row_words = &visibility[row * words_per_row..(row + 1) * words_per_row];
            if entry.model == MeshModel::Default && row_words.iter().any(|&w| w != 0) {
                set_bit(&mut axial_mask, row);
            }
            if plant_material(entry.material[0]) {
                set_bit(&mut plant_mask, row);
            }
            if entry.opaque {
                set_bit(&mut opaque_mask, row);
            }
        }
        Self {
            blocks: view.blocks,
            registry,
            axial_mask,
            plant_mask,
            opaque_mask,
        }
    }

    #[inline]
    fn index(&self, id: u16) -> Option<usize> {
        self.registry.index(id)
    }
}

impl MeshAccess for TypedMeshAccess<'_> {
    #[inline]
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        if ((x | y | z) & !15) == 0 {
            return self.blocks
                [13 * 4096 + (((y as usize) << 8) | ((z as usize) << 4) | (x as usize))];
        }
        match crate::input::typed_cell_index(x, y, z) {
            Some(index) => self.blocks[index],
            None => self.registry.barrier(),
        }
    }

    #[inline]
    fn air_id(&self) -> u16 {
        self.registry.air()
    }

    #[inline]
    fn face_visible(&self, id: u16, adjacent: u16) -> bool {
        let (Some(row), Some(column)) = (self.index(id), self.index(adjacent)) else {
            return false;
        };
        self.registry.face_visible_rows(row, column)
    }

    #[inline]
    fn material(&self, id: u16, face: usize) -> Option<u16> {
        if face >= 6 {
            return None;
        }
        self.index(id)
            .map(|index| self.registry.entries()[index].material[face])
    }

    #[inline]
    fn model(&self, id: u16) -> u8 {
        self.index(id)
            .map_or(0, |index| self.registry.entries()[index].model as u8)
    }

    #[inline]
    fn fluid_height(&self, id: u16) -> Option<u8> {
        let index = self.index(id)?;
        match self.registry.entries()[index].fluid_height {
            0 => None,
            raw => Some(raw),
        }
    }

    #[inline]
    fn block_top_raw(&self, id: u16) -> Option<u8> {
        let index = self.index(id)?;
        match self.registry.entries()[index].block_top_raw {
            0 => None,
            raw => Some(raw),
        }
    }

    #[inline]
    fn opaque(&self, id: u16) -> bool {
        self.index(id)
            .is_some_and(|index| test_bit(&self.opaque_mask, index))
    }

    #[inline]
    fn may_emit_axial(&self, id: u16) -> bool {
        self.index(id)
            .is_some_and(|index| test_bit(&self.axial_mask, index))
    }

    #[inline]
    fn is_plant_block(&self, id: u16) -> bool {
        self.index(id)
            .is_some_and(|index| test_bit(&self.plant_mask, index))
    }

    #[inline]
    fn axial_cell(&self, id: u16, face: usize) -> Option<AxialProps> {
        if face >= 6 {
            return None;
        }
        let index = self.index(id)?;
        let entry = &self.registry.entries()[index];
        if entry.model != MeshModel::Default {
            return None;
        }
        Some(AxialProps {
            material: entry.material[face],
            fluid: entry.fluid_height != 0,
            top_raw: (entry.block_top_raw != 0).then_some(entry.block_top_raw),
        })
    }
}
