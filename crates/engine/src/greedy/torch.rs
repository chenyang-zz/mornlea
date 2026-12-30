use crate::light::LightScratch;
use crate::quad::{Face, Quad};

use super::bed::emit_bed_row;
use super::padded::{PaddedGrid, pad_idx};
use super::sub_boxes::emit_sub_boxes;
use super::table::GreedyTable;
use super::{PLANT_QUADS, QuadStage};
use crate::native::contracts::MeshRegistry;

#[cfg(test)]
pub(crate) const TORCH_QUADS_PER_STANDING_CELL: usize = 4;
#[cfg(test)]
pub(crate) const TORCH_QUADS_PER_WALL_CELL: usize = 3;
pub(crate) const TORCH_WALL_TOP_NEAR_RAW: u8 = 8;
pub(crate) const TORCH_WALL_TOP_FAR_RAW: u8 = 13;

pub(super) fn mesh_models_padded<S: QuadStage>(
    registry: Option<&MeshRegistry>,
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    stage: &mut S,
) -> Result<(), S::Error> {
    for y in 0..16 {
        for z in 0..16 {
            let mut bits = grid.model_rows[y * 16 + z];
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let row = grid.rows[pad_idx(x + 1, y + 1, z + 1)];
                let tag = table.model[usize::from(row)];
                let light_above = light.at(x as i32, y as i32 + 1, z as i32);
                let material = table.material[usize::from(row)][0];
                let cell = [x as u8, y as u8, z as u8];
                match tag {
                    1 => emit_standing(cell, material, light_above, stage)?,
                    2..=5 => emit_wall(tag, cell, material, light_above, stage)?,
                    6 => emit_bed_row(table, light, row, [x, y, z], stage)?,
                    7 => emit_sub_boxes(registry, grid, table, light, row, [x, y, z], stage)?,
                    _ => unreachable!("unknown model tags are rejected by registry validation"),
                }
            }
        }
    }
    Ok(())
}

fn emit_standing<S: QuadStage>(
    cell: [u8; 3],
    material: u16,
    light_above: u8,
    stage: &mut S,
) -> Result<(), S::Error> {
    for (face, back) in PLANT_QUADS {
        stage.push(Quad {
            x: cell[0],
            y: cell[1],
            z: cell[2],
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
    Ok(())
}

fn emit_wall<S: QuadStage>(
    tag: u8,
    cell: [u8; 3],
    material: u16,
    light_above: u8,
    stage: &mut S,
) -> Result<(), S::Error> {
    let near = TORCH_WALL_TOP_NEAR_RAW;
    let far = TORCH_WALL_TOP_FAR_RAW;
    let (plates, cap, corners) = match tag {
        2 => ([Face::NegZ, Face::PosZ], Face::NegX, [0, 0, far, near]),
        3 => ([Face::NegZ, Face::PosZ], Face::PosX, [0, 0, near, far]),
        4 => ([Face::NegX, Face::PosX], Face::NegZ, [0, near, far, 0]),
        _ => ([Face::NegX, Face::PosX], Face::PosZ, [0, far, near, 0]),
    };
    for face in plates {
        stage.push(Quad {
            x: cell[0],
            y: cell[1],
            z: cell[2],
            w: 1,
            h: 1,
            face,
            material,
            ao: 0xff,
            light: light_above,
            corners,
            back: false,
        })?;
    }
    stage.push(Quad {
        x: cell[0],
        y: cell[1],
        z: cell[2],
        w: 1,
        h: 1,
        face: cap,
        material,
        ao: 0xff,
        light: light_above,
        corners: [0; 4],
        back: false,
    })
}
