//! Pure source-compatible harvest dice. Callers own world validation and atomic
//! output settlement; scalar dimensions here are hash input, not admission.

use domain::BlockPos;
use domain::blocks::WoodSpecies;
use domain::items::{ITEM_APPLE, ITEM_STICK};
use storage::ItemStack;

const LEAF_SAPLING_SALT: u64 = 0x5341_504c_494e_4753;
const LEAF_STICK_SALT: u64 = 0x4c45_4146_5354_4943;
const LEAF_APPLE_SALT: u64 = 0x4c45_4146_4150_504c;
const LEAF_STICK_ODDS: u64 = 50;

/// Per-species leaf loot drop odds (1-in-N) shared by natural decay and non-shears mining.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeafLootSpec {
    pub sapling_odds: u64,
    pub stick_odds: u64,
    pub apple_odds: Option<u64>,
}

/// Vanilla/Horizon leaf drop table keyed by wood species.
pub const fn leaf_loot_spec(species: WoodSpecies) -> LeafLootSpec {
    match species {
        WoodSpecies::Oak => LeafLootSpec {
            sapling_odds: 20,
            stick_odds: LEAF_STICK_ODDS,
            apple_odds: Some(200),
        },
        WoodSpecies::Birch | WoodSpecies::Spruce | WoodSpecies::Acacia => LeafLootSpec {
            sapling_odds: 20,
            stick_odds: LEAF_STICK_ODDS,
            apple_odds: None,
        },
        WoodSpecies::Jungle => LeafLootSpec {
            sapling_odds: 40,
            stick_odds: LEAF_STICK_ODDS,
            apple_odds: None,
        },
    }
}

fn mix(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

fn position_hash(mut value: u64, dimension: u32, pos: BlockPos) -> u64 {
    for component in [dimension, pos.x() as u32, pos.y() as u32, pos.z() as u32] {
        value = mix(value ^ u64::from(component));
    }
    value
}

fn crop_hash(seed: i64, salt: u64, tick: u64, dimension: u32, pos: BlockPos) -> u64 {
    position_hash(mix(mix(seed as u64 ^ salt) ^ tick), dimension, pos)
}

/// Completion-tick wheat and seed counts, in the source's output order.
pub fn wheat(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> (u8, u8) {
    let hash = crop_hash(seed, 0x5eed_feed_face_face, tick, dimension, pos);
    ((hash % 3) as u8 + 1, (mix(hash) % 3) as u8 + 1)
}

/// Human mature-potato yield; flooding and trampling retain their own policy.
pub fn potato(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> u8 {
    (crop_hash(seed, 0x70a7_0a51_5eed_face, tick, dimension, pos) % 4) as u8 + 1
}

/// Human mature-carrot yield from its independent source stream.
pub fn carrot(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> u8 {
    (crop_hash(seed, 0xca77_0770_1ace_5eed, tick, dimension, pos) % 4) as u8 + 1
}

/// The optional second potato stack uses an independent completion-tick roll.
pub fn poison_potato(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> bool {
    crop_hash(seed, 0xdead_beef_cafe_1234, tick, dimension, pos).is_multiple_of(50)
}

/// Position-stable seed decision: a capacity retry cannot reroll by tick.
pub fn short_grass(seed: i64, dimension: u32, pos: BlockPos) -> bool {
    position_hash(mix(seed as u64 ^ 0x4752_4153_5353_4544), dimension, pos) & 7 == 0
}

/// Position-stable sapling drop roll for leaf decay and non-shears mining.
pub fn leaf_sapling(species: WoodSpecies, seed: i64, dimension: u32, pos: BlockPos) -> bool {
    let spec = leaf_loot_spec(species);
    position_hash(mix(seed as u64 ^ LEAF_SAPLING_SALT), dimension, pos)
        .is_multiple_of(spec.sapling_odds)
}

/// Position-stable stick drop count (`0`, `1`, or `2`) for leaf decay and non-shears mining.
pub fn leaf_sticks(seed: i64, dimension: u32, pos: BlockPos) -> u8 {
    let hash = position_hash(mix(seed as u64 ^ LEAF_STICK_SALT), dimension, pos);
    if !hash.is_multiple_of(LEAF_STICK_ODDS) {
        return 0;
    }
    (mix(hash) & 1) as u8 + 1
}

/// Position-stable apple drop roll for oak leaf decay and non-shears mining.
pub fn leaf_apple(species: WoodSpecies, seed: i64, dimension: u32, pos: BlockPos) -> bool {
    let Some(odds) = leaf_loot_spec(species).apple_odds else {
        return false;
    };
    position_hash(mix(seed as u64 ^ LEAF_APPLE_SALT), dimension, pos).is_multiple_of(odds)
}

/// Position-stable leaf drops (`0..=3` stacks in canonical order: sapling, sticks, apple).
pub fn leaf_drops(
    species: WoodSpecies,
    seed: i64,
    dimension: u32,
    pos: BlockPos,
) -> Vec<ItemStack> {
    let mut stacks = Vec::new();
    if leaf_sapling(species, seed, dimension, pos) {
        stacks.push(ItemStack {
            item: species.sapling_item(),
            count: 1,
            durability: 0,
        });
    }
    let sticks = leaf_sticks(seed, dimension, pos);
    if sticks > 0 {
        stacks.push(ItemStack {
            item: ITEM_STICK,
            count: sticks,
            durability: 0,
        });
    }
    if leaf_apple(species, seed, dimension, pos) {
        stacks.push(ItemStack {
            item: ITEM_APPLE,
            count: 1,
            durability: 0,
        });
    }
    stacks
}

/// Completion-tick flint roll for gravel mining (10% chance, matching Horizon/vanilla).
pub fn gravel_flint(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> bool {
    crop_hash(seed, 0x4752_4156_454c_464c, tick, dimension, pos).is_multiple_of(10)
}

/// Completion-tick raw copper drop count (`2..=5`, matching Horizon/vanilla).
pub fn copper_ore(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> u8 {
    (crop_hash(seed, 0x434f_5050_4552_4f52, tick, dimension, pos) % 4) as u8 + 2
}

/// Completion-tick redstone dust drop count (`4..=5`, matching Horizon/vanilla).
pub fn redstone_ore(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> u8 {
    (crop_hash(seed, 0x5245_4453_544f_4e45, tick, dimension, pos) % 2) as u8 + 4
}

/// Completion-tick lapis lazuli drop count (`4..=9`, matching Horizon/vanilla).
pub fn lapis_ore(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> u8 {
    (crop_hash(seed, 0x4c41_5049_534c_415a, tick, dimension, pos) % 6) as u8 + 4
}

/// Completion-tick melon slice drop count (`3..=7`, matching Horizon/vanilla).
pub fn melon_slices(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> u8 {
    (crop_hash(seed, 0x4d45_4c4f_4e53_4c49, tick, dimension, pos) % 5) as u8 + 3
}

/// Completion-tick glowstone dust drop count (`2..=4`, matching Horizon/vanilla).
pub fn glowstone_dust(seed: i64, tick: u64, dimension: u32, pos: BlockPos) -> u8 {
    (crop_hash(seed, 0x474c_4f57_5354_4f4e, tick, dimension, pos) % 3) as u8 + 2
}

/// Deterministic composter layer roll; level 0 always adds a layer per vanilla/Horizon.
pub fn composter_fill(
    seed: i64,
    tick: u64,
    dimension: u32,
    pos: BlockPos,
    level: u8,
    chance_percent: u8,
) -> bool {
    if level == 0 {
        return true;
    }
    let hash = crop_hash(
        seed,
        0x434f_4d50_4f53_5445 ^ u64::from(level),
        tick,
        dimension,
        pos,
    );
    (hash % 100) < u64::from(chance_percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_loot_spec_matches_vanilla_species_odds() {
        assert_eq!(
            leaf_loot_spec(WoodSpecies::Oak),
            LeafLootSpec {
                sapling_odds: 20,
                stick_odds: 50,
                apple_odds: Some(200),
            }
        );
        for species in [WoodSpecies::Birch, WoodSpecies::Spruce, WoodSpecies::Acacia] {
            assert_eq!(
                leaf_loot_spec(species),
                LeafLootSpec {
                    sapling_odds: 20,
                    stick_odds: 50,
                    apple_odds: None,
                }
            );
        }
        assert_eq!(
            leaf_loot_spec(WoodSpecies::Jungle),
            LeafLootSpec {
                sapling_odds: 40,
                stick_odds: 50,
                apple_odds: None,
            }
        );
    }

    #[test]
    fn leaf_drops_are_position_stable_bounded_and_canonically_ordered() {
        let mut stick_ones = 0usize;
        let mut stick_twos = 0usize;
        let mut oak_apples = 0usize;
        let mut multi_stack_found = false;

        for x in 0..4000i32 {
            let pos = BlockPos::new(x, 68, x * 3);
            let sticks = leaf_sticks(7, 0, pos);
            assert!(sticks <= 2);
            match sticks {
                1 => stick_ones += 1,
                2 => stick_twos += 1,
                _ => {}
            }
            if leaf_apple(WoodSpecies::Oak, 7, 0, pos) {
                oak_apples += 1;
            }
            for non_oak in [
                WoodSpecies::Birch,
                WoodSpecies::Spruce,
                WoodSpecies::Jungle,
                WoodSpecies::Acacia,
            ] {
                assert!(!leaf_apple(non_oak, 7, 0, pos));
            }
            let drops = leaf_drops(WoodSpecies::Oak, 7, 0, pos);
            assert_eq!(drops, leaf_drops(WoodSpecies::Oak, 7, 0, pos));
            if drops.len() >= 2 {
                multi_stack_found = true;
                let rank = |item: u16| match item {
                    id if id == WoodSpecies::Oak.sapling_item() => 0u8,
                    ITEM_STICK => 1,
                    ITEM_APPLE => 2,
                    other => panic!("unexpected leaf drop item {other}"),
                };
                for pair in drops.windows(2) {
                    assert!(rank(pair[0].item) < rank(pair[1].item));
                }
            }
        }

        assert!(stick_ones > 0 && stick_twos > 0);
        assert!(oak_apples > 0);
        assert!(multi_stack_found);
    }
}
