use crate::light::LightScratch;
use crate::quad::{Face, Quad};

use super::QuadStage;
use super::padded::{PaddedGrid, pad_idx};
use super::shapes::fluid_corners_padded;
use super::table::GreedyTable;

const FACES: [(Face, i32, i32, i32); 6] = [
    (Face::NegX, -1, 0, 0),
    (Face::PosX, 1, 0, 0),
    (Face::NegY, 0, -1, 0),
    (Face::PosY, 0, 1, 0),
    (Face::NegZ, 0, 0, -1),
    (Face::PosZ, 0, 0, 1),
];

pub(super) fn mesh_waterlogged_padded<S: QuadStage>(
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    stage: &mut S,
) -> Result<(), S::Error> {
    let material = table.water_material;
    for y in 0..16 {
        let py = y + 1;
        let row_base = y * 16;
        for z in 0..16 {
            let mut bits = grid.waterlogged_rows[row_base + z];
            if bits == 0 {
                continue;
            }
            let pz = z + 1;
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let px = x + 1;
                for &(face, dx, dy, dz) in &FACES {
                    let nx_p = (px as i32 + dx) as usize;
                    let ny_p = (py as i32 + dy) as usize;
                    let nz_p = (pz as i32 + dz) as usize;
                    let adj = grid.rows[pad_idx(nx_p, ny_p, nz_p)];
                    if table.is_opaque(adj) || table.is_water_fluid(adj) {
                        continue;
                    }
                    let ao = match face {
                        Face::NegX | Face::PosX => grid.ao_x(nx_p, py, pz),
                        Face::NegY | Face::PosY => grid.ao_y(px, ny_p, pz),
                        Face::NegZ | Face::PosZ => grid.ao_z(px, py, nz_p),
                        Face::PlantDiagA | Face::PlantDiagB => 0xff,
                    };
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    let nz = z as i32 + dz;
                    stage.push(Quad {
                        x: x as u8,
                        y: y as u8,
                        z: z as u8,
                        w: 1,
                        h: 1,
                        face,
                        material,
                        ao,
                        light: light.at(nx, ny, nz),
                        corners: fluid_corners_padded(grid, table, x, y, z, face),
                        back: false,
                    })?;
                }
            }
        }
    }
    Ok(())
}
