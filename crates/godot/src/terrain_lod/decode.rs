use ::client::{LodFace, LodQuad, TilePos};
use domain::blocks;

use crate::bridge::ATLAS_LAYER_BYTES;
use crate::quad_decode::Face;
use crate::terrain_resources::{SoftwareFarQuad, SoftwareFarTile};

pub(crate) const LOD_TILE_COLUMNS: i32 = 64;
pub(crate) const FAR_LOD_Y_BIAS: f32 = -0.12;
const ATLAS_MIP4_TEXEL_INDEX: usize = 340;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FarQuad {
    pub(crate) x: i32,
    pub(crate) z: i32,
    pub(crate) y: i32,
    pub(crate) w: u16,
    pub(crate) d: u16,
    pub(crate) face: LodFace,
    pub(crate) material: u16,
    pub(crate) shade: u8,
}

impl From<&LodQuad> for FarQuad {
    fn from(quad: &LodQuad) -> Self {
        Self {
            x: quad.x(),
            z: quad.z(),
            y: quad.y(),
            w: quad.w(),
            d: quad.d(),
            face: quad.face(),
            material: quad.material(),
            shade: quad.shade(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DecodedFarMesh {
    pub(crate) origin: [f32; 3],
    pub(crate) positions: Vec<[f32; 3]>,
    pub(crate) normals: Vec<[f32; 3]>,
    pub(crate) colors: Vec<[f32; 4]>,
    pub(crate) indices: Vec<i32>,
}

impl DecodedFarMesh {
    pub(crate) fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

pub(crate) fn effective_far_material(quad: FarQuad) -> u16 {
    if quad.face != LodFace::Top
        && matches!(
            quad.material,
            blocks::GRASS | blocks::SNOW_BLOCK | blocks::SHORT_GRASS
        )
    {
        if quad.d <= 2 {
            blocks::DIRT
        } else {
            blocks::STONE
        }
    } else {
        quad.material
    }
}

pub(crate) fn face_shade_factor(face: LodFace, _raw_shade: u8) -> f32 {
    match face {
        LodFace::Top => 1.0,
        LodFace::NegZ | LodFace::PosZ => 0.84 * 0.69,
        LodFace::NegX | LodFace::PosX => 0.68 * 0.69,
    }
}

pub(crate) fn block_atlas_layer(material: u16, face: LodFace) -> Option<u16> {
    let top = face == LodFace::Top;
    match material {
        blocks::STONE => Some(0),
        blocks::DIRT => Some(1),
        blocks::GRASS => Some(if top { 2 } else { 3 }),
        blocks::BEDROCK => Some(4),
        blocks::STONE_BRICK => Some(5),
        blocks::COAL_ORE => Some(6),
        blocks::IRON_ORE => Some(7),
        blocks::FURNACE => Some(8),
        blocks::IRON_BLOCK => Some(9),
        blocks::CHEST => Some(10),
        blocks::LIGHT_BLOCK => Some(11),
        blocks::LEAVES | blocks::SAPLING => Some(12),
        blocks::GLASS => Some(13),
        blocks::COBBLESTONE => Some(14),
        blocks::SMOOTH_STONE => Some(15),
        blocks::SAND => Some(16),
        blocks::GRAVEL => Some(17),
        blocks::OAK_LOG => Some(if top { 19 } else { 18 }),
        blocks::OAK_PLANKS => Some(20),
        blocks::BRICK => Some(21),
        blocks::WHITE_WOOL => Some(22),
        blocks::ROOF_TILE => Some(23),
        blocks::CLAY => Some(24),
        blocks::SNOW_BLOCK => Some(if top { 25 } else { 26 }),
        blocks::MOSSY_COBBLESTONE => Some(27),
        blocks::WATER_SOURCE..=blocks::WATER_LEVEL_7 => Some(28),
        blocks::FARMLAND_DRY => Some(29),
        blocks::FARMLAND_WET => Some(30),
        blocks::WHEAT_FIRST..=blocks::WHEAT_MATURE => Some(31 + (material - blocks::WHEAT_FIRST)),
        blocks::WORKBENCH => Some(if top { 56 } else { 57 }),
        blocks::POTATO_FIRST..=blocks::POTATO_MATURE => {
            Some(39 + (material - blocks::POTATO_FIRST))
        }
        blocks::CARROT_FIRST..=blocks::CARROT_MATURE => {
            Some(47 + (material - blocks::CARROT_FIRST))
        }
        blocks::DOOR_LOWER_FIRST..=blocks::DOOR_UPPER => Some(55),
        blocks::TORCH_STANDING..=blocks::TORCH_WALL_NEG_Z => Some(59),
        blocks::BED_FOOT_SOUTH..=blocks::BED_HEAD_EAST => {
            Some(60 + (material - blocks::BED_FOOT_SOUTH))
        }
        blocks::SHORT_GRASS => Some(2),
        blocks::SNOW_LAYER_1..=blocks::SNOW_LAYER_4 => Some(if top { 162 } else { 163 }),
        _ => None,
    }
}

pub(crate) fn atlas_mip4_srgb(atlas: &[u8], layer: u16) -> Option<[f32; 3]> {
    let layers = atlas.as_chunks::<ATLAS_LAYER_BYTES>().0;
    let slice = layers.get(usize::from(layer))?;
    let [r, g, b, _] = slice.as_chunks::<4>().0[ATLAS_MIP4_TEXEL_INDEX];
    Some([
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    ])
}

pub(crate) fn block_tint_rgb(material: u16) -> [f32; 3] {
    match material {
        blocks::GRASS | blocks::SHORT_GRASS => [0.43, 0.66, 0.30],
        blocks::DIRT | blocks::FARMLAND_DRY | blocks::FARMLAND_WET => [0.54, 0.38, 0.25],
        blocks::STONE | blocks::SMOOTH_STONE => [0.52, 0.54, 0.56],
        blocks::COBBLESTONE | blocks::STONE_BRICK => [0.48, 0.49, 0.51],
        blocks::MOSSY_COBBLESTONE => [0.43, 0.52, 0.41],
        blocks::BEDROCK => [0.22, 0.23, 0.25],
        blocks::COAL_ORE => [0.36, 0.37, 0.39],
        blocks::IRON_ORE => [0.60, 0.55, 0.50],
        blocks::IRON_BLOCK => [0.80, 0.82, 0.84],
        blocks::SAND => [0.84, 0.79, 0.58],
        blocks::GRAVEL => [0.56, 0.54, 0.52],
        blocks::CLAY => [0.61, 0.65, 0.70],
        blocks::OAK_LOG | blocks::WORKBENCH | blocks::CHEST => [0.46, 0.33, 0.20],
        blocks::OAK_PLANKS => [0.68, 0.53, 0.34],
        blocks::LEAVES | blocks::SAPLING => [0.28, 0.52, 0.24],
        blocks::SNOW_BLOCK
        | blocks::SNOW_LAYER_1
        | blocks::SNOW_LAYER_2
        | blocks::SNOW_LAYER_3
        | blocks::SNOW_LAYER_4 => [0.91, 0.94, 0.98],
        blocks::WATER_SOURCE..=blocks::WATER_LEVEL_7 => [0.20, 0.46, 0.76],
        blocks::BRICK | blocks::ROOF_TILE => [0.64, 0.33, 0.28],
        blocks::WHITE_WOOL => [0.90, 0.90, 0.88],
        blocks::GLASS => [0.76, 0.88, 0.92],
        blocks::LIGHT_BLOCK => [0.96, 0.92, 0.68],
        blocks::WHEAT_FIRST..=blocks::WHEAT_MATURE => [0.76, 0.68, 0.30],
        blocks::POTATO_FIRST..=blocks::POTATO_MATURE
        | blocks::CARROT_FIRST..=blocks::CARROT_MATURE => [0.38, 0.59, 0.27],
        blocks::FURNACE => [0.46, 0.46, 0.48],
        blocks::DOOR_LOWER_FIRST..=blocks::DOOR_UPPER => [0.58, 0.42, 0.25],
        blocks::TORCH_STANDING..=blocks::TORCH_WALL_NEG_Z => [0.92, 0.76, 0.34],
        blocks::BED_FOOT_SOUTH..=blocks::BED_HEAD_EAST => [0.72, 0.24, 0.24],
        other => {
            let hash = u32::from(other)
                .wrapping_mul(2_654_435_761)
                .wrapping_add(1_013_904_223);
            let r = 0.35 + ((hash & 0xFF) as f32 / 255.0) * 0.45;
            let g = 0.35 + (((hash >> 8) & 0xFF) as f32 / 255.0) * 0.45;
            let b = 0.35 + (((hash >> 16) & 0xFF) as f32 / 255.0) * 0.45;
            [r, g, b]
        }
    }
}

fn quad_geometry(quad: FarQuad, origin_x: f32, origin_z: f32) -> ([[f32; 3]; 4], [f32; 3], u8) {
    let x0 = quad.x as f32 - origin_x;
    let z0 = quad.z as f32 - origin_z;
    let y0 = quad.y as f32 + FAR_LOD_Y_BIAS;
    let w = f32::from(quad.w);
    let d = f32::from(quad.d);

    // Winding is clockwise when viewed from outside so Godot front-face culling matches normals.
    match quad.face {
        LodFace::Top => {
            let y = y0 + 1.0;
            (
                [
                    [x0, y, z0],
                    [x0 + w, y, z0],
                    [x0 + w, y, z0 + d],
                    [x0, y, z0 + d],
                ],
                [0.0, 1.0, 0.0],
                Face::PosY as u8,
            )
        }
        LodFace::PosX => {
            let x = x0 + 1.0;
            (
                [
                    [x, y0, z0 + w],
                    [x, y0 + d, z0 + w],
                    [x, y0 + d, z0],
                    [x, y0, z0],
                ],
                [1.0, 0.0, 0.0],
                Face::PosX as u8,
            )
        }
        LodFace::NegX => (
            [
                [x0, y0, z0],
                [x0, y0 + d, z0],
                [x0, y0 + d, z0 + w],
                [x0, y0, z0 + w],
            ],
            [-1.0, 0.0, 0.0],
            Face::NegX as u8,
        ),
        LodFace::PosZ => {
            let z = z0 + 1.0;
            (
                [
                    [x0, y0, z],
                    [x0, y0 + d, z],
                    [x0 + w, y0 + d, z],
                    [x0 + w, y0, z],
                ],
                [0.0, 0.0, 1.0],
                Face::PosZ as u8,
            )
        }
        LodFace::NegZ => (
            [
                [x0 + w, y0, z0],
                [x0 + w, y0 + d, z0],
                [x0, y0 + d, z0],
                [x0, y0, z0],
            ],
            [0.0, 0.0, -1.0],
            Face::NegZ as u8,
        ),
    }
}

#[cfg(test)]
pub(crate) fn decode_lod_quads(tile: TilePos, quads: &[LodQuad]) -> DecodedFarMesh {
    decode_far_quads_with_atlas(tile, quads.iter().map(FarQuad::from), None)
}

pub(crate) fn decode_lod_quads_with_atlas(
    tile: TilePos,
    quads: &[LodQuad],
    atlas: Option<&[u8]>,
) -> DecodedFarMesh {
    decode_far_quads_with_atlas(tile, quads.iter().map(FarQuad::from), atlas)
}

#[cfg(test)]
pub(crate) fn decode_far_quads(
    tile: TilePos,
    quads: impl IntoIterator<Item = FarQuad>,
) -> DecodedFarMesh {
    decode_far_quads_with_atlas(tile, quads, None)
}

pub(crate) fn decode_far_quads_with_atlas(
    tile: TilePos,
    quads: impl IntoIterator<Item = FarQuad>,
    atlas: Option<&[u8]>,
) -> DecodedFarMesh {
    let origin_x = (tile.x() * LOD_TILE_COLUMNS) as f32;
    let origin_z = (tile.z() * LOD_TILE_COLUMNS) as f32;
    let origin = [origin_x, 0.0, origin_z];

    let mut mesh = DecodedFarMesh {
        origin,
        positions: Vec::new(),
        normals: Vec::new(),
        colors: Vec::new(),
        indices: Vec::new(),
    };

    for quad in quads {
        if quad.w == 0 || quad.d == 0 || quad.material == blocks::AIR {
            continue;
        }
        let (corners, normal, _) = quad_geometry(quad, origin_x, origin_z);
        let material = effective_far_material(quad);
        let tint = atlas
            .and_then(|bytes| {
                block_atlas_layer(material, quad.face)
                    .and_then(|layer| atlas_mip4_srgb(bytes, layer))
            })
            .unwrap_or_else(|| block_tint_rgb(material));
        let shade = face_shade_factor(quad.face, quad.shade);
        let color = [
            tint[0].clamp(0.0, 1.0),
            tint[1].clamp(0.0, 1.0),
            tint[2].clamp(0.0, 1.0),
            shade.clamp(0.0, 1.0),
        ];

        let base = mesh.positions.len() as i32;
        mesh.positions.extend_from_slice(&corners);
        mesh.normals.extend_from_slice(&[normal; 4]);
        mesh.colors.extend_from_slice(&[color; 4]);
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    mesh
}

pub(crate) fn decode_far_software_quads(tile: TilePos, quads: &[LodQuad]) -> SoftwareFarTile {
    decode_far_software_from_iter(tile, quads.iter().map(FarQuad::from))
}

pub(crate) fn decode_far_software_from_iter(
    tile: TilePos,
    quads: impl IntoIterator<Item = FarQuad>,
) -> SoftwareFarTile {
    let origin_x = (tile.x() * LOD_TILE_COLUMNS) as f32;
    let origin_z = (tile.z() * LOD_TILE_COLUMNS) as f32;
    let mut out = SoftwareFarTile {
        origin: [origin_x, 0.0, origin_z],
        quads: Vec::new(),
    };
    for quad in quads {
        if quad.w == 0 || quad.d == 0 || quad.material == blocks::AIR {
            continue;
        }
        let (corners, _, cull_face) = quad_geometry(quad, origin_x, origin_z);
        let material = effective_far_material(quad);
        let tint_srgb = block_tint_rgb(material);
        let fallback_linear_rgb = tint_srgb.map(|c| c.clamp(0.0, 1.0).powf(2.2));
        let block_light = if material == blocks::LIGHT_BLOCK {
            15
        } else {
            0
        };
        out.quads.push(SoftwareFarQuad {
            corners,
            shade: face_shade_factor(quad.face, quad.shade),
            atlas_layer: block_atlas_layer(material, quad.face),
            fallback_linear_rgb,
            cull_face,
            block_light,
        });
    }
    out
}
