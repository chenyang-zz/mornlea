use crate::light::LightScratch;
use crate::native::contracts::{MeshQuad, MeshRegistry};

use super::QuadStage;
use super::padded::{PaddedGrid, pad_idx};
use super::table::GreedyTable;

const FACE_NORMALS: [(i32, i32, i32); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
];

pub(super) fn emit_sub_boxes<S: QuadStage>(
    registry: Option<&MeshRegistry>,
    grid: &PaddedGrid,
    table: &GreedyTable,
    light: &LightScratch<'_>,
    row: u16,
    cell: [usize; 3],
    stage: &mut S,
) -> Result<(), S::Error> {
    let Some(registry) = registry else {
        return Ok(());
    };
    let boxes = registry.sub_boxes_by_row(usize::from(row));
    let materials = table.material[usize::from(row)];
    let [x, y, z] = cell;
    let center_light = light.at(x as i32, y as i32, z as i32);
    for b in boxes {
        for (face_idx, &(dx, dy, dz)) in FACE_NORMALS.iter().enumerate() {
            let axis = face_idx >> 1;
            let positive = (face_idx & 1) == 1;
            let flush = if positive {
                b.max[axis] == 16
            } else {
                b.min[axis] == 0
            };
            let quad_light = if flush {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                let nz = z as i32 + dz;
                let adj =
                    grid.rows[pad_idx((nx + 1) as usize, (ny + 1) as usize, (nz + 1) as usize)];
                if table.is_opaque(adj) {
                    continue;
                }
                light.at(nx, ny, nz)
            } else {
                center_light
            };
            let ua = (axis + 1) % 3;
            let va = (axis + 2) % 3;
            let depth = if positive { b.max[axis] } else { b.min[axis] };
            stage.push_sub_box(MeshQuad {
                x: x as u8,
                y: y as u8,
                z: z as u8,
                w: 1,
                h: 1,
                face: face_idx as u8,
                material: materials[face_idx],
                ao: 0xff,
                light: quad_light,
                corners: [0; 4],
                back: false,
                sub_bounds: Some([b.min[ua], b.min[va], b.max[ua], b.max[va], depth]),
            })?;
        }
    }
    Ok(())
}
