mod step;
mod table;
#[cfg(test)]
mod tests;

pub use step::{MiningKey, MiningStepInput, MiningStepOutcome, MiningSwing, step_mining};
pub use table::{
    BlockMiningSpec, ToolKind, ToolTier, block_mining_spec, crack_stage, destroy_progress,
    destroy_speed, has_correct_tool_for_drops, mining_tool_wear, tool_speed,
};

pub const DOOR_LOWER_FIRST: u16 = 62;
pub const DOOR_UPPER: u16 = 70;
pub const TORCH_STANDING: u16 = 71;
pub const TORCH_WALL_NEG_Z: u16 = 75;
pub const BED_FOOT_SOUTH: u16 = 76;
const BED_HEAD_SPAN: u16 = 7;

pub const DEFAULT_EYE_HEIGHT: f32 = 1.62;
pub const MINING_DESTROY_DELAY: u8 = 5;

pub const fn is_fluid(block: u16) -> bool {
    matches!(block, 27..=34)
}

pub const fn is_farmland(block: u16) -> bool {
    matches!(block, 35..=36)
}

pub const fn is_crop(block: u16) -> bool {
    matches!(block, 37..=44 | 46..=53 | 54..=61)
}

pub const fn is_wild_grass(block: u16) -> bool {
    block == 84
}

pub const fn is_sapling(block: u16) -> bool {
    block == 89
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
    block >= BED_FOOT_SOUTH && block <= BED_FOOT_SOUTH + BED_HEAD_SPAN
}

pub const fn is_snow_layer(block: u16) -> bool {
    matches!(block, 85..=88)
}
