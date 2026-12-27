use super::padded::{PAD_SLICE, PaddedGrid, pad_idx};
use super::table::GreedyTable;
use super::{PLANT_QUADS, QuadStage};
use crate::light::LightScratch;
use crate::quad::{FULL_FLUID_HEIGHT, Face, Quad};

pub(super) fn mesh_plants_padded<S: QuadStage>(
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    stage: &mut S,
) -> Result<(), S::Error> {
    for y in 0..16 {
        for z in 0..16 {
            let mut bits = grid.plant_rows[y * 16 + z];
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let row = grid.rows[pad_idx(x + 1, y + 1, z + 1)];
                let material = table.material[usize::from(row)][0];
                let light_above = light.at(x as i32, y as i32 + 1, z as i32);
                for (face, back) in PLANT_QUADS {
                    stage.push(Quad {
                        x: x as u8,
                        y: y as u8,
                        z: z as u8,
                        w: 1,
                        h: 1,
                        face,
                        material,
                        ao: 0xff,
                        light: light_above,
                        corners: [0; 4],
                        back,
                    })?;
                }
            }
        }
    }
    Ok(())
}

#[inline]
fn cell_height_padded(grid: &PaddedGrid, table: &GreedyTable, idx: usize) -> Option<u8> {
    let raw = table.fluid_height[usize::from(grid.rows[idx])];
    if raw == 0 {
        return None;
    }
    if table.fluid_height[usize::from(grid.rows[idx + PAD_SLICE])] != 0 {
        return Some(FULL_FLUID_HEIGHT);
    }
    Some(raw)
}

#[inline]
fn corner_height_padded(
    grid: &PaddedGrid,
    table: &GreedyTable,
    vx: usize,
    y: usize,
    vz: usize,
) -> u8 {
    let py = y + 1;
    let base = pad_idx(vx, py, vz);
    let mut sum = 0_u32;
    let mut count = 0_u32;
    for idx in [base, base + 1, base + 18, base + 19] {
        let Some(height) = cell_height_padded(grid, table, idx) else {
            continue;
        };
        if height == FULL_FLUID_HEIGHT {
            return FULL_FLUID_HEIGHT;
        }
        sum += u32::from(height);
        count += 1;
    }
    if count == 0 {
        return 0;
    }
    (sum / count) as u8
}

pub(super) fn fluid_corners_padded(
    grid: &PaddedGrid,
    table: &GreedyTable,
    x: usize,
    y: usize,
    z: usize,
    face: Face,
) -> [u8; 4] {
    match face {
        Face::NegX => [
            0,
            corner_height_padded(grid, table, x, y, z),
            corner_height_padded(grid, table, x, y, z + 1),
            0,
        ],
        Face::PosX => [
            0,
            corner_height_padded(grid, table, x + 1, y, z),
            corner_height_padded(grid, table, x + 1, y, z + 1),
            0,
        ],
        Face::NegY => [0; 4],
        Face::PosY => [
            corner_height_padded(grid, table, x, y, z),
            corner_height_padded(grid, table, x, y, z + 1),
            corner_height_padded(grid, table, x + 1, y, z + 1),
            corner_height_padded(grid, table, x + 1, y, z),
        ],
        Face::NegZ => [
            0,
            0,
            corner_height_padded(grid, table, x + 1, y, z),
            corner_height_padded(grid, table, x, y, z),
        ],
        Face::PosZ => [
            0,
            0,
            corner_height_padded(grid, table, x + 1, y, z + 1),
            corner_height_padded(grid, table, x, y, z + 1),
        ],
        Face::PlantDiagA | Face::PlantDiagB => [0; 4],
    }
}

#[inline]
pub(super) fn short_block_corners(face: Face, raw: u8) -> [u8; 4] {
    match face {
        Face::NegX | Face::PosX => [0, raw, raw, 0],
        Face::NegY => [0; 4],
        Face::PosY => [raw; 4],
        Face::NegZ | Face::PosZ => [0, 0, raw, raw],
        Face::PlantDiagA | Face::PlantDiagB => [0; 4],
    }
}
