use crate::input::MAX_REGISTRY_ENTRIES;
#[cfg(test)]
use crate::input::MeshInput;
use crate::native::contracts::{MeshModel, MeshRegistry};
use crate::quad::plant_material;

pub(super) const VIS_WORDS: usize = MAX_REGISTRY_ENTRIES.div_ceil(64);
pub(super) const UNKNOWN_ROW: u16 = MAX_REGISTRY_ENTRIES as u16;
const TABLE_SLOTS: usize = MAX_REGISTRY_ENTRIES + 1;

pub(super) const FLAG_AXIAL: u8 = 1 << 0;
pub(super) const FLAG_OPAQUE: u8 = 1 << 1;
pub(super) const FLAG_PLANT: u8 = 1 << 2;
pub(super) const FLAG_FLUID: u8 = 1 << 3;
pub(super) const FLAG_SHORT: u8 = 1 << 4;
pub(super) const FLAG_WATERLOGGED: u8 = 1 << 5;
pub(super) const FLAG_WATER_FLUID: u8 = 1 << 6;
pub(super) const FLAG_NON_MERGEABLE: u8 = FLAG_FLUID | FLAG_SHORT;

pub(super) struct GreedyTable {
    pub(super) flags: Box<[u8]>,
    pub(super) model: Box<[u8]>,
    pub(super) fluid_height: Box<[u8]>,
    pub(super) block_top_raw: Box<[u8]>,
    pub(super) material: Box<[[u16; 6]]>,
    pub(super) vis: Box<[[u64; VIS_WORDS]]>,
    ids: Box<[u16]>,
    pub(super) len: usize,
    pub(super) dense_zero_based: bool,
    pub(super) opaque_culls_all: bool,
    pub(super) water_material: u16,
}

impl GreedyTable {
    pub(super) fn from_registry(registry: &MeshRegistry) -> Box<Self> {
        let entries = registry.entries();
        let visibility = registry.visibility();
        let words_per_row = registry.words_per_row();
        let air = registry.air();
        let len = entries.len();
        let masks = valid_entry_masks(len);

        let mut table = Self::empty(len, registry.dense_zero_based);
        table.water_material = registry.water_overlay_material().unwrap_or(0);
        let mut opaque_mask = [0_u64; VIS_WORDS];
        for (row, entry) in entries.iter().enumerate() {
            let base = row * words_per_row;
            let mut vis = [0_u64; VIS_WORDS];
            let mut any_vis = 0_u64;
            for w in 0..words_per_row {
                vis[w] = visibility[base + w] & masks[w];
                any_vis |= vis[w];
            }
            let mut f = 0_u8;
            if entry.model == MeshModel::Default && any_vis != 0 {
                f |= FLAG_AXIAL;
            }
            if entry.opaque {
                f |= FLAG_OPAQUE;
                opaque_mask[row >> 6] |= 1_u64 << (row & 63);
            }
            if entry.id != air && plant_material(entry.material[0]) {
                f |= FLAG_PLANT;
            }
            if registry.is_waterlogged_row(row) {
                // Keep FLAG_FLUID clear so Default waterlogged blocks render un-deformed
                // while fluid_height still drives corner interpolation for water overlays.
                f |= FLAG_WATERLOGGED | FLAG_WATER_FLUID;
            } else if entry.fluid_height != 0 {
                f |= FLAG_FLUID;
                if entry.light_attenuation == 1 {
                    f |= FLAG_WATER_FLUID;
                }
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
            table.vis[row] = vis;
            table.ids[row] = entry.id;
        }
        table.opaque_culls_all = (0..len).all(|row| {
            let vis = table.vis[row];
            (0..VIS_WORDS).all(|w| (vis[w] & opaque_mask[w]) == 0)
        });
        table
    }

    #[cfg(test)]
    pub(super) fn from_mesh_input(input: &MeshInput<'_>) -> Box<Self> {
        let entries: Vec<_> = input.registry.entries().collect();
        let len = entries.len();
        let mut dense_zero_based = true;
        for (row, entry) in entries.iter().enumerate() {
            dense_zero_based &= usize::from(entry.id) == row;
        }
        let mut table = Self::empty(len, dense_zero_based);
        let mut opaque_mask = [0_u64; VIS_WORDS];
        for (row, entry) in entries.iter().enumerate() {
            let mut vis = [0_u64; VIS_WORDS];
            for (col, adj) in entries.iter().enumerate() {
                if input.registry.face_visible(entry.id, adj.id) {
                    vis[col >> 6] |= 1_u64 << (col & 63);
                }
            }
            let any_vis = vis.iter().fold(0_u64, |acc, &w| acc | w);
            let mut f = 0_u8;
            if entry.model == MeshModel::Default && any_vis != 0 {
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
                if entry.light_attenuation == 1 {
                    f |= FLAG_WATER_FLUID;
                }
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
            (0..VIS_WORDS).all(|w| (vis[w] & opaque_mask[w]) == 0)
        });
        table
    }

    fn empty(len: usize, dense_zero_based: bool) -> Box<Self> {
        Box::new(Self {
            flags: vec![0; TABLE_SLOTS].into_boxed_slice(),
            model: vec![0; TABLE_SLOTS].into_boxed_slice(),
            fluid_height: vec![0; TABLE_SLOTS].into_boxed_slice(),
            block_top_raw: vec![0; TABLE_SLOTS].into_boxed_slice(),
            material: vec![[0; 6]; TABLE_SLOTS].into_boxed_slice(),
            vis: vec![[0; VIS_WORDS]; TABLE_SLOTS].into_boxed_slice(),
            ids: vec![0; MAX_REGISTRY_ENTRIES].into_boxed_slice(),
            len,
            dense_zero_based,
            opaque_culls_all: true,
            water_material: 0,
        })
    }

    #[inline]
    pub(super) fn row_of(&self, id: u16) -> u16 {
        if self.dense_zero_based {
            let idx = usize::from(id);
            if idx < self.len {
                idx as u16
            } else {
                UNKNOWN_ROW
            }
        } else {
            self.row_of_sparse(id)
        }
    }

    #[inline]
    pub(super) fn row_of_sparse(&self, id: u16) -> u16 {
        self.ids[..self.len]
            .binary_search(&id)
            .map_or(UNKNOWN_ROW, |idx| idx as u16)
    }

    #[inline]
    pub(super) fn face_visible(&self, row: u16, adj: u16) -> bool {
        if adj >= UNKNOWN_ROW {
            return false;
        }
        let col = usize::from(adj);
        col < self.len && self.vis[usize::from(row)][col >> 6] & (1_u64 << (col & 63)) != 0
    }

    #[inline]
    pub(super) fn is_axial(&self, row: u16) -> bool {
        self.flags[usize::from(row)] & FLAG_AXIAL != 0
    }

    #[inline]
    pub(super) fn is_opaque(&self, row: u16) -> bool {
        self.flags[usize::from(row)] & FLAG_OPAQUE != 0
    }

    #[inline]
    pub(super) fn is_plant(&self, row: u16) -> bool {
        self.flags[usize::from(row)] & FLAG_PLANT != 0
    }

    #[inline]
    pub(super) fn is_waterlogged(&self, row: u16) -> bool {
        self.flags[usize::from(row)] & FLAG_WATERLOGGED != 0
    }

    #[inline]
    pub(super) fn is_water_fluid(&self, row: u16) -> bool {
        self.flags[usize::from(row)] & FLAG_WATER_FLUID != 0
    }
}

fn valid_entry_masks(len: usize) -> [u64; VIS_WORDS] {
    let mut masks = [0_u64; VIS_WORDS];
    let mut remaining = len;
    for mask in &mut masks {
        if remaining >= 64 {
            *mask = u64::MAX;
            remaining -= 64;
        } else {
            *mask = if remaining == 0 {
                0
            } else {
                (1_u64 << remaining) - 1
            };
            break;
        }
    }
    masks
}
