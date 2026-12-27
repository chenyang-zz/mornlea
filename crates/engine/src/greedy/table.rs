use crate::input::MAX_REGISTRY_ENTRIES;
#[cfg(test)]
use crate::input::MeshInput;
use crate::native::contracts::{MeshModel, MeshRegistry};
use crate::quad::plant_material;

const _: () = assert!(MAX_REGISTRY_ENTRIES <= 128);
const _: () = assert!(MAX_REGISTRY_ENTRIES < u8::MAX as usize);

pub(super) const UNKNOWN_ROW: u8 = MAX_REGISTRY_ENTRIES as u8;
const TABLE_SLOTS: usize = MAX_REGISTRY_ENTRIES + 1;

pub(super) const FLAG_AXIAL: u8 = 1 << 0;
pub(super) const FLAG_OPAQUE: u8 = 1 << 1;
pub(super) const FLAG_PLANT: u8 = 1 << 2;
pub(super) const FLAG_FLUID: u8 = 1 << 3;
pub(super) const FLAG_SHORT: u8 = 1 << 4;
pub(super) const FLAG_NON_MERGEABLE: u8 = FLAG_FLUID | FLAG_SHORT;

pub(super) struct GreedyTable {
    pub(super) flags: [u8; TABLE_SLOTS],
    pub(super) model: [u8; TABLE_SLOTS],
    pub(super) fluid_height: [u8; TABLE_SLOTS],
    pub(super) block_top_raw: [u8; TABLE_SLOTS],
    pub(super) material: [[u16; 6]; TABLE_SLOTS],
    pub(super) vis: [[u64; 2]; TABLE_SLOTS],
    ids: [u16; MAX_REGISTRY_ENTRIES],
    pub(super) len: usize,
    pub(super) dense_zero_based: bool,
    pub(super) opaque_culls_all: bool,
}

impl GreedyTable {
    pub(super) fn from_registry(registry: &MeshRegistry) -> Self {
        let entries = registry.entries();
        let visibility = registry.visibility();
        let words_per_row = registry.words_per_row();
        let air = registry.air();
        let len = entries.len();
        let (mask0, mask1) = valid_entry_masks(len);

        let mut table = Self::empty(len, registry.dense_zero_based);
        let mut opaque_mask = [0_u64; 2];
        for (row, entry) in entries.iter().enumerate() {
            let base = row * words_per_row;
            let vis0 = visibility[base] & mask0;
            let vis1 = if words_per_row > 1 {
                visibility[base + 1] & mask1
            } else {
                0
            };
            let mut f = 0_u8;
            if entry.model == MeshModel::Default && (vis0 | vis1) != 0 {
                f |= FLAG_AXIAL;
            }
            if entry.opaque {
                f |= FLAG_OPAQUE;
                opaque_mask[row >> 6] |= 1_u64 << (row & 63);
            }
            if entry.id != air && plant_material(entry.material[0]) {
                f |= FLAG_PLANT;
            }
            if entry.fluid_height != 0 {
                f |= FLAG_FLUID;
            } else if entry.block_top_raw != 0 {
                f |= FLAG_SHORT;
            }
            table.flags[row] = f;
            table.model[row] = if entry.id == air {
                0
            } else {
                entry.model as u8
            };
            table.fluid_height[row] = entry.fluid_height;
            table.block_top_raw[row] = entry.block_top_raw;
            table.material[row] = entry.material;
            table.vis[row] = [vis0, vis1];
            table.ids[row] = entry.id;
        }
        table.opaque_culls_all = (0..len).all(|row| {
            let vis = table.vis[row];
            (vis[0] & opaque_mask[0]) == 0 && (vis[1] & opaque_mask[1]) == 0
        });
        table
    }

    #[cfg(test)]
    pub(super) fn from_mesh_input(input: &MeshInput<'_>) -> Self {
        let entries: Vec<_> = input.registry.entries().collect();
        let len = entries.len();
        let mut dense_zero_based = true;
        for (row, entry) in entries.iter().enumerate() {
            dense_zero_based &= usize::from(entry.id) == row;
        }
        let mut table = Self::empty(len, dense_zero_based);
        let mut opaque_mask = [0_u64; 2];
        for (row, entry) in entries.iter().enumerate() {
            let mut vis = [0_u64; 2];
            for (col, adj) in entries.iter().enumerate() {
                if input.registry.face_visible(entry.id, adj.id) {
                    vis[col >> 6] |= 1_u64 << (col & 63);
                }
            }
            let mut f = 0_u8;
            if entry.model == MeshModel::Default && (vis[0] | vis[1]) != 0 {
                f |= FLAG_AXIAL;
            }
            if entry.opaque {
                f |= FLAG_OPAQUE;
                opaque_mask[row >> 6] |= 1_u64 << (row & 63);
            }
            if entry.id != input.air_id && plant_material(entry.material[0]) {
                f |= FLAG_PLANT;
            }
            if entry.fluid_height != 0 {
                f |= FLAG_FLUID;
            } else if entry.block_top_raw != 0 {
                f |= FLAG_SHORT;
            }
            table.flags[row] = f;
            table.model[row] = if entry.id == input.air_id {
                0
            } else {
                entry.model as u8
            };
            table.fluid_height[row] = entry.fluid_height;
            table.block_top_raw[row] = entry.block_top_raw;
            table.material[row] = entry.material;
            table.vis[row] = vis;
            table.ids[row] = entry.id;
        }
        table.opaque_culls_all = (0..len).all(|row| {
            let vis = table.vis[row];
            (vis[0] & opaque_mask[0]) == 0 && (vis[1] & opaque_mask[1]) == 0
        });
        table
    }

    fn empty(len: usize, dense_zero_based: bool) -> Self {
        Self {
            flags: [0; TABLE_SLOTS],
            model: [0; TABLE_SLOTS],
            fluid_height: [0; TABLE_SLOTS],
            block_top_raw: [0; TABLE_SLOTS],
            material: [[0; 6]; TABLE_SLOTS],
            vis: [[0; 2]; TABLE_SLOTS],
            ids: [0; MAX_REGISTRY_ENTRIES],
            len,
            dense_zero_based,
            opaque_culls_all: true,
        }
    }

    #[inline]
    pub(super) fn row_of(&self, id: u16) -> u8 {
        if self.dense_zero_based {
            let idx = usize::from(id);
            if idx < self.len {
                idx as u8
            } else {
                UNKNOWN_ROW
            }
        } else {
            self.row_of_sparse(id)
        }
    }

    #[inline]
    pub(super) fn row_of_sparse(&self, id: u16) -> u8 {
        self.ids[..self.len]
            .binary_search(&id)
            .map_or(UNKNOWN_ROW, |idx| idx as u8)
    }

    #[inline]
    pub(super) fn face_visible(&self, row: u8, adj: u8) -> bool {
        let col = usize::from(adj);
        col < self.len && self.vis[usize::from(row)][col >> 6] & (1_u64 << (col & 63)) != 0
    }

    #[inline]
    pub(super) fn is_axial(&self, row: u8) -> bool {
        self.flags[usize::from(row)] & FLAG_AXIAL != 0
    }

    #[inline]
    pub(super) fn is_opaque(&self, row: u8) -> bool {
        self.flags[usize::from(row)] & FLAG_OPAQUE != 0
    }

    #[inline]
    pub(super) fn is_plant(&self, row: u8) -> bool {
        self.flags[usize::from(row)] & FLAG_PLANT != 0
    }
}

fn valid_entry_masks(len: usize) -> (u64, u64) {
    if len <= 64 {
        let mask0 = if len == 64 {
            u64::MAX
        } else {
            (1_u64 << len) - 1
        };
        (mask0, 0)
    } else {
        let rem = len - 64;
        let mask1 = if rem == 64 {
            u64::MAX
        } else {
            (1_u64 << rem) - 1
        };
        (u64::MAX, mask1)
    }
}
