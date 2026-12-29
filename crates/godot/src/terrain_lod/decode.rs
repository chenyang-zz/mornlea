use ::client::{LodFace, LodQuad, TilePos};
use domain::blocks::{self, BlockId, DyeColor};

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
    if let Some(block) = blocks::block_id(material)
        && let Some(color) = DyeColor::from_block(block)
        && color != DyeColor::White
    {
        let rgb = color.rgb();
        return [
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
        ];
    }
    match blocks::block_id(material) {
        Some(BlockId::Grass | BlockId::ShortGrass) => [0.43, 0.66, 0.30],
        Some(BlockId::Dirt | BlockId::Farmland) => [0.54, 0.38, 0.25],
        Some(BlockId::Stone | BlockId::SmoothStone) => [0.52, 0.54, 0.56],
        Some(BlockId::Cobblestone | BlockId::StoneBrick) => [0.48, 0.49, 0.51],
        Some(BlockId::MossyCobblestone) => [0.43, 0.52, 0.41],
        Some(BlockId::Bedrock) => [0.22, 0.23, 0.25],
        Some(BlockId::CoalOre) => [0.36, 0.37, 0.39],
        Some(BlockId::IronOre) => [0.60, 0.55, 0.50],
        Some(BlockId::CopperOre) => [0.64, 0.49, 0.42],
        Some(BlockId::GoldOre) => [0.76, 0.68, 0.38],
        Some(BlockId::RedstoneOre) => [0.66, 0.34, 0.36],
        Some(BlockId::LapisOre) => [0.34, 0.44, 0.68],
        Some(BlockId::DiamondOre) => [0.42, 0.72, 0.76],
        Some(BlockId::Deepslate | BlockId::CobbledDeepslate) => [0.30, 0.31, 0.35],
        Some(BlockId::DeepslateCoalOre) => [0.24, 0.25, 0.28],
        Some(BlockId::DeepslateIronOre) => [0.46, 0.42, 0.40],
        Some(BlockId::DeepslateCopperOre) => [0.50, 0.38, 0.34],
        Some(BlockId::DeepslateGoldOre) => [0.62, 0.54, 0.30],
        Some(BlockId::DeepslateRedstoneOre) => [0.54, 0.24, 0.28],
        Some(BlockId::DeepslateLapisOre) => [0.24, 0.34, 0.56],
        Some(BlockId::DeepslateDiamondOre) => [0.30, 0.58, 0.62],
        Some(BlockId::IronBlock) => [0.80, 0.82, 0.84],
        Some(BlockId::Sand) => [0.84, 0.79, 0.58],
        Some(BlockId::Gravel) => [0.56, 0.54, 0.52],
        Some(BlockId::Clay) => [0.61, 0.65, 0.70],
        Some(BlockId::OakLog | BlockId::Workbench | BlockId::Chest) => [0.46, 0.33, 0.20],
        Some(BlockId::BirchLog) => [0.84, 0.82, 0.78],
        Some(BlockId::SpruceLog) => [0.34, 0.22, 0.14],
        Some(BlockId::JungleLog) => [0.42, 0.37, 0.23],
        Some(BlockId::AcaciaLog) => [0.46, 0.44, 0.41],
        Some(BlockId::OakPlanks) => [0.68, 0.53, 0.34],
        Some(BlockId::BirchPlanks) => [0.85, 0.75, 0.54],
        Some(BlockId::SprucePlanks) => [0.39, 0.25, 0.15],
        Some(BlockId::JunglePlanks) => [0.68, 0.46, 0.34],
        Some(BlockId::AcaciaPlanks) => [0.69, 0.35, 0.17],
        Some(BlockId::Leaves | BlockId::Sapling) => [0.28, 0.52, 0.24],
        Some(BlockId::BirchLeaves | BlockId::BirchSapling) => [0.51, 0.71, 0.25],
        Some(BlockId::SpruceLeaves | BlockId::SpruceSapling) => [0.21, 0.39, 0.30],
        Some(BlockId::JungleLeaves | BlockId::JungleSapling) => [0.30, 0.62, 0.20],
        Some(BlockId::AcaciaLeaves | BlockId::AcaciaSapling) => [0.48, 0.57, 0.21],
        Some(BlockId::Dandelion) => [0.92, 0.82, 0.20],
        Some(BlockId::Poppy) => [0.84, 0.24, 0.20],
        Some(BlockId::BlueOrchid) => [0.30, 0.72, 0.84],
        Some(BlockId::Allium) => [0.74, 0.48, 0.82],
        Some(BlockId::AzureBluet) => [0.84, 0.88, 0.86],
        Some(BlockId::OxeyeDaisy) => [0.90, 0.90, 0.76],
        Some(BlockId::Cornflower) => [0.28, 0.48, 0.82],
        Some(BlockId::LilyOfTheValley) => [0.88, 0.92, 0.88],
        Some(BlockId::TallGrass) => [0.36, 0.62, 0.24],
        Some(BlockId::Fern | BlockId::LargeFern) => [0.28, 0.59, 0.19],
        Some(BlockId::SugarCane) => [0.50, 0.71, 0.28],
        Some(BlockId::Cactus) => [0.31, 0.56, 0.27],
        Some(BlockId::BrownMushroom) => [0.65, 0.50, 0.37],
        Some(BlockId::RedMushroom) => [0.82, 0.30, 0.26],
        Some(BlockId::Pumpkin) => [0.85, 0.47, 0.15],
        Some(BlockId::Melon) => [0.44, 0.63, 0.21],
        Some(BlockId::SnowBlock | BlockId::SnowLayer) => [0.91, 0.94, 0.98],
        Some(BlockId::Water) => [0.20, 0.46, 0.76],
        Some(BlockId::Lava) => [0.92, 0.36, 0.08],
        Some(BlockId::Brick | BlockId::RoofTile) => [0.64, 0.33, 0.28],
        Some(BlockId::WhiteWool) => [0.90, 0.90, 0.88],
        Some(BlockId::Glass) => [0.76, 0.88, 0.92],
        Some(BlockId::LightBlock) => [0.96, 0.92, 0.68],
        Some(BlockId::Wheat) => [0.76, 0.68, 0.30],
        Some(BlockId::Potato | BlockId::Carrot) => [0.38, 0.59, 0.27],
        Some(BlockId::Furnace) => [0.46, 0.46, 0.48],
        Some(BlockId::Door) => [0.58, 0.42, 0.25],
        Some(BlockId::Torch) => [0.92, 0.76, 0.34],
        Some(BlockId::Bed) => [0.72, 0.24, 0.24],
        Some(
            BlockId::OakStairs
            | BlockId::OakSlab
            | BlockId::OakFence
            | BlockId::OakFenceGate
            | BlockId::OakTrapdoor
            | BlockId::Ladder,
        ) => [0.68, 0.53, 0.34],
        Some(BlockId::CobblestoneStairs | BlockId::CobblestoneSlab | BlockId::CobblestoneWall) => {
            [0.48, 0.49, 0.51]
        }
        Some(BlockId::GlassPane) => [0.76, 0.88, 0.92],
        Some(BlockId::IronBars) => [0.52, 0.55, 0.60],
        Some(BlockId::WhiteCarpet) => [0.90, 0.90, 0.88],
        Some(BlockId::Obsidian) => [0.14, 0.10, 0.22],
        Some(BlockId::Basalt) => [0.32, 0.33, 0.36],
        Some(BlockId::SoulSoil) => [0.36, 0.28, 0.23],
        Some(BlockId::BlueIce) => [0.46, 0.72, 0.96],
        Some(BlockId::Fire) => [0.98, 0.56, 0.14],
        Some(BlockId::Sandstone) => [0.86, 0.80, 0.60],
        Some(BlockId::CoalBlock) => [0.16, 0.16, 0.18],
        Some(BlockId::CopperBlock) => [0.78, 0.45, 0.32],
        Some(BlockId::GoldBlock) => [0.96, 0.82, 0.30],
        Some(BlockId::RedstoneBlock) => [0.82, 0.18, 0.16],
        Some(BlockId::LapisBlock) => [0.20, 0.36, 0.78],
        Some(BlockId::DiamondBlock) => [0.38, 0.86, 0.90],
        Some(BlockId::Glowstone) => [0.94, 0.82, 0.46],
        Some(BlockId::Lantern) => [0.92, 0.74, 0.36],
        Some(BlockId::Campfire) => [0.78, 0.44, 0.18],
        Some(BlockId::Anvil) => [0.34, 0.35, 0.38],
        Some(BlockId::ChippedAnvil) => [0.32, 0.33, 0.36],
        Some(BlockId::DamagedAnvil) => [0.30, 0.31, 0.34],
        Some(BlockId::EnchantingTable) => [0.42, 0.18, 0.28],
        Some(BlockId::Bookshelf) => [0.66, 0.50, 0.32],
        Some(BlockId::Barrel) => [0.62, 0.46, 0.28],
        Some(BlockId::Composter) => [0.58, 0.42, 0.24],
        Some(BlockId::OakSign | BlockId::OakWallSign) => [0.72, 0.56, 0.34],
        Some(BlockId::RedSand) => [0.79, 0.42, 0.20],
        Some(BlockId::WhiteConcretePowder) => [0.89, 0.90, 0.91],
        Some(BlockId::WhiteConcrete) => [0.83, 0.85, 0.86],
        Some(BlockId::DragonEgg) => [0.16, 0.10, 0.22],
        Some(BlockId::PointedDripstone) => [0.54, 0.44, 0.35],
        Some(_) | None => {
            let hash = u32::from(material)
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
