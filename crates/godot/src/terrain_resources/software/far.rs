use ::client::LodFace;
use domain::blocks;

use crate::quad_decode::Face;
use crate::terrain_lod::decode::{FarQuad, LOD_TILE_COLUMNS, block_tint_rgb, face_shade_factor};

const HORIZON_SKIRT_DROP_BLOCKS: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct FarQuadItem {
    pub(super) corners: [[f32; 3]; 4],
    pub(super) display_rgb: [f32; 3],
    pub(super) cull_face: Option<Face>,
    pub(super) plane: f32,
}

#[derive(Clone, Debug)]
pub(super) struct FarTileBuffer {
    pub(super) origin: [f32; 3],
    pub(super) min: [f32; 3],
    pub(super) max: [f32; 3],
    pub(super) quads: Vec<FarQuadItem>,
}

impl FarTileBuffer {
    pub(super) fn from_quads(origin: [f32; 3], quads: &[FarQuad]) -> Self {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let mut items = Vec::with_capacity(quads.len());
        let origin_x = origin[0];
        let origin_z = origin[2];

        for quad in quads {
            if quad.w == 0 || quad.d == 0 || quad.material == blocks::AIR {
                continue;
            }
            let x0 = quad.x as f32 - origin_x;
            let z0 = quad.z as f32 - origin_z;
            let y0 = quad.y as f32;
            let w = f32::from(quad.w);
            let d = f32::from(quad.d);

            let y_bot = y0 - HORIZON_SKIRT_DROP_BLOCKS;
            let (corners, cull_face, plane) = match quad.face {
                LodFace::Top => {
                    let y = y0 + 1.0;
                    (
                        [
                            [x0, y, z0],
                            [x0 + w, y, z0],
                            [x0 + w, y, z0 + d],
                            [x0, y, z0 + d],
                        ],
                        Some(Face::PosY),
                        y,
                    )
                }
                LodFace::PosX => {
                    let x = x0 + 1.0;
                    (
                        [
                            [x, y_bot, z0 + w],
                            [x, y0 + d, z0 + w],
                            [x, y0 + d, z0],
                            [x, y_bot, z0],
                        ],
                        Some(Face::PosX),
                        x,
                    )
                }
                LodFace::NegX => (
                    [
                        [x0, y_bot, z0],
                        [x0, y0 + d, z0],
                        [x0, y0 + d, z0 + w],
                        [x0, y_bot, z0 + w],
                    ],
                    Some(Face::NegX),
                    x0,
                ),
                LodFace::PosZ => {
                    let z = z0 + 1.0;
                    (
                        [
                            [x0, y_bot, z],
                            [x0, y0 + d, z],
                            [x0 + w, y0 + d, z],
                            [x0 + w, y_bot, z],
                        ],
                        Some(Face::PosZ),
                        z,
                    )
                }
                LodFace::NegZ => (
                    [
                        [x0 + w, y_bot, z0],
                        [x0 + w, y0 + d, z0],
                        [x0, y0 + d, z0],
                        [x0, y_bot, z0],
                    ],
                    Some(Face::NegZ),
                    z0,
                ),
            };
            for corner in &corners {
                for axis in 0..3 {
                    min[axis] = min[axis].min(corner[axis]);
                    max[axis] = max[axis].max(corner[axis]);
                }
            }
            let tint = block_tint_rgb(quad.material);
            let shade = face_shade_factor(quad.face, quad.shade);
            let display_rgb = tint.map(|c| (c * shade).clamp(0.0, 1.0));
            items.push(FarQuadItem {
                corners,
                display_rgb,
                cull_face,
                plane,
            });
        }

        if items.is_empty() {
            min = [0.0; 3];
            max = [LOD_TILE_COLUMNS as f32, 0.0, LOD_TILE_COLUMNS as f32];
        }
        Self {
            origin,
            min,
            max,
            quads: items,
        }
    }
}
