#[cfg(test)]
use crate::input::MeshInput;
use crate::native::contracts::MeshView;

use super::table::{FLAG_AXIAL, FLAG_OPAQUE, FLAG_PLANT, FLAG_WATERLOGGED, GreedyTable};

pub(super) const PAD: usize = 18;
pub(super) const PAD_SLICE: usize = PAD * PAD;
pub(super) const PAD_VOL: usize = PAD * PAD * PAD;

#[inline]
pub(super) const fn pad_idx(px: usize, py: usize, pz: usize) -> usize {
    (py * PAD + pz) * PAD + px
}

#[inline]
fn view_block(blocks: &[u16; 110_592], px: usize, py: usize, pz: usize) -> u16 {
    let cx = (px + 15) >> 4;
    let cy = (py + 15) >> 4;
    let cz = (pz + 15) >> 4;
    let lx = (px + 15) & 15;
    let ly = (py + 15) & 15;
    let lz = (pz + 15) & 15;
    blocks[((cx * 3 + cy) * 3 + cz) * 4096 + ((ly << 8) | (lz << 4) | lx)]
}

pub(super) struct PaddedGrid {
    pub(super) rows: [u16; PAD_VOL],
    pub(super) opaque_rows: [u32; PAD_SLICE],
    pub(super) axial_rows: [u16; 256],
    pub(super) plant_rows: [u16; 256],
    pub(super) model_rows: [u16; 256],
    pub(super) waterlogged_rows: [u16; 256],
    pub(super) has_axial: bool,
    pub(super) has_plants: bool,
    pub(super) has_models: bool,
    pub(super) has_waterlogged: bool,
}

impl PaddedGrid {
    fn empty() -> Self {
        Self {
            rows: [0; PAD_VOL],
            opaque_rows: [0; PAD_SLICE],
            axial_rows: [0; 256],
            plant_rows: [0; 256],
            model_rows: [0; 256],
            waterlogged_rows: [0; 256],
            has_axial: false,
            has_plants: false,
            has_models: false,
            has_waterlogged: false,
        }
    }

    #[inline]
    fn set_halo(&mut self, table: &GreedyTable, px: usize, py: usize, pz: usize, id: u16) {
        let row = table.row_of(id);
        self.rows[pad_idx(px, py, pz)] = row;
        if table.is_opaque(row) {
            self.opaque_rows[py * PAD + pz] |= 1_u32 << px;
        }
    }

    #[cfg(test)]
    pub(super) fn try_uniform_skip_typed(view: &MeshView<'_>, _table: &GreedyTable) -> bool {
        can_uniform_skip(view)
    }
}

pub(crate) fn can_uniform_skip(view: &MeshView<'_>) -> bool {
    let blocks = view.blocks;
    let center = &blocks[13 * 4096..14 * 4096];
    let first = center[0];
    if !center.iter().all(|&b| b == first) {
        return false;
    }
    if first == view.registry.air() {
        return true;
    }
    let Some(row) = view.registry.index(first) else {
        return true;
    };
    if view.registry.is_waterlogged_row(row) {
        return false;
    }
    let entry = &view.registry.entries()[row];
    let has_plant = crate::quad::plant_material(entry.material[0]);
    let has_model = entry.model != crate::native::contracts::MeshModel::Default;
    let len = view.registry.entries().len();
    let masks = super::table::valid_entry_masks(len);
    let wpr = view.registry.words_per_row();
    let vis = view.registry.visibility();
    let base = row * wpr;
    let mut any_vis = 0_u64;
    for w in 0..wpr {
        any_vis |= vis[base + w] & masks[w];
    }
    let is_axial = !has_model && any_vis != 0;
    if !is_axial && !has_plant && !has_model {
        return true;
    }
    if has_plant || has_model {
        return false;
    }
    let face_visible = |col: usize| {
        let word = col >> 6;
        word < wpr && (vis[base + word] & masks[word] & (1_u64 << (col & 63))) != 0
    };
    if face_visible(row) {
        return false;
    }
    let hidden = |b: u16| b == first || view.registry.index(b).is_none_or(|col| !face_visible(col));
    if !blocks[10 * 4096 + 15 * 256..10 * 4096 + 16 * 256]
        .iter()
        .all(|&b| hidden(b))
    {
        return false;
    }
    if !blocks[16 * 4096..16 * 4096 + 256]
        .iter()
        .all(|&b| hidden(b))
    {
        return false;
    }
    for ly in 0..16 {
        let neg_z = 12 * 4096 + (ly << 8) + (15 << 4);
        let pos_z = 14 * 4096 + (ly << 8);
        if !blocks[neg_z..neg_z + 16].iter().all(|&b| hidden(b))
            || !blocks[pos_z..pos_z + 16].iter().all(|&b| hidden(b))
        {
            return false;
        }
        for lz in 0..16 {
            let neg_x = blocks[4 * 4096 + (ly << 8) + (lz << 4) + 15];
            let pos_x = blocks[22 * 4096 + (ly << 8) + (lz << 4)];
            if !hidden(neg_x) || !hidden(pos_x) {
                return false;
            }
        }
    }
    true
}

impl PaddedGrid {
    pub(super) fn fill_typed(view: &MeshView<'_>, table: &GreedyTable) -> Self {
        let blocks = view.blocks;
        let mut grid = Self::empty();
        let center = &blocks[13 * 4096..14 * 4096];
        for y in 0..16 {
            let py = y + 1;
            let layer = &center[y * 256..(y + 1) * 256];
            let lf = layer[0];
            if layer.iter().all(|&b| b == lf) {
                let row = table.row_of(lf);
                let f = table.flags[usize::from(row)];
                let op_bits = if f & FLAG_OPAQUE != 0 {
                    0xFFFF_u32 << 1
                } else {
                    0
                };
                let ax_bits = if f & FLAG_AXIAL != 0 { u16::MAX } else { 0 };
                let pl_bits = if f & FLAG_PLANT != 0 { u16::MAX } else { 0 };
                let md_bits = if table.model[usize::from(row)] != 0 {
                    u16::MAX
                } else {
                    0
                };
                let wl_bits = if f & FLAG_WATERLOGGED != 0 {
                    u16::MAX
                } else {
                    0
                };
                grid.has_axial |= ax_bits != 0;
                grid.has_plants |= pl_bits != 0;
                grid.has_models |= md_bits != 0;
                grid.has_waterlogged |= wl_bits != 0;
                let mask_base = y * 16;
                grid.axial_rows[mask_base..mask_base + 16].fill(ax_bits);
                grid.plant_rows[mask_base..mask_base + 16].fill(pl_bits);
                grid.model_rows[mask_base..mask_base + 16].fill(md_bits);
                grid.waterlogged_rows[mask_base..mask_base + 16].fill(wl_bits);
                for z in 0..16 {
                    let pz = z + 1;
                    let dst = pad_idx(1, py, pz);
                    grid.rows[dst..dst + 16].fill(row);
                    grid.opaque_rows[py * PAD + pz] = op_bits;
                }
                continue;
            }
            for z in 0..16 {
                let pz = z + 1;
                let src = &layer[z * 16..(z + 1) * 16];
                let dst = pad_idx(1, py, pz);
                let mut op_bits = 0_u32;
                let mut ax_bits = 0_u16;
                let mut pl_bits = 0_u16;
                let mut md_bits = 0_u16;
                let mut wl_bits = 0_u16;
                for (x, &id) in src.iter().enumerate() {
                    let row = table.row_of(id);
                    grid.rows[dst + x] = row;
                    let f = table.flags[usize::from(row)];
                    let bit = 1_u16 << x;
                    if f & FLAG_OPAQUE != 0 {
                        op_bits |= 1_u32 << (x + 1);
                    }
                    if f & FLAG_AXIAL != 0 {
                        ax_bits |= bit;
                    }
                    if f & FLAG_PLANT != 0 {
                        pl_bits |= bit;
                    }
                    if table.model[usize::from(row)] != 0 {
                        md_bits |= bit;
                    }
                    if f & FLAG_WATERLOGGED != 0 {
                        wl_bits |= bit;
                    }
                }
                grid.opaque_rows[py * PAD + pz] = op_bits;
                let mask_idx = y * 16 + z;
                grid.axial_rows[mask_idx] = ax_bits;
                grid.plant_rows[mask_idx] = pl_bits;
                grid.model_rows[mask_idx] = md_bits;
                grid.waterlogged_rows[mask_idx] = wl_bits;
                grid.has_axial |= ax_bits != 0;
                grid.has_plants |= pl_bits != 0;
                grid.has_models |= md_bits != 0;
                grid.has_waterlogged |= wl_bits != 0;
            }
        }

        for pz in 0..PAD {
            for px in 0..PAD {
                grid.set_halo(table, px, 0, pz, view_block(blocks, px, 0, pz));
                grid.set_halo(table, px, 17, pz, view_block(blocks, px, 17, pz));
            }
        }
        for py in 1..17 {
            for px in 0..PAD {
                grid.set_halo(table, px, py, 0, view_block(blocks, px, py, 0));
                grid.set_halo(table, px, py, 17, view_block(blocks, px, py, 17));
            }
            for pz in 1..17 {
                grid.set_halo(table, 0, py, pz, view_block(blocks, 0, py, pz));
                grid.set_halo(table, 17, py, pz, view_block(blocks, 17, py, pz));
            }
        }
        grid
    }

    #[cfg(test)]
    pub(super) fn fill_mesh_input(input: &MeshInput<'_>, table: &GreedyTable) -> Self {
        let mut grid = Self::empty();
        for py in 0..PAD {
            let y = py as i32 - 1;
            for pz in 0..PAD {
                let z = pz as i32 - 1;
                let mut op_bits = 0_u32;
                let mut ax_bits = 0_u16;
                let mut pl_bits = 0_u16;
                let mut md_bits = 0_u16;
                let mut wl_bits = 0_u16;
                let base = pad_idx(0, py, pz);
                for px in 0..PAD {
                    let x = px as i32 - 1;
                    let row = table.row_of(input.block(x, y, z));
                    grid.rows[base + px] = row;
                    let f = table.flags[usize::from(row)];
                    if f & FLAG_OPAQUE != 0 {
                        op_bits |= 1_u32 << px;
                    }
                    if (1..=16).contains(&px) && (1..=16).contains(&py) && (1..=16).contains(&pz) {
                        let bit = 1_u16 << (px - 1);
                        if f & FLAG_AXIAL != 0 {
                            ax_bits |= bit;
                        }
                        if f & FLAG_PLANT != 0 {
                            pl_bits |= bit;
                        }
                        if table.model[usize::from(row)] != 0 {
                            md_bits |= bit;
                        }
                        if f & FLAG_WATERLOGGED != 0 {
                            wl_bits |= bit;
                        }
                    }
                }
                grid.opaque_rows[py * PAD + pz] = op_bits;
                if (1..=16).contains(&py) && (1..=16).contains(&pz) {
                    let mask_idx = (py - 1) * 16 + (pz - 1);
                    grid.axial_rows[mask_idx] = ax_bits;
                    grid.plant_rows[mask_idx] = pl_bits;
                    grid.model_rows[mask_idx] = md_bits;
                    grid.waterlogged_rows[mask_idx] = wl_bits;
                    grid.has_axial |= ax_bits != 0;
                    grid.has_plants |= pl_bits != 0;
                    grid.has_models |= md_bits != 0;
                    grid.has_waterlogged |= wl_bits != 0;
                }
            }
        }
        grid
    }

    #[inline]
    pub(super) fn ao_x(&self, px_n: usize, py: usize, pz: usize) -> u8 {
        let bit = 1_u32 << px_n;
        let rn_n = self.opaque_rows[(py - 1) * PAD + (pz - 1)] & bit;
        let r0_n = self.opaque_rows[py * PAD + (pz - 1)] & bit;
        let rp_n = self.opaque_rows[(py + 1) * PAD + (pz - 1)] & bit;
        let rn_0 = self.opaque_rows[(py - 1) * PAD + pz] & bit;
        let rp_0 = self.opaque_rows[(py + 1) * PAD + pz] & bit;
        let rn_p = self.opaque_rows[(py - 1) * PAD + (pz + 1)] & bit;
        let r0_p = self.opaque_rows[py * PAD + (pz + 1)] & bit;
        let rp_p = self.opaque_rows[(py + 1) * PAD + (pz + 1)] & bit;
        if (rn_n | r0_n | rp_n | rn_0 | rp_0 | rn_p | r0_p | rp_p) == 0 {
            return 0xff;
        }
        pack_ao(
            [
                u8::from(rn_0 != 0),
                u8::from(rp_0 != 0),
                u8::from(r0_n != 0),
                u8::from(r0_p != 0),
            ],
            [
                u8::from(rn_n != 0),
                u8::from(rp_n != 0),
                u8::from(rp_p != 0),
                u8::from(rn_p != 0),
            ],
        )
    }

    #[inline]
    pub(super) fn ao_y(&self, px: usize, py_n: usize, pz: usize) -> u8 {
        let s = px - 1;
        let r_un = ((self.opaque_rows[py_n * PAD + (pz - 1)] >> s) as u8) & 7;
        let r_u0 = ((self.opaque_rows[py_n * PAD + pz] >> s) as u8) & 7;
        let r_up = ((self.opaque_rows[py_n * PAD + (pz + 1)] >> s) as u8) & 7;
        if (r_un | r_up | (r_u0 & 0b101)) == 0 {
            return 0xff;
        }
        pack_ao(
            [(r_un >> 1) & 1, (r_up >> 1) & 1, r_u0 & 1, (r_u0 >> 2) & 1],
            [r_un & 1, r_up & 1, (r_up >> 2) & 1, (r_un >> 2) & 1],
        )
    }

    #[inline]
    pub(super) fn ao_z(&self, px: usize, py: usize, pz_n: usize) -> u8 {
        let s = px - 1;
        let r_vn = ((self.opaque_rows[(py - 1) * PAD + pz_n] >> s) as u8) & 7;
        let r_v0 = ((self.opaque_rows[py * PAD + pz_n] >> s) as u8) & 7;
        let r_vp = ((self.opaque_rows[(py + 1) * PAD + pz_n] >> s) as u8) & 7;
        if (r_vn | r_vp | (r_v0 & 0b101)) == 0 {
            return 0xff;
        }
        pack_ao(
            [r_v0 & 1, (r_v0 >> 2) & 1, (r_vn >> 1) & 1, (r_vp >> 1) & 1],
            [r_vn & 1, (r_vn >> 2) & 1, (r_vp >> 2) & 1, r_vp & 1],
        )
    }
}

#[inline]
fn corner_ao(side_u: u8, side_v: u8, corner: u8) -> u8 {
    if side_u == 1 && side_v == 1 {
        0
    } else {
        3 - side_u - side_v - corner
    }
}

#[inline]
fn pack_ao([u_neg, u_pos, v_neg, v_pos]: [u8; 4], [c00, c10, c11, c01]: [u8; 4]) -> u8 {
    corner_ao(u_neg, v_neg, c00)
        | (corner_ao(u_pos, v_neg, c10) << 2)
        | (corner_ao(u_pos, v_pos, c11) << 4)
        | (corner_ao(u_neg, v_pos, c01) << 6)
}
