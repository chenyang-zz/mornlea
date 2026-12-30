//! Pure source-compatible harvest dice. Callers own world validation and atomic
//! output settlement; scalar dimensions here are hash input, not admission.

use domain::BlockPos;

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

/// Position-stable extra sapling for human leaf mining; companions do not roll.
pub fn leaf_sapling(seed: i64, dimension: u32, pos: BlockPos) -> bool {
    position_hash(mix(seed as u64 ^ 0x5341_504c_494e_4753), dimension, pos) & 7 == 0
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
