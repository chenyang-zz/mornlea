//! Shared Horizon 5c0aadc mob optics, sky-darken, and spawn-placement rules.

use std::sync::OnceLock;

use domain::blocks::{BLOCK_ID_MAX, BlockId, block_id, state_of};
use engine::native::contracts::light::{LightOpticalCell, LightOpticalTable};

use crate::block_support::{SupportFace, SupportType, is_face_sturdy};
use crate::{is_empty_collision_block, is_lava, is_water};

/// Emitted block-light level for a registered block ID.
pub const fn block_emission(block: u16) -> u8 {
    let Some(state) = state_of(block) else {
        return 0;
    };
    match state.block() {
        BlockId::LightBlock
        | BlockId::Lava
        | BlockId::Fire
        | BlockId::Glowstone
        | BlockId::Lantern
        | BlockId::SeaLantern
        | BlockId::JackOLantern
        | BlockId::Shroomlight => 15,
        BlockId::Torch => 14,
        BlockId::Furnace => match state.lit() {
            Some(true) => 13,
            _ => 0,
        },
        BlockId::SoulFire | BlockId::SoulTorch | BlockId::SoulLantern | BlockId::CryingObsidian => {
            10
        }
        BlockId::Campfire | BlockId::RedstoneLamp => match state.lit() {
            Some(true) => 15,
            _ => 0,
        },
        BlockId::SoulCampfire => match state.lit() {
            Some(true) => 10,
            _ => 0,
        },
        BlockId::EnchantingTable => 7,
        BlockId::RedstoneTorch => match state.lit() {
            Some(true) => 7,
            _ => 0,
        },
        BlockId::MagmaBlock => 3,
        _ => 0,
    }
}

/// Extra block-light attenuation beyond the per-step cost of `1`.
pub const fn block_light_attenuation(block: u16) -> u8 {
    if is_water(block) { 1 } else { 0 }
}

/// Reports whether `block` is an opaque solid cube that blocks light propagation.
pub const fn is_block_opaque(block: u16) -> bool {
    let Some(id) = block_id(block) else {
        return false;
    };
    if id.is_leaves()
        || id.is_sapling()
        || id.is_flower()
        || id.is_mushroom()
        || id.is_double_plant()
        || id.is_bed()
        || crate::arch_shapes::is_non_full_arch_block(block)
    {
        return false;
    }
    !matches!(
        id,
        BlockId::Air
            | BlockId::Glass
            | BlockId::Water
            | BlockId::Lava
            | BlockId::Fire
            | BlockId::SoulFire
            | BlockId::Wheat
            | BlockId::Potato
            | BlockId::Carrot
            | BlockId::ShortGrass
            | BlockId::Door
            | BlockId::Torch
            | BlockId::RedstoneTorch
            | BlockId::SoulTorch
            | BlockId::SnowLayer
            | BlockId::Fern
            | BlockId::SugarCane
            | BlockId::Cactus
    )
}

/// Reports whether `block` interrupts an unobstructed level-15 vertical skylight column.
pub const fn blocks_direct_sky(block: u16) -> bool {
    is_block_opaque(block)
        || is_water(block)
        || match block_id(block) {
            Some(id) => id.is_leaves() || matches!(id, BlockId::Lava),
            None => false,
        }
}

/// Returns the cached dense optical table over `0..BLOCK_ID_MAX` built from
/// [`block_emission`], [`is_block_opaque`], [`block_light_attenuation`], and
/// [`blocks_direct_sky`].
pub fn light_optical_table() -> &'static LightOpticalTable {
    static TABLE: OnceLock<LightOpticalTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let cells = (0..BLOCK_ID_MAX)
            .map(|id| {
                LightOpticalCell::new(
                    block_emission(id),
                    is_block_opaque(id),
                    block_light_attenuation(id),
                    blocks_direct_sky(id),
                )
                .expect("registered block optical properties must be valid")
            })
            .collect();
        LightOpticalTable::try_new(cells).expect("registered block optical table must be non-empty")
    })
}

/// Reports whether replacing `old` with `new` changes any light propagation or
/// emission property.
pub fn light_properties_differ(old: u16, new: u16) -> bool {
    light_optical_table().differs(old, new)
}

/// Horizon Overworld (`ambient_light = 0.0`) brightness curve for a light level in `0..=15`.
pub fn lightmap_brightness(level: u8) -> f32 {
    let clamped = if level > 15 { 15 } else { level };
    let f = f32::from(clamped) / 15.0;
    f / (4.0 - 3.0 * f)
}

/// Reports whether `effective_phase` falls inside the Overworld daytime half-cycle (`< 12_000`).
pub const fn is_daylight(effective_phase: u16) -> bool {
    effective_phase < 12_000
}

/// Horizon Overworld sky-darken penalty (`mobs/world.rs:624`, `mobs/spawn_rules.rs:279`).
pub const fn sky_darken(effective_phase: u16, thundering: bool) -> i32 {
    if thundering {
        10
    } else if is_daylight(effective_phase) {
        0
    } else {
        11
    }
}

/// Reports whether `block` is a valid Overworld monster spawn surface.
pub fn is_monster_spawn_surface(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(id)
            if !id.is_leaves()
                && !matches!(
                    id,
                    BlockId::Bedrock
                        | BlockId::Barrier
                        | BlockId::Glass
                        | BlockId::Water
                        | BlockId::Lava
                        | BlockId::Fire
                        | BlockId::SoulFire
                )
    ) && is_face_sturdy(block, SupportFace::Up, SupportType::Full)
}

/// Reports whether `block` is a valid Overworld animal spawn surface.
pub const fn is_animal_spawn_surface(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Grass))
}

/// Reports whether a block cell provides empty, non-fluid, non-fire clearance for mob spawning.
pub const fn is_valid_mob_spawn_clearance(block: u16) -> bool {
    is_empty_collision_block(block)
        && !is_water(block)
        && !is_lava(block)
        && !matches!(block_id(block), Some(BlockId::Fire | BlockId::SoulFire))
}

/// Horizon `Monster.isDarkEnoughToSpawn` (`mobs/spawn_rules.rs:264-282`) with
/// Overworld defaults (`dimension_type.rs:163-164`: block-light limit `0`, uniform `0..=7`).
pub const fn is_dark_enough_for_monster(
    sky_light: u8,
    block_light: u8,
    sky_darken: i32,
    sky_roll: u8,
    light_roll: u8,
) -> bool {
    if sky_light > (sky_roll % 32) {
        return false;
    }
    if block_light != 0 {
        return false;
    }
    let adjusted = sky_light as i32 - sky_darken;
    let sky_after = if adjusted <= 0 {
        0
    } else if adjusted > u8::MAX as i32 {
        u8::MAX
    } else {
        adjusted as u8
    };
    let effective = if sky_after >= block_light {
        sky_after
    } else {
        block_light
    };
    effective <= (light_roll % 8)
}

/// Horizon `Animal.isBrightEnoughToSpawn` (`mobs/spawn_rules.rs:285-287`).
pub const fn is_bright_for_animal(sky_light: u8, block_light: u8) -> bool {
    let raw = if sky_light >= block_light {
        sky_light
    } else {
        block_light
    };
    raw > 8
}

#[cfg(test)]
#[path = "mob_rules_tests.rs"]
mod tests;
