mod step;
mod table;
#[cfg(test)]
mod tests;

pub use step::{
    MiningKey, MiningMode, MiningStepInput, MiningStepOutcome, MiningSwing, step_mining,
};
pub use table::{
    BlockMiningSpec, ToolKind, ToolTier, block_mining_spec, can_destroy_block,
    can_destroy_block_in_creative, can_mine_block, crack_stage, destroy_progress, destroy_speed,
    has_correct_tool_for_drops, is_creative_breakable, mining_tool_wear, tool_speed,
};

pub use crate::blocks::{
    BED_FOOT_SOUTH, DOOR_LOWER_FIRST, DOOR_UPPER, TORCH_STANDING, TORCH_WALL_NEG_Z,
};
use crate::blocks::{BlockId, block_id};

pub const DEFAULT_EYE_HEIGHT: f32 = 1.62;
pub const MINING_DESTROY_DELAY: u8 = 5;

pub const fn is_fluid(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Water | BlockId::Lava))
}

pub const fn is_fire(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Fire | BlockId::SoulFire))
}

pub const fn is_farmland(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Farmland))
}

pub const fn is_crop(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(BlockId::Wheat | BlockId::Potato | BlockId::Carrot)
    )
}

pub const fn is_wild_grass(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(BlockId::ShortGrass | BlockId::Fern | BlockId::TallGrass | BlockId::LargeFern)
    )
}

pub const fn is_sapling(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_sapling(),
        None => false,
    }
}

pub const fn is_flower(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_flower(),
        None => false,
    }
}

pub const fn is_double_plant(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_double_plant(),
        None => false,
    }
}

pub const fn is_mushroom(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_mushroom(),
        None => false,
    }
}

pub const fn is_sugar_cane(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::SugarCane))
}

pub const fn is_cactus(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Cactus))
}

pub const fn is_plant(block: u16) -> bool {
    is_crop(block)
        || is_wild_grass(block)
        || is_sapling(block)
        || is_flower(block)
        || is_mushroom(block)
        || is_sugar_cane(block)
}

pub const fn is_door(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Door))
}

pub const fn is_torch(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(BlockId::Torch | BlockId::RedstoneTorch | BlockId::SoulTorch)
    )
}

pub const fn is_bed(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_bed(),
        None => false,
    }
}

pub const fn is_snow_layer(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::SnowLayer))
}

pub const fn is_oak_log(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::OakLog))
}

pub const fn is_log(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_log(),
        None => false,
    }
}

pub const fn is_furnace(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Furnace))
}

pub const fn is_chest(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Chest))
}

pub const fn is_storage_container(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Chest | BlockId::Barrel))
}

pub const fn is_barrel(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Barrel))
}

pub const fn is_campfire(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(BlockId::Campfire | BlockId::SoulCampfire)
    )
}

pub const fn is_composter(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Composter))
}

pub const fn is_lantern(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(BlockId::Lantern | BlockId::SoulLantern)
    )
}

pub const fn is_anvil(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_anvil(),
        None => false,
    }
}

pub const fn is_sign(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_sign(),
        None => false,
    }
}

pub const fn is_wool(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_wool(),
        None => false,
    }
}

pub const fn is_intact_shovel(item: u16) -> bool {
    crate::items::is_intact_shovel(item)
}

pub const fn is_intact_hoe(item: u16) -> bool {
    crate::items::is_intact_hoe(item)
}

pub const fn is_intact_axe(item: u16) -> bool {
    crate::items::is_intact_axe(item)
}

/// Returns the vanilla/Horizon composter layer fill probability (`30`, `50`, `65`, or `85`%)
/// for compostable items, or `None` for non-compostable items.
pub const fn compost_chance_percent(item: u16) -> Option<u8> {
    use crate::items::*;
    match item {
        ITEM_WHEAT_SEEDS | ITEM_MELON_SLICE | ITEM_SAPLING | ITEM_BIRCH_SAPLING
        | ITEM_SPRUCE_SAPLING | ITEM_JUNGLE_SAPLING | ITEM_ACACIA_SAPLING | ITEM_LEAVES
        | ITEM_BIRCH_LEAVES | ITEM_SPRUCE_LEAVES | ITEM_JUNGLE_LEAVES | ITEM_ACACIA_LEAVES
        | ITEM_FERN => Some(30),
        ITEM_SUGAR_CANE | ITEM_CACTUS => Some(50),
        ITEM_WHEAT
        | ITEM_POTATO
        | ITEM_CARROT
        | ITEM_MELON
        | ITEM_PUMPKIN
        | ITEM_DANDELION
        | ITEM_POPPY
        | ITEM_BLUE_ORCHID
        | ITEM_ALLIUM
        | ITEM_AZURE_BLUET
        | ITEM_OXEYE_DAISY
        | ITEM_CORNFLOWER
        | ITEM_LILY_OF_THE_VALLEY
        | ITEM_BROWN_MUSHROOM
        | ITEM_RED_MUSHROOM
        | ITEM_APPLE => Some(65),
        ITEM_BREAD => Some(85),
        _ => None,
    }
}

pub const fn is_leaves(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_leaves(),
        None => false,
    }
}
