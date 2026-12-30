use crate::input::MeshInput;
use crate::light::LightScratch;
use crate::native::contracts::{KernelError, MeshQuad, MeshRegistry, MeshView};
use crate::quad::{Face, Quad};

mod bed;
mod mask;
mod padded;
mod shapes;
mod sub_boxes;
mod table;
mod torch;
mod waterlogged;

use mask::SliceMask;
pub(crate) use padded::can_uniform_skip;
use padded::{PAD, PaddedGrid, pad_idx};
use shapes::{fluid_corners_padded, mesh_plants_padded, short_block_corners};
use table::{FLAG_NON_MERGEABLE, FLAG_PURE_FLUID, GreedyTable};
use torch::mesh_models_padded;
#[cfg(test)]
pub(crate) use torch::{TORCH_QUADS_PER_STANDING_CELL, TORCH_QUADS_PER_WALL_CELL};

#[cfg(test)]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum MeshError {
    OutputOverflow,
}

pub(crate) trait QuadStage {
    type Error;

    fn push(&mut self, quad: Quad) -> Result<(), Self::Error>;

    fn push_sub_box(&mut self, _quad: MeshQuad) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[cfg(test)]
struct PackedStage<'a> {
    output: &'a mut [u64],
    written: usize,
}

#[cfg(test)]
impl QuadStage for PackedStage<'_> {
    type Error = MeshError;

    fn push(&mut self, quad: Quad) -> Result<(), MeshError> {
        let index = self.written;
        let Some(slot) = self.output.get_mut(index) else {
            return Err(MeshError::OutputOverflow);
        };
        *slot = quad.pack();
        self.written += 1;
        Ok(())
    }
}

pub(crate) struct MeshStage<'a> {
    stage: &'a mut [MeshQuad],
    written: usize,
}

impl<'a> MeshStage<'a> {
    pub(crate) fn new(stage: &'a mut [MeshQuad]) -> Self {
        Self { stage, written: 0 }
    }

    pub(crate) fn output(self) -> &'a [MeshQuad] {
        &self.stage[..self.written]
    }
}

impl QuadStage for MeshStage<'_> {
    type Error = KernelError;

    fn push(&mut self, quad: Quad) -> Result<(), KernelError> {
        let index = self.written;
        let Some(slot) = self.stage.get_mut(index) else {
            return Err(KernelError::OutputInvariant);
        };
        *slot = quad.staged().map_err(|_| KernelError::OutputInvariant)?;
        self.written += 1;
        Ok(())
    }

    fn push_sub_box(&mut self, quad: MeshQuad) -> Result<(), KernelError> {
        let index = self.written;
        let Some(slot) = self.stage.get_mut(index) else {
            return Err(KernelError::OutputInvariant);
        };
        *slot = quad;
        self.written += 1;
        Ok(())
    }
}

const PLANT_QUADS_PER_CELL: usize = 4;
const PLANT_QUADS: [(Face, bool); PLANT_QUADS_PER_CELL] = [
    (Face::PlantDiagA, false),
    (Face::PlantDiagA, true),
    (Face::PlantDiagB, false),
    (Face::PlantDiagB, true),
];

#[inline]
const fn face_from_u8(face: u8) -> Face {
    match face {
        0 => Face::NegX,
        1 => Face::PosX,
        2 => Face::NegY,
        3 => Face::PosY,
        4 => Face::NegZ,
        _ => Face::PosZ,
    }
}

#[inline]
fn cell_payload(
    grid: &PaddedGrid,
    table: &GreedyTable,
    row: u16,
    x: usize,
    y: usize,
    z: usize,
    face: Face,
) -> (u16, bool, [u8; 4]) {
    let idx = usize::from(row);
    let material = table.material[idx][face as usize];
    let f = table.flags[idx];
    if f & FLAG_NON_MERGEABLE == 0 {
        (material, false, [0; 4])
    } else if f & FLAG_PURE_FLUID != 0 {
        (
            material,
            true,
            fluid_corners_padded(grid, table, x, y, z, face),
        )
    } else {
        (
            material,
            true,
            short_block_corners(face, table.block_top_raw[idx]),
        )
    }
}

#[inline]
fn pack_key(material: u16, ao: u8, light: u8) -> u32 {
    u32::from(material) | (u32::from(ao) << 16) | (u32::from(light) << 24)
}

fn emit_x_face<const FACE: u8, S: QuadStage>(
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    slice_mask: &mut SliceMask,
    stage: &mut S,
) -> Result<(), S::Error> {
    let face = face_from_u8(FACE);
    let shift = if FACE == 0 { 0 } else { 2 };
    let mut x_masks = [0_u16; 256];
    let mut x_slices = 0_u16;
    for y in 0..16 {
        let py = y + 1;
        let y_bit = 1_u16 << y;
        let row_base = y * 16;
        for z in 0..16 {
            let mut ax = grid.axial_rows[row_base + z];
            if table.opaque_culls_all {
                ax &= !((grid.opaque_rows[py * PAD + (z + 1)] >> shift) as u16);
            }
            while ax != 0 {
                let x = ax.trailing_zeros() as usize;
                ax &= ax - 1;
                x_masks[x * 16 + z] |= y_bit;
                x_slices |= 1_u16 << x;
            }
        }
    }
    while x_slices != 0 {
        let x = x_slices.trailing_zeros() as usize;
        x_slices &= x_slices - 1;
        let px = x + 1;
        let px_n = if FACE == 0 { px - 1 } else { px + 1 };
        let lx = if FACE == 0 {
            x as i32 - 1
        } else {
            x as i32 + 1
        };
        let mut any = false;
        let slice_base = x * 16;
        for z in 0..16 {
            let mut bits = x_masks[slice_base + z];
            if bits == 0 {
                continue;
            }
            let pz = z + 1;
            while bits != 0 {
                let y = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let py = y + 1;
                let row = grid.rows[pad_idx(px, py, pz)];
                let adj = grid.rows[pad_idx(px_n, py, pz)];
                if !table.face_visible(row, adj) {
                    continue;
                }
                if !any {
                    slice_mask.clear();
                    any = true;
                }
                let (material, non_merge, corners) = cell_payload(grid, table, row, x, y, z, face);
                let ao = grid.ao_x(px_n, py, pz);
                let light_val = light.at(lx, y as i32, z as i32);
                slice_mask.set(z, y, pack_key(material, ao, light_val), non_merge, corners);
            }
        }
        if any {
            slice_mask.flush::<FACE, S>(x as u8, stage)?;
        }
    }
    Ok(())
}

fn emit_y_face<const FACE: u8, S: QuadStage>(
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    slice_mask: &mut SliceMask,
    stage: &mut S,
) -> Result<(), S::Error> {
    let face = face_from_u8(FACE);
    for y in 0..16 {
        let py = y + 1;
        let py_n = if FACE == 2 { py - 1 } else { py + 1 };
        let ly = if FACE == 2 {
            y as i32 - 1
        } else {
            y as i32 + 1
        };
        let mut any = false;
        let row_base = y * 16;
        for z in 0..16 {
            let mut cand = grid.axial_rows[row_base + z];
            if table.opaque_culls_all {
                cand &= !((grid.opaque_rows[py_n * PAD + (z + 1)] >> 1) as u16);
            }
            if cand == 0 {
                continue;
            }
            let pz = z + 1;
            while cand != 0 {
                let x = cand.trailing_zeros() as usize;
                cand &= cand - 1;
                let px = x + 1;
                let row = grid.rows[pad_idx(px, py, pz)];
                let adj = grid.rows[pad_idx(px, py_n, pz)];
                if !table.face_visible(row, adj) {
                    continue;
                }
                if !any {
                    slice_mask.clear();
                    any = true;
                }
                let (material, non_merge, corners) = cell_payload(grid, table, row, x, y, z, face);
                let ao = grid.ao_y(px, py_n, pz);
                let light_val = light.at(x as i32, ly, z as i32);
                slice_mask.set(x, z, pack_key(material, ao, light_val), non_merge, corners);
            }
        }
        if any {
            slice_mask.flush::<FACE, S>(y as u8, stage)?;
        }
    }
    Ok(())
}

fn emit_z_face<const FACE: u8, S: QuadStage>(
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    slice_mask: &mut SliceMask,
    stage: &mut S,
) -> Result<(), S::Error> {
    let face = face_from_u8(FACE);
    for z in 0..16 {
        let pz = z + 1;
        let pz_n = if FACE == 4 { pz - 1 } else { pz + 1 };
        let lz = if FACE == 4 {
            z as i32 - 1
        } else {
            z as i32 + 1
        };
        let mut any = false;
        for y in 0..16 {
            let mut cand = grid.axial_rows[y * 16 + z];
            let py = y + 1;
            if table.opaque_culls_all {
                cand &= !((grid.opaque_rows[py * PAD + pz_n] >> 1) as u16);
            }
            while cand != 0 {
                let x = cand.trailing_zeros() as usize;
                cand &= cand - 1;
                let px = x + 1;
                let row = grid.rows[pad_idx(px, py, pz)];
                let adj = grid.rows[pad_idx(px, py, pz_n)];
                if !table.face_visible(row, adj) {
                    continue;
                }
                if !any {
                    slice_mask.clear();
                    any = true;
                }
                let (material, non_merge, corners) = cell_payload(grid, table, row, x, y, z, face);
                let ao = grid.ao_z(px, py, pz_n);
                let light_val = light.at(x as i32, y as i32, lz);
                slice_mask.set(y, x, pack_key(material, ao, light_val), non_merge, corners);
            }
        }
        if any {
            slice_mask.flush::<FACE, S>(z as u8, stage)?;
        }
    }
    Ok(())
}

fn mesh_padded<S: QuadStage>(
    registry: Option<&MeshRegistry>,
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    stage: &mut S,
) -> Result<(), S::Error> {
    if grid.has_axial {
        let mut slice_mask = SliceMask::new();
        emit_x_face::<0, S>(grid, table, light, &mut slice_mask, stage)?;
        emit_x_face::<1, S>(grid, table, light, &mut slice_mask, stage)?;
        emit_y_face::<2, S>(grid, table, light, &mut slice_mask, stage)?;
        emit_y_face::<3, S>(grid, table, light, &mut slice_mask, stage)?;
        emit_z_face::<4, S>(grid, table, light, &mut slice_mask, stage)?;
        emit_z_face::<5, S>(grid, table, light, &mut slice_mask, stage)?;
    }
    if grid.has_plants {
        mesh_plants_padded(grid, table, light, stage)?;
    }
    if grid.has_models {
        mesh_models_padded(registry, grid, table, light, stage)?;
    }
    if grid.has_waterlogged {
        waterlogged::mesh_waterlogged_padded(grid, table, light, stage)?;
    }
    Ok(())
}

pub(crate) fn mesh_typed(
    view: &MeshView<'_>,
    light: &LightScratch<'_>,
    stage: &mut MeshStage<'_>,
) -> Result<(), KernelError> {
    if can_uniform_skip(view) {
        return Ok(());
    }
    let table = GreedyTable::from_registry(view.registry);
    let grid = PaddedGrid::fill_typed(view, &table);
    mesh_padded(Some(view.registry), &grid, &table, light, stage)
}

#[cfg(test)]
pub(crate) fn mesh_section(
    input: &MeshInput<'_>,
    light: &LightScratch<'_>,
    output: &mut [u64],
) -> Result<usize, MeshError> {
    if center_is_air(input) {
        return Ok(0);
    }
    let table = GreedyTable::from_mesh_input(input);
    let grid = PaddedGrid::fill_mesh_input(input, &table);
    let mut stage = PackedStage { output, written: 0 };
    mesh_padded(None, &grid, &table, light, &mut stage)?;
    Ok(stage.written)
}

pub(crate) fn center_is_air(input: &MeshInput<'_>) -> bool {
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                if input.block(x, y, z) != input.air_id {
                    return false;
                }
            }
        }
    }
    true
}

#[cfg(test)]
fn compute_ao(
    input: &MeshInput<'_>,
    p: [i32; 3],
    axis: usize,
    _u: usize,
    _v: usize,
    step: i32,
) -> u8 {
    let table = GreedyTable::from_mesh_input(input);
    let grid = PaddedGrid::fill_mesh_input(input, &table);
    let px = (p[0] + 1) as usize;
    let py = (p[1] + 1) as usize;
    let pz = (p[2] + 1) as usize;
    match axis {
        0 => grid.ao_x((px as i32 + step) as usize, py, pz),
        1 => grid.ao_y(px, (py as i32 + step) as usize, pz),
        _ => grid.ao_z(px, py, (pz as i32 + step) as usize),
    }
}

#[cfg(test)]
mod farmland_top_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod padded_tests;
#[cfg(test)]
mod plant_tests;
#[cfg(test)]
mod section_boundary_tests;
#[cfg(test)]
mod sub_boxes_tests;
#[cfg(test)]
mod support_tests;
#[cfg(test)]
mod torch_tests;
#[cfg(test)]
mod water_corner_tests;
#[cfg(test)]
mod waterlogged_tests;
