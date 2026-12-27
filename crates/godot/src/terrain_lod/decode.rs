use ::client::{LodFace, LodQuad, TilePos};
use domain::blocks;

pub(crate) const LOD_TILE_COLUMNS: i32 = 64;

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

pub(crate) fn face_shade_factor(face: LodFace, raw_shade: u8) -> f32 {
    if raw_shade != 0 {
        f32::from(raw_shade) / 255.0
    } else {
        match face {
            LodFace::Top => 1.0,
            LodFace::NegZ | LodFace::PosZ => 0.8,
            LodFace::NegX | LodFace::PosX => 0.6,
        }
    }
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
        blocks::COPPER_ORE => [0.64, 0.49, 0.42],
        blocks::GOLD_ORE => [0.76, 0.68, 0.38],
        blocks::REDSTONE_ORE => [0.66, 0.34, 0.36],
        blocks::LAPIS_ORE => [0.34, 0.44, 0.68],
        blocks::DIAMOND_ORE => [0.42, 0.72, 0.76],
        blocks::DEEPSLATE | blocks::COBBLED_DEEPSLATE => [0.30, 0.31, 0.35],
        blocks::DEEPSLATE_COAL_ORE => [0.24, 0.25, 0.28],
        blocks::DEEPSLATE_IRON_ORE => [0.46, 0.42, 0.40],
        blocks::DEEPSLATE_COPPER_ORE => [0.50, 0.38, 0.34],
        blocks::DEEPSLATE_GOLD_ORE => [0.62, 0.54, 0.30],
        blocks::DEEPSLATE_REDSTONE_ORE => [0.54, 0.24, 0.28],
        blocks::DEEPSLATE_LAPIS_ORE => [0.24, 0.34, 0.56],
        blocks::DEEPSLATE_DIAMOND_ORE => [0.30, 0.58, 0.62],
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
        blocks::LAVA_SOURCE => [0.92, 0.36, 0.08],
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

pub(crate) fn decode_lod_quads(tile: TilePos, quads: &[LodQuad]) -> DecodedFarMesh {
    decode_far_quads(tile, quads.iter().map(FarQuad::from))
}

pub(crate) fn decode_far_quads(
    tile: TilePos,
    quads: impl IntoIterator<Item = FarQuad>,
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
        let x0 = quad.x as f32 - origin_x;
        let z0 = quad.z as f32 - origin_z;
        let y0 = quad.y as f32;
        let w = f32::from(quad.w);
        let d = f32::from(quad.d);

        // Winding is clockwise when viewed from outside so Godot front-face culling matches normals.
        let (corners, normal) = match quad.face {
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
            ),
        };

        let tint = block_tint_rgb(quad.material);
        let shade = face_shade_factor(quad.face, quad.shade);
        let color = [
            (tint[0] * shade).clamp(0.0, 1.0),
            (tint[1] * shade).clamp(0.0, 1.0),
            (tint[2] * shade).clamp(0.0, 1.0),
            1.0,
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
