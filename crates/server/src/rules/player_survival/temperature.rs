use domain::blocks::{BlockId, state_of};
use domain::items::{ARMOR_SLOTS, armor_slot_for_item};
use domain::survival::{FREEZE_DAMAGE_INTERVAL_TICKS, FREEZING_TEMPERATURE_C, MAX_FREEZE_TICKS};
use domain::{BlockPos, Dimension};
use storage::ItemStack;

use super::SurvivalDifficulty;
use crate::core::state::AuthorityReadView;

pub const HEAT_SOURCE_RADIUS: i32 = 4;
pub const HEAT_SOURCE_MIN_DY: i32 = -2;
pub const HEAT_SOURCE_MAX_DY: i32 = 3;
pub const LAVA_HEAT_BONUS_C: i8 = 20;
pub const FIRE_HEAT_BONUS_C: i8 = 16;
pub const FURNACE_HEAT_BONUS_C: i8 = 16;
pub const TORCH_HEAT_BONUS_C: i8 = 12;
pub const LIGHT_BLOCK_HEAT_BONUS_C: i8 = 10;
pub const ARMOR_INSULATION_PER_PIECE_C: i8 = 3;
pub const FREEZE_DAMAGE: f32 = 1.0;
pub const THAW_TICKS_PER_TICK: u16 = 2;

const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 319;
const MIN_TEMPERATURE_C: i8 = -40;
const MAX_TEMPERATURE_C: i8 = 45;

pub fn block_heat_bonus_c(block: u16) -> i8 {
    let Some(state) = state_of(block) else {
        return 0;
    };
    match state.block() {
        BlockId::Lava => LAVA_HEAT_BONUS_C,
        BlockId::Fire | BlockId::SoulFire => FIRE_HEAT_BONUS_C,
        BlockId::Campfire | BlockId::SoulCampfire if state.lit() == Some(true) => FIRE_HEAT_BONUS_C,
        BlockId::Furnace => FURNACE_HEAT_BONUS_C,
        BlockId::Torch | BlockId::Lantern | BlockId::SoulTorch | BlockId::SoulLantern => {
            TORCH_HEAT_BONUS_C
        }
        BlockId::RedstoneTorch if state.lit() == Some(true) => TORCH_HEAT_BONUS_C,
        BlockId::LightBlock
        | BlockId::Glowstone
        | BlockId::SeaLantern
        | BlockId::JackOLantern
        | BlockId::Shroomlight
        | BlockId::MagmaBlock
        | BlockId::CryingObsidian => LIGHT_BLOCK_HEAT_BONUS_C,
        BlockId::RedstoneLamp if state.lit() == Some(true) => LIGHT_BLOCK_HEAT_BONUS_C,
        _ => 0,
    }
}

fn floor_block_coord(value: f32) -> Option<i32> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&floored) {
        return None;
    }
    Some(floored as i32)
}

/// Returns the strongest single heat-source bonus within the player's warmth box.
pub fn nearby_heat_bonus_c(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> i8 {
    let (Some(bx), Some(by), Some(bz)) = (
        floor_block_coord(position[0]),
        floor_block_coord(position[1]),
        floor_block_coord(position[2]),
    ) else {
        return 0;
    };
    let min_y = by.saturating_add(HEAT_SOURCE_MIN_DY).max(WORLD_MIN_Y);
    let max_y = by.saturating_add(HEAT_SOURCE_MAX_DY).min(WORLD_MAX_Y);
    if min_y > max_y {
        return 0;
    }
    let min_x = bx.saturating_sub(HEAT_SOURCE_RADIUS);
    let max_x = bx.saturating_add(HEAT_SOURCE_RADIUS);
    let min_z = bz.saturating_sub(HEAT_SOURCE_RADIUS);
    let max_z = bz.saturating_add(HEAT_SOURCE_RADIUS);
    let mut best = 0_i8;
    for y in min_y..=max_y {
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                let Some(block) = view.block(dimension, BlockPos::new(x, y, z)) else {
                    continue;
                };
                let bonus = block_heat_bonus_c(block);
                if bonus > best {
                    best = bonus;
                    if best >= LAVA_HEAT_BONUS_C {
                        return best;
                    }
                }
            }
        }
    }
    best
}

pub fn intact_armor_pieces(worn: &[ItemStack; ARMOR_SLOTS]) -> u8 {
    let mut count = 0_u8;
    for (slot, stack) in worn.iter().enumerate() {
        let mapped = armor_slot_for_item(stack.item).is_some_and(|(expected, _)| expected == slot);
        let intact = domain::durability_max(stack.item)
            .is_some_and(|max| stack.count >= 1 && (1..=max).contains(&stack.durability));
        if mapped && intact {
            count += 1;
        }
    }
    count
}

pub fn effective_temperature_c(ambient_c: i8, heat_bonus_c: i8, armor_pieces: u8) -> i8 {
    ambient_c
        .saturating_add(heat_bonus_c)
        .saturating_add((armor_pieces.min(4) as i8) * ARMOR_INSULATION_PER_PIECE_C)
        .clamp(MIN_TEMPERATURE_C, MAX_TEMPERATURE_C)
}

pub fn step_freeze_ticks(
    current: u16,
    effective_c: i8,
    difficulty: SurvivalDifficulty,
    tick: u64,
) -> (u16, f32) {
    if difficulty == SurvivalDifficulty::Peaceful {
        return (current.saturating_sub(THAW_TICKS_PER_TICK), 0.0);
    }
    if effective_c <= FREEZING_TEMPERATURE_C {
        let next = current.saturating_add(1).min(MAX_FREEZE_TICKS);
        let damage =
            if next >= MAX_FREEZE_TICKS && tick.is_multiple_of(FREEZE_DAMAGE_INTERVAL_TICKS) {
                FREEZE_DAMAGE
            } else {
                0.0
            };
        (next, damage)
    } else {
        (current.saturating_sub(THAW_TICKS_PER_TICK), 0.0)
    }
}

#[cfg(test)]
#[path = "temperature_tests.rs"]
mod tests;
