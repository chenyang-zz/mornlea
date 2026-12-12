use crate::items::{
    ITEM_BROKEN_IRON_PICKAXE, ITEM_BROKEN_STONE_PICKAXE, ITEM_IRON_PICKAXE, ITEM_NONE,
    ITEM_STONE_PICKAXE,
};
pub const DOOR_LOWER_FIRST: u16 = 62;
pub const DOOR_UPPER: u16 = 70;
pub const BED_FOOT_SOUTH: u16 = 76;
const BED_HEAD_SPAN: u16 = 7;

pub const DEFAULT_EYE_HEIGHT: f32 = 1.62;

pub fn is_farmland(block: u16) -> bool {
    (35..=36).contains(&block)
}

pub fn is_crop(block: u16) -> bool {
    (37..=44).contains(&block) || (46..=53).contains(&block) || (54..=61).contains(&block)
}

pub fn is_wild_grass(block: u16) -> bool {
    block == 84
}

pub fn is_sapling(block: u16) -> bool {
    block == 89
}

pub fn is_door(block: u16) -> bool {
    (DOOR_LOWER_FIRST..=DOOR_UPPER).contains(&block)
}

pub fn interaction_target(block: u16, below: impl FnOnce() -> Option<u16>) -> bool {
    if block == 0 || (27..=34).contains(&block) {
        return false;
    }
    let open = |id: u16| (DOOR_LOWER_FIRST..DOOR_UPPER).contains(&id) && !id.is_multiple_of(2);
    if block == DOOR_UPPER {
        return !below().is_some_and(open);
    }
    !open(block)
}

pub fn is_bed(block: u16) -> bool {
    (BED_FOOT_SOUTH..=BED_FOOT_SOUTH + BED_HEAD_SPAN).contains(&block)
}

pub fn is_snow_layer(block: u16) -> bool {
    (85..=88).contains(&block)
}

const FIVE_TICK_BLOCKS: [u16; 9] = [3, 4, 15, 16, 19, 20, 22, 24, 25];

const WOOD_BLOCKS: [u16; 3] = [17, 18, 45];

const STONE_TIER: [u16; 6] = [2, 13, 14, 21, 23, 26];

const STONEBRICK_TIER: [u16; 6] = [6, 9, 11, 12, 7, 8];

const IRON_BLOCK: u16 = 10;

/// Returns required ticks and harvestability. Zero ticks means unmineable.
pub fn mining_rule(block: u16, held: u16) -> (u16, bool) {
    if is_door(block) || is_bed(block) {
        return (15, true);
    }
    if is_crop(block) || is_wild_grass(block) || is_sapling(block) {
        return (1, true);
    }
    if is_snow_layer(block) {
        return (1, false);
    }
    if is_farmland(block) || FIVE_TICK_BLOCKS.contains(&block) {
        return (5, true);
    }
    if WOOD_BLOCKS.contains(&block) {
        return (15, true);
    }
    if STONE_TIER.contains(&block) {
        return match held {
            ITEM_NONE | ITEM_BROKEN_STONE_PICKAXE | ITEM_BROKEN_IRON_PICKAXE => (30, true),
            ITEM_STONE_PICKAXE => (15, true),
            ITEM_IRON_PICKAXE => (8, true),
            _ => (30, false),
        };
    }
    if STONEBRICK_TIER.contains(&block) {
        return match held {
            ITEM_STONE_PICKAXE => (15, true),
            ITEM_IRON_PICKAXE => (8, true),
            _ => (30, false),
        };
    }
    if block == IRON_BLOCK {
        return match held {
            ITEM_STONE_PICKAXE => (20, false),
            ITEM_IRON_PICKAXE => (10, true),
            _ => (40, false),
        };
    }
    (0, false)
}
