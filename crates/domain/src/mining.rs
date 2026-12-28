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
use crate::blocks::{BlockId, block_id};

pub const DEFAULT_EYE_HEIGHT: f32 = 1.62;
pub const MINING_DESTROY_DELAY: u8 = 5;

pub const fn is_fluid(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Water | BlockId::LavaSource))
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
    matches!(block_id(block), Some(BlockId::Torch))
}

pub const fn is_bed(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Bed))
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

pub const fn is_leaves(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_leaves(),
        None => false,
    }
}

pub const fn is_stairs(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_stairs(),
        None => false,
    }
}

pub const fn is_slab(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_slab(),
        None => false,
    }
}

pub const fn is_fence(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_fence(),
        None => false,
    }
}

pub const fn is_fence_gate(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_fence_gate(),
        None => false,
    }
}

pub const fn is_trapdoor(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_trapdoor(),
        None => false,
    }
}

pub const fn is_ladder(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Ladder))
}

pub const fn is_wall(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::CobblestoneWall))
}

pub const fn is_pane_or_bars(block: u16) -> bool {
    match block_id(block) {
        Some(id) => id.is_pane_or_bars(),
        None => false,
    }
}

pub const fn is_carpet(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::WhiteCarpet))
}
