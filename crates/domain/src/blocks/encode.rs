use super::types::{
    Axis, BedPart, BlockId, BlockState, ChestType, DoorHalf, DoorHinge, HorizontalFacing,
    PlantHalf, TorchMount,
};
use super::{
    ACACIA_LEAVES, ACACIA_LOG, ACACIA_PLANKS, ACACIA_SAPLING, AIR, ALLIUM, AZURE_BLUET, BARRIER,
    BASALT, BED_FOOT_SOUTH, BED_HEAD_SOUTH, BEDROCK, BIRCH_LEAVES, BIRCH_LOG, BIRCH_PLANKS,
    BIRCH_SAPLING, BLUE_ICE, BLUE_ORCHID, BRICK, BROWN_MUSHROOM, CACTUS, CARROT_FIRST, CHEST, CLAY,
    COAL_ORE, COBBLED_DEEPSLATE, COBBLESTONE, COPPER_ORE, CORNFLOWER, DANDELION, DEEPSLATE,
    DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
    DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT,
    DOOR_LOWER_SOUTH_CLOSED, DOOR_UPPER, FARMLAND_DRY, FERN, FURNACE, GLASS, GOLD_ORE, GRASS,
    GRAVEL, IRON_BLOCK, IRON_ORE, JUNGLE_LEAVES, JUNGLE_LOG, JUNGLE_PLANKS, JUNGLE_SAPLING,
    LAPIS_ORE, LARGE_FERN_LOWER, LAVA_FALLING, LAVA_SOURCE, LEAVES, LIGHT_BLOCK,
    LILY_OF_THE_VALLEY, MELON, MOSSY_COBBLESTONE, OAK_LOG, OAK_PLANKS, OBSIDIAN, OXEYE_DAISY,
    POPPY, POTATO_FIRST, PUMPKIN, RED_MUSHROOM, REDSTONE_ORE, ROOF_TILE, SAND, SAPLING,
    SHORT_GRASS, SMOOTH_STONE, SNOW_BLOCK, SNOW_LAYER_1, SOUL_SOIL, SPRUCE_LEAVES, SPRUCE_LOG,
    SPRUCE_PLANKS, SPRUCE_SAPLING, STONE, STONE_BRICK, SUGAR_CANE, TALL_GRASS_LOWER, TNT,
    TORCH_STANDING, WATER_SOURCE, WHEAT_FIRST, WHITE_WOOL, WORKBENCH,
};

pub(super) const OAK_LOG_EXTRA_BASE: u16 = 105;
pub(super) const FURNACE_EXTRA_BASE: u16 = 107;
pub(super) const CHEST_EXTRA_BASE: u16 = 114;
pub(super) const LEAVES_EXTRA_BASE: u16 = 125;
pub(super) const DOOR_EXTRA_BASE: u16 = 138;

const fn log_axis_offset(axis: Axis) -> u16 {
    match axis {
        Axis::Y => 0,
        Axis::X => 1,
        Axis::Z => 2,
    }
}

pub(super) const fn leaves_offset(distance: u8, persistent: bool) -> u16 {
    (distance as u16 - 1) * 2 + persistent as u16
}

const fn plant_half_offset(half: PlantHalf) -> u16 {
    match half {
        PlantHalf::Lower => 0,
        PlantHalf::Upper => 1,
    }
}

const fn encode_log(base: u16, state: BlockState) -> u16 {
    match state.axis() {
        Some(axis) => base + log_axis_offset(axis),
        None => unreachable!(),
    }
}

const fn encode_leaves(base: u16, state: BlockState) -> u16 {
    match (state.leaf_distance(), state.persistent()) {
        (Some(distance), Some(persistent)) => base + leaves_offset(distance, persistent),
        _ => unreachable!(),
    }
}

const fn encode_double_plant(base: u16, state: BlockState) -> u16 {
    match state.plant_half() {
        Some(half) => base + plant_half_offset(half),
        None => unreachable!(),
    }
}

const fn encode_aged(base: u16, state: BlockState) -> u16 {
    match state.age() {
        Some(age) => base + age as u16,
        None => unreachable!(),
    }
}

pub const fn state_id(state: BlockState) -> u16 {
    if state.block().is_survival_block() {
        return super::survival_table::encode_survival_state(state);
    }
    if state.block().is_luminous_block() {
        return super::luminous::encode_luminous_state(state);
    }
    if state.is_waterlogged() {
        return super::waterlog::encode_waterlogged_state(state);
    }
    match state.block() {
        BlockId::Air => AIR,
        BlockId::Barrier => BARRIER,
        BlockId::Stone => STONE,
        BlockId::Dirt => DIRT,
        BlockId::Grass => GRASS,
        BlockId::Bedrock => BEDROCK,
        BlockId::StoneBrick => STONE_BRICK,
        BlockId::CoalOre => COAL_ORE,
        BlockId::IronOre => IRON_ORE,
        BlockId::Furnace => {
            let (Some(facing), Some(lit)) = (state.facing(), state.lit()) else {
                unreachable!()
            };
            let raw = (facing as u16) * 2 + lit as u16;
            if raw == 4 {
                FURNACE
            } else if raw < 4 {
                FURNACE_EXTRA_BASE + raw
            } else {
                FURNACE_EXTRA_BASE + raw - 1
            }
        }
        BlockId::IronBlock => IRON_BLOCK,
        BlockId::Chest => {
            let (Some(facing), Some(chest_type)) = (state.facing(), state.chest_type()) else {
                unreachable!()
            };
            let kind = match chest_type {
                ChestType::Single => 0,
                ChestType::Left => 1,
                ChestType::Right => 2,
            };
            let raw = (facing as u16) * 3 + kind;
            if raw == 6 {
                CHEST
            } else if raw < 6 {
                CHEST_EXTRA_BASE + raw
            } else {
                CHEST_EXTRA_BASE + raw - 1
            }
        }
        BlockId::LightBlock => LIGHT_BLOCK,
        BlockId::Cobblestone => COBBLESTONE,
        BlockId::SmoothStone => SMOOTH_STONE,
        BlockId::Sand => SAND,
        BlockId::Gravel => GRAVEL,
        BlockId::OakLog => match state.axis() {
            Some(Axis::Y) => OAK_LOG,
            Some(Axis::X) => OAK_LOG_EXTRA_BASE,
            Some(Axis::Z) => OAK_LOG_EXTRA_BASE + 1,
            None => unreachable!(),
        },
        BlockId::OakPlanks => OAK_PLANKS,
        BlockId::Leaves => {
            let (Some(distance), Some(persistent)) = (state.leaf_distance(), state.persistent())
            else {
                unreachable!()
            };
            if distance == 1 && !persistent {
                LEAVES
            } else {
                LEAVES_EXTRA_BASE + leaves_offset(distance, persistent) - 1
            }
        }
        BlockId::Glass => GLASS,
        BlockId::Brick => BRICK,
        BlockId::WhiteWool => WHITE_WOOL,
        BlockId::RoofTile => ROOF_TILE,
        BlockId::Clay => CLAY,
        BlockId::SnowBlock => SNOW_BLOCK,
        BlockId::MossyCobblestone => MOSSY_COBBLESTONE,
        BlockId::Water => match state.water_level() {
            Some(level) => WATER_SOURCE + level as u16,
            None => unreachable!(),
        },
        BlockId::Farmland => match state.moisture() {
            Some(moisture) => FARMLAND_DRY + moisture as u16,
            None => unreachable!(),
        },
        BlockId::Wheat => encode_aged(WHEAT_FIRST, state),
        BlockId::Workbench => WORKBENCH,
        BlockId::Potato => encode_aged(POTATO_FIRST, state),
        BlockId::Carrot => encode_aged(CARROT_FIRST, state),
        BlockId::Door => {
            let (Some(facing), Some(half), Some(hinge), Some(open)) = (
                state.facing(),
                state.door_half(),
                state.door_hinge(),
                state.open(),
            ) else {
                unreachable!()
            };
            if matches!(half, DoorHalf::Lower) && matches!(hinge, DoorHinge::Left) {
                DOOR_LOWER_SOUTH_CLOSED + (facing as u16) * 2 + open as u16
            } else if matches!(facing, HorizontalFacing::South)
                && matches!(half, DoorHalf::Upper)
                && matches!(hinge, DoorHinge::Left)
                && !open
            {
                DOOR_UPPER
            } else {
                let half_idx = match half {
                    DoorHalf::Lower => 0,
                    DoorHalf::Upper => 1,
                };
                let hinge_idx = match hinge {
                    DoorHinge::Left => 0,
                    DoorHinge::Right => 1,
                };
                let within_facing = half_idx * 4 + hinge_idx * 2 + open as u16 - 2;
                let facing_idx = facing as u16;
                if facing_idx == 0 {
                    if within_facing < 2 {
                        DOOR_EXTRA_BASE + within_facing
                    } else {
                        DOOR_EXTRA_BASE + within_facing - 1
                    }
                } else {
                    DOOR_EXTRA_BASE + 5 + (facing_idx - 1) * 6 + within_facing
                }
            }
        }
        BlockId::Torch => match state.torch_mount() {
            Some(TorchMount::Standing) => TORCH_STANDING,
            Some(TorchMount::WallPosX) => TORCH_STANDING + 1,
            Some(TorchMount::WallNegX) => TORCH_STANDING + 2,
            Some(TorchMount::WallPosZ) => TORCH_STANDING + 3,
            Some(TorchMount::WallNegZ) => TORCH_STANDING + 4,
            None => unreachable!(),
        },
        BlockId::Bed => {
            let (Some(part), Some(facing)) = (state.bed_part(), state.facing()) else {
                unreachable!()
            };
            let base = match part {
                BedPart::Foot => BED_FOOT_SOUTH,
                BedPart::Head => BED_HEAD_SOUTH,
            };
            base + facing as u16
        }
        BlockId::ShortGrass => SHORT_GRASS,
        BlockId::SnowLayer => match state.snow_layers() {
            Some(layers) => SNOW_LAYER_1 + (layers as u16 - 1),
            None => unreachable!(),
        },
        BlockId::Sapling => SAPLING,
        BlockId::Lava => match state.lava_level() {
            Some(0) => LAVA_SOURCE,
            Some(level) => LAVA_FALLING + (level as u16 - 1),
            None => unreachable!(),
        },
        BlockId::Deepslate => DEEPSLATE,
        BlockId::CobbledDeepslate => COBBLED_DEEPSLATE,
        BlockId::CopperOre => COPPER_ORE,
        BlockId::GoldOre => GOLD_ORE,
        BlockId::RedstoneOre => REDSTONE_ORE,
        BlockId::LapisOre => LAPIS_ORE,
        BlockId::DiamondOre => DIAMOND_ORE,
        BlockId::DeepslateCoalOre => DEEPSLATE_COAL_ORE,
        BlockId::DeepslateIronOre => DEEPSLATE_IRON_ORE,
        BlockId::DeepslateCopperOre => DEEPSLATE_COPPER_ORE,
        BlockId::DeepslateGoldOre => DEEPSLATE_GOLD_ORE,
        BlockId::DeepslateRedstoneOre => DEEPSLATE_REDSTONE_ORE,
        BlockId::DeepslateLapisOre => DEEPSLATE_LAPIS_ORE,
        BlockId::DeepslateDiamondOre => DEEPSLATE_DIAMOND_ORE,
        BlockId::BirchLog => encode_log(BIRCH_LOG, state),
        BlockId::SpruceLog => encode_log(SPRUCE_LOG, state),
        BlockId::JungleLog => encode_log(JUNGLE_LOG, state),
        BlockId::AcaciaLog => encode_log(ACACIA_LOG, state),
        BlockId::BirchPlanks => BIRCH_PLANKS,
        BlockId::SprucePlanks => SPRUCE_PLANKS,
        BlockId::JunglePlanks => JUNGLE_PLANKS,
        BlockId::AcaciaPlanks => ACACIA_PLANKS,
        BlockId::BirchLeaves => encode_leaves(BIRCH_LEAVES, state),
        BlockId::SpruceLeaves => encode_leaves(SPRUCE_LEAVES, state),
        BlockId::JungleLeaves => encode_leaves(JUNGLE_LEAVES, state),
        BlockId::AcaciaLeaves => encode_leaves(ACACIA_LEAVES, state),
        BlockId::BirchSapling => BIRCH_SAPLING,
        BlockId::SpruceSapling => SPRUCE_SAPLING,
        BlockId::JungleSapling => JUNGLE_SAPLING,
        BlockId::AcaciaSapling => ACACIA_SAPLING,
        BlockId::Dandelion => DANDELION,
        BlockId::Poppy => POPPY,
        BlockId::BlueOrchid => BLUE_ORCHID,
        BlockId::Allium => ALLIUM,
        BlockId::AzureBluet => AZURE_BLUET,
        BlockId::OxeyeDaisy => OXEYE_DAISY,
        BlockId::Cornflower => CORNFLOWER,
        BlockId::LilyOfTheValley => LILY_OF_THE_VALLEY,
        BlockId::Fern => FERN,
        BlockId::TallGrass => encode_double_plant(TALL_GRASS_LOWER, state),
        BlockId::LargeFern => encode_double_plant(LARGE_FERN_LOWER, state),
        BlockId::SugarCane => encode_aged(SUGAR_CANE, state),
        BlockId::Cactus => encode_aged(CACTUS, state),
        BlockId::BrownMushroom => BROWN_MUSHROOM,
        BlockId::RedMushroom => RED_MUSHROOM,
        BlockId::Pumpkin => PUMPKIN,
        BlockId::Melon => MELON,
        BlockId::Obsidian => OBSIDIAN,
        BlockId::Basalt => encode_log(BASALT, state),
        BlockId::SoulSoil => SOUL_SOIL,
        BlockId::BlueIce => BLUE_ICE,
        BlockId::Fire | BlockId::SoulFire | BlockId::Netherrack => {
            super::fire::encode_fire_state(state)
        }
        BlockId::Tnt => TNT,
        BlockId::RedSand
        | BlockId::WhiteConcretePowder
        | BlockId::WhiteConcrete
        | BlockId::DragonEgg
        | BlockId::PointedDripstone => super::gravity::encode_gravity_state(state),
        other if other.is_arch_block() => super::arch_table::encode_arch_state(state),
        _ => AIR,
    }
}
