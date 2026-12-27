mod step;
mod table;
#[cfg(test)]
mod tests;

pub use step::{MiningKey, MiningStepInput, MiningStepOutcome, MiningSwing, step_mining};
pub use table::{
    BlockMiningSpec, ToolKind, ToolTier, block_mining_spec, crack_stage, destroy_progress,
    destroy_speed, has_correct_tool_for_drops, mining_tool_wear, tool_speed,
};

pub use crate::blocks::{
    BED_FOOT_SOUTH, DOOR_LOWER_FIRST, DOOR_UPPER, TORCH_STANDING, TORCH_WALL_NEG_Z,
};
use crate::blocks::{
    BED_HEAD_EAST, CARROT_FIRST, CARROT_MATURE, FARMLAND_DRY, FARMLAND_WET, LAVA_SOURCE,
    POTATO_FIRST, POTATO_MATURE, SAPLING, SHORT_GRASS, SNOW_LAYER_1, SNOW_LAYER_4, WATER_LEVEL_7,
    WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE,
};

pub const DEFAULT_EYE_HEIGHT: f32 = 1.62;
pub const MINING_DESTROY_DELAY: u8 = 5;

pub const fn is_fluid(block: u16) -> bool {
    matches!(block, WATER_SOURCE..=WATER_LEVEL_7 | LAVA_SOURCE)
}

pub const fn is_farmland(block: u16) -> bool {
    matches!(block, FARMLAND_DRY..=FARMLAND_WET)
}

pub const fn is_crop(block: u16) -> bool {
    matches!(
        block,
        WHEAT_FIRST..=WHEAT_MATURE | POTATO_FIRST..=POTATO_MATURE | CARROT_FIRST..=CARROT_MATURE
    )
}

pub const fn is_wild_grass(block: u16) -> bool {
    block == SHORT_GRASS
}

pub const fn is_sapling(block: u16) -> bool {
    block == SAPLING
}

pub const fn is_plant(block: u16) -> bool {
    is_crop(block) || is_wild_grass(block) || is_sapling(block)
}

pub const fn is_door(block: u16) -> bool {
    matches!(block, DOOR_LOWER_FIRST..=DOOR_UPPER)
}

pub const fn is_torch(block: u16) -> bool {
    matches!(block, TORCH_STANDING..=TORCH_WALL_NEG_Z)
}

pub const fn is_bed(block: u16) -> bool {
    matches!(block, BED_FOOT_SOUTH..=BED_HEAD_EAST)
}

pub const fn is_snow_layer(block: u16) -> bool {
    matches!(block, SNOW_LAYER_1..=SNOW_LAYER_4)
}
