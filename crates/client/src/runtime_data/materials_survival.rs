use domain::blocks::{BedPart, BlockId, BlockState, DyeColor, Facing6, HorizontalFacing};

const fn horizontal_face_index(facing: HorizontalFacing) -> usize {
    match facing {
        HorizontalFacing::West => 0,
        HorizontalFacing::East => 1,
        HorizontalFacing::North => 4,
        HorizontalFacing::South => 5,
    }
}

const fn facing6_face_index(facing: Facing6) -> usize {
    match facing {
        Facing6::West => 0,
        Facing6::East => 1,
        Facing6::Down => 2,
        Facing6::Up => 3,
        Facing6::North => 4,
        Facing6::South => 5,
    }
}

pub(super) const fn survival_block_material(state: BlockState) -> Option<[u16; 6]> {
    let block = state.block();
    if let Some(color) = DyeColor::from_wool_block(block) {
        if matches!(color, DyeColor::White) {
            return Some([22; 6]);
        }
        return Some([287 + (color as u16 - 1); 6]);
    }
    if let Some(color) = DyeColor::from_bed_block(block) {
        let Some(facing) = state.facing() else {
            unreachable!()
        };
        let part_offset = match state.bed_part() {
            Some(BedPart::Foot) => 0u16,
            Some(BedPart::Head) => 4u16,
            None => unreachable!(),
        };
        let base = if matches!(color, DyeColor::White) {
            60 + part_offset
        } else {
            302 + (color as u16 - 1) * 8 + part_offset
        };
        return Some([20, 20, 20, base + facing as u16, 20, 20]);
    }
    Some(match block {
        BlockId::Sandstone => [258, 258, 259, 257, 258, 258],
        BlockId::CoalBlock => [260; 6],
        BlockId::CopperBlock => [261; 6],
        BlockId::GoldBlock => [262; 6],
        BlockId::RedstoneBlock => [263; 6],
        BlockId::LapisBlock => [264; 6],
        BlockId::DiamondBlock => [265; 6],
        BlockId::Glowstone => [266; 6],
        BlockId::Lantern => [267; 6],
        BlockId::Campfire => {
            if matches!(state.lit(), Some(true)) {
                [268, 268, 268, 269, 268, 268]
            } else {
                [268; 6]
            }
        }
        BlockId::Anvil => [270, 270, 270, 271, 270, 270],
        BlockId::ChippedAnvil => [270, 270, 270, 272, 270, 270],
        BlockId::DamagedAnvil => [270, 270, 270, 273, 270, 270],
        BlockId::EnchantingTable => [275, 275, 276, 274, 275, 275],
        BlockId::Bookshelf => [277, 277, 20, 20, 277, 277],
        BlockId::Barrel => {
            let Some(facing) = state.facing6() else {
                unreachable!()
            };
            let Some(open) = state.open() else {
                unreachable!()
            };
            let mut faces = [280; 6];
            faces[facing6_face_index(facing)] = if open { 279 } else { 278 };
            faces[facing6_face_index(facing.opposite())] = 281;
            faces
        }
        BlockId::Composter => {
            let top = match state.composter_level() {
                Some(8) => 285,
                Some(1..=7) => 284,
                Some(0) => 283,
                _ => unreachable!(),
            };
            [282, 282, 283, top, 282, 282]
        }
        BlockId::OakSign | BlockId::OakWallSign => [286; 6],
        BlockId::RedstoneTorch => {
            if matches!(state.lit(), Some(true)) {
                [459; 6]
            } else {
                [460; 6]
            }
        }
        BlockId::SeaLantern => [461; 6],
        BlockId::JackOLantern => {
            let Some(facing) = state.facing() else {
                unreachable!()
            };
            let mut faces = [219, 219, 218, 218, 219, 219];
            faces[horizontal_face_index(facing)] = 462;
            faces
        }
        BlockId::SoulTorch => [463; 6],
        BlockId::SoulLantern => [464; 6],
        BlockId::SoulCampfire => {
            if matches!(state.lit(), Some(true)) {
                [268, 268, 268, 465, 268, 268]
            } else {
                [268; 6]
            }
        }
        BlockId::RedstoneLamp => {
            if matches!(state.lit(), Some(true)) {
                [467; 6]
            } else {
                [466; 6]
            }
        }
        BlockId::Shroomlight => [468; 6],
        BlockId::MagmaBlock => [469; 6],
        BlockId::CryingObsidian => [470; 6],
        _ => return None,
    })
}
