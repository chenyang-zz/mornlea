//! Explosion blast resistance, ray-march geometry, and entity damage/knockback rules.
//!
//! Aligned with Horizon `crates/horizon-client/src/game/entities/explosion.rs` (`57d9f040`).

use std::sync::LazyLock;

use domain::blocks::{BlockId, state_of};

pub const FLUID_BLAST_RESISTANCE: f32 = 100.0;
pub const INDESTRUCTIBLE_BLAST_RESISTANCE: f32 = 3_600_000.0;
pub const RAY_STEP_LENGTH: f64 = 0.3;
pub const RAY_AIR_STEP_DECAY: f32 = 0.225_000_01;
pub const EXPLOSION_RAY_COUNT: usize = 1352;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockInteraction {
    Keep,
    Destroy,
    DestroyWithDecay,
}

const fn block_id_blast_resistance(block: BlockId) -> f32 {
    match block {
        BlockId::Air => 0.0,
        BlockId::Bedrock => 3_600_000.0,
        BlockId::Barrier => 3_600_000.8,
        BlockId::Obsidian
        | BlockId::CryingObsidian
        | BlockId::EnchantingTable
        | BlockId::Anvil
        | BlockId::ChippedAnvil
        | BlockId::DamagedAnvil => 1_200.0,
        BlockId::Water | BlockId::Lava => FLUID_BLAST_RESISTANCE,
        BlockId::DragonEgg => 9.0,
        BlockId::Stone
        | BlockId::StoneBrick
        | BlockId::Cobblestone
        | BlockId::SmoothStone
        | BlockId::MossyCobblestone
        | BlockId::Deepslate
        | BlockId::CobbledDeepslate
        | BlockId::Brick
        | BlockId::RoofTile
        | BlockId::IronBlock
        | BlockId::CoalBlock
        | BlockId::CopperBlock
        | BlockId::GoldBlock
        | BlockId::RedstoneBlock
        | BlockId::LapisBlock
        | BlockId::DiamondBlock
        | BlockId::CobblestoneStairs
        | BlockId::CobblestoneSlab
        | BlockId::CobblestoneWall
        | BlockId::IronBars => 6.0,
        BlockId::Basalt => 4.2,
        BlockId::Furnace | BlockId::Lantern | BlockId::SoulLantern => 3.5,
        BlockId::CoalOre
        | BlockId::IronOre
        | BlockId::CopperOre
        | BlockId::GoldOre
        | BlockId::RedstoneOre
        | BlockId::LapisOre
        | BlockId::DiamondOre
        | BlockId::DeepslateCoalOre
        | BlockId::DeepslateIronOre
        | BlockId::DeepslateCopperOre
        | BlockId::DeepslateGoldOre
        | BlockId::DeepslateRedstoneOre
        | BlockId::DeepslateLapisOre
        | BlockId::DeepslateDiamondOre
        | BlockId::OakPlanks
        | BlockId::BirchPlanks
        | BlockId::SprucePlanks
        | BlockId::JunglePlanks
        | BlockId::AcaciaPlanks
        | BlockId::OakStairs
        | BlockId::OakSlab
        | BlockId::OakFence
        | BlockId::OakFenceGate
        | BlockId::OakTrapdoor
        | BlockId::Door
        | BlockId::PointedDripstone => 3.0,
        BlockId::BlueIce => 2.8,
        BlockId::Chest | BlockId::Barrel | BlockId::Workbench => 2.5,
        BlockId::OakLog
        | BlockId::BirchLog
        | BlockId::SpruceLog
        | BlockId::JungleLog
        | BlockId::AcaciaLog
        | BlockId::Campfire
        | BlockId::SoulCampfire => 2.0,
        BlockId::WhiteConcrete => 1.8,
        BlockId::Bookshelf => 1.5,
        BlockId::Pumpkin
        | BlockId::JackOLantern
        | BlockId::Melon
        | BlockId::Shroomlight
        | BlockId::OakSign
        | BlockId::OakWallSign => 1.0,
        BlockId::Sandstone
        | BlockId::WhiteWool
        | BlockId::OrangeWool
        | BlockId::MagentaWool
        | BlockId::LightBlueWool
        | BlockId::YellowWool
        | BlockId::LimeWool
        | BlockId::PinkWool
        | BlockId::GrayWool
        | BlockId::LightGrayWool
        | BlockId::CyanWool
        | BlockId::PurpleWool
        | BlockId::BlueWool
        | BlockId::BrownWool
        | BlockId::GreenWool
        | BlockId::RedWool
        | BlockId::BlackWool => 0.8,
        BlockId::Grass
        | BlockId::Gravel
        | BlockId::Clay
        | BlockId::Farmland
        | BlockId::Composter => 0.6,
        BlockId::Dirt
        | BlockId::Sand
        | BlockId::RedSand
        | BlockId::SoulSoil
        | BlockId::WhiteConcretePowder
        | BlockId::MagmaBlock => 0.5,
        BlockId::Netherrack | BlockId::Cactus | BlockId::Ladder => 0.4,
        BlockId::Glass
        | BlockId::GlassPane
        | BlockId::Glowstone
        | BlockId::LightBlock
        | BlockId::SeaLantern
        | BlockId::RedstoneLamp => 0.3,
        BlockId::Leaves
        | BlockId::BirchLeaves
        | BlockId::SpruceLeaves
        | BlockId::JungleLeaves
        | BlockId::AcaciaLeaves
        | BlockId::SnowBlock
        | BlockId::Bed
        | BlockId::OrangeBed
        | BlockId::MagentaBed
        | BlockId::LightBlueBed
        | BlockId::YellowBed
        | BlockId::LimeBed
        | BlockId::PinkBed
        | BlockId::GrayBed
        | BlockId::LightGrayBed
        | BlockId::CyanBed
        | BlockId::PurpleBed
        | BlockId::BlueBed
        | BlockId::BrownBed
        | BlockId::GreenBed
        | BlockId::RedBed
        | BlockId::BlackBed => 0.2,
        BlockId::SnowLayer | BlockId::WhiteCarpet => 0.1,
        BlockId::Tnt
        | BlockId::Fire
        | BlockId::SoulFire
        | BlockId::Wheat
        | BlockId::Potato
        | BlockId::Carrot
        | BlockId::Torch
        | BlockId::RedstoneTorch
        | BlockId::SoulTorch
        | BlockId::ShortGrass
        | BlockId::Fern
        | BlockId::TallGrass
        | BlockId::LargeFern
        | BlockId::SugarCane
        | BlockId::BrownMushroom
        | BlockId::RedMushroom
        | BlockId::Sapling
        | BlockId::BirchSapling
        | BlockId::SpruceSapling
        | BlockId::JungleSapling
        | BlockId::AcaciaSapling
        | BlockId::Dandelion
        | BlockId::Poppy
        | BlockId::BlueOrchid
        | BlockId::Allium
        | BlockId::AzureBluet
        | BlockId::OxeyeDaisy
        | BlockId::Cornflower
        | BlockId::LilyOfTheValley => 0.0,
    }
}

const BLOCK_BLAST_RESISTANCE: [f32; BlockId::COUNT] = {
    let mut table = [0.0f32; BlockId::COUNT];
    let mut i = 0usize;
    while i < BlockId::COUNT {
        let block = BlockId::ALL[i];
        table[block.index()] = block_id_blast_resistance(block);
        i += 1;
    }
    table
};

/// Returns the effective blast resistance for `block`, or `None` for air.
///
/// Unregistered block IDs default to indestructible resistance, and fluid or
/// waterlogged states take `max(own, FLUID_BLAST_RESISTANCE)`.
pub const fn block_blast_resistance(block: u16) -> Option<f32> {
    let Some(state) = state_of(block) else {
        return Some(INDESTRUCTIBLE_BLAST_RESISTANCE);
    };
    let id = state.block();
    if matches!(id, BlockId::Air) {
        return None;
    }
    let own = BLOCK_BLAST_RESISTANCE[id.index()];
    let fluid = if matches!(id, BlockId::Water | BlockId::Lava) || state.is_waterlogged() {
        FLUID_BLAST_RESISTANCE
    } else {
        0.0
    };
    Some(if fluid > own { fluid } else { own })
}

/// Returns the ray power consumed on one step through a cell with `resistance`.
pub const fn ray_step_attenuation(resistance: Option<f32>) -> f32 {
    match resistance {
        Some(r) => (r + 0.3) * 0.3,
        None => 0.0,
    }
}

/// Precomputed 16x16x16 outer-shell step vectors in Horizon's exact loop order.
/// Uses `f64::from(0.3f32)` to match vanilla Java's `(double) 0.3F` ray step.
static RAY_STEPS: LazyLock<Vec<[f64; 3]>> = LazyLock::new(|| {
    let mut steps = Vec::with_capacity(EXPLOSION_RAY_COUNT);
    for xx in 0..16 {
        for yy in 0..16 {
            for zz in 0..16 {
                if !(xx == 0 || xx == 15 || yy == 0 || yy == 15 || zz == 0 || zz == 15) {
                    continue;
                }
                let d = [xx, yy, zz].map(|i: i32| f64::from(i as f32 / 15.0 * 2.0 - 1.0));
                let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                steps.push(d.map(|v| v / length * f64::from(0.3f32)));
            }
        }
    }
    steps
});

pub fn explosion_ray_steps() -> &'static [[f64; 3]] {
    &RAY_STEPS
}

/// Computes normalized blast impact `(1 - distance / (2 * radius)) * exposure`,
/// returning `None` outside the blast diameter or on invalid/non-finite inputs.
pub fn explosion_impact(distance: f64, radius: f32, exposure: f32) -> Option<f64> {
    if !distance.is_finite()
        || !radius.is_finite()
        || !exposure.is_finite()
        || radius <= 0.0
        || distance < 0.0
    {
        return None;
    }
    let diameter = f64::from(radius * 2.0);
    if !diameter.is_finite() || diameter <= 0.0 {
        return None;
    }
    let ratio = distance / diameter;
    if ratio > 1.0 {
        return None;
    }
    Some((1.0 - ratio) * f64::from(exposure.clamp(0.0, 1.0)))
}

/// Computes vanilla/Horizon explosion damage from `impact` and `radius`.
/// Zero impact inside blast reach yields `1.0` per vanilla's `+ 1.0` floor.
pub fn explosion_damage(impact: f64, radius: f32) -> f32 {
    if !impact.is_finite() || impact < 0.0 || !radius.is_finite() || radius <= 0.0 {
        return 0.0;
    }
    let diameter = f64::from(radius * 2.0);
    if !diameter.is_finite() || diameter <= 0.0 {
        return 0.0;
    }
    ((impact * impact + impact) / 2.0 * 7.0 * diameter + 1.0) as f32
}

/// Computes knockback velocity impulse from blast `center` toward `target_eye`.
pub fn explosion_knockback(center: [f64; 3], target_eye: [f64; 3], impact: f64) -> [f64; 3] {
    if !impact.is_finite()
        || impact <= 0.0
        || !center.iter().all(|v| v.is_finite())
        || !target_eye.iter().all(|v| v.is_finite())
    {
        return [0.0; 3];
    }
    let d = [
        target_eye[0] - center[0],
        target_eye[1] - center[1],
        target_eye[2] - center[2],
    ];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if !len.is_finite() || len < 1.0e-4 {
        return [0.0; 3];
    }
    [
        d[0] / len * impact,
        d[1] / len * impact,
        d[2] / len * impact,
    ]
}

#[cfg(test)]
#[path = "explosion_rules_tests.rs"]
mod tests;
