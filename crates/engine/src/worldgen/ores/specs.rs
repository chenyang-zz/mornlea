use super::super::{Materials, ore_hash};
use crate::native::contracts::world::OverworldUnderground;

pub(in crate::worldgen) const DEEPSLATE_FULL_MAX_Y: i32 = 0;
pub(in crate::worldgen) const DEEPSLATE_TRANSITION_MAX_Y: i32 = 8;
const DEEPSLATE_SALT: u64 = 0x4445_4550_534C_4154;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::worldgen) enum OreKind {
    None = 0,
    Coal = 1,
    Iron = 2,
    Copper = 3,
    Gold = 4,
    Redstone = 5,
    Lapis = 6,
    Diamond = 7,
}

#[derive(Clone, Copy)]
pub(super) enum HeightDist {
    Uniform { min: i32, max: i32 },
    Triangle { min: i32, max: i32 },
}

#[derive(Clone, Copy)]
pub(super) enum CountRule {
    Fixed(u32),
    Rarity(u32),
}

#[derive(Clone, Copy)]
pub(super) struct OreSpec {
    pub kind: OreKind,
    pub height: HeightDist,
    pub count: CountRule,
    pub size: u8,
    pub discard_chance: f32,
    pub salt: u64,
    pub discard_salt: u64,
}

// Overworld ore layers matching Horizon/vanilla 1.20.2-1.21 distributions.
pub(super) const OVERWORLD_ORE_SPECS: [OreSpec; 16] = [
    OreSpec {
        kind: OreKind::Coal,
        height: HeightDist::Uniform { min: 136, max: 319 },
        count: CountRule::Fixed(30),
        size: 17,
        discard_chance: 0.0,
        salt: 0x4F52_4501_C0A1_0001,
        discard_salt: 0xD15C_0001_C0A1_0001,
    },
    OreSpec {
        kind: OreKind::Coal,
        height: HeightDist::Triangle { min: 0, max: 192 },
        count: CountRule::Fixed(20),
        size: 17,
        discard_chance: 0.5,
        salt: 0x4F52_4502_C0A1_0002,
        discard_salt: 0xD15C_0002_C0A1_0002,
    },
    OreSpec {
        kind: OreKind::Iron,
        height: HeightDist::Triangle { min: 80, max: 384 },
        count: CountRule::Fixed(90),
        size: 9,
        discard_chance: 0.0,
        salt: 0x4F52_4503_1F01_0003,
        discard_salt: 0xD15C_0003_1F01_0003,
    },
    OreSpec {
        kind: OreKind::Iron,
        height: HeightDist::Triangle { min: -24, max: 56 },
        count: CountRule::Fixed(10),
        size: 9,
        discard_chance: 0.0,
        salt: 0x4F52_4504_1F02_0004,
        discard_salt: 0xD15C_0004_1F02_0004,
    },
    OreSpec {
        kind: OreKind::Iron,
        height: HeightDist::Uniform { min: -64, max: 72 },
        count: CountRule::Fixed(10),
        size: 4,
        discard_chance: 0.0,
        salt: 0x4F52_4505_1F03_0005,
        discard_salt: 0xD15C_0005_1F03_0005,
    },
    OreSpec {
        kind: OreKind::Copper,
        height: HeightDist::Triangle { min: -16, max: 112 },
        count: CountRule::Fixed(16),
        size: 10,
        discard_chance: 0.0,
        salt: 0x4F52_4506_C0FF_0006,
        discard_salt: 0xD15C_0006_C0FF_0006,
    },
    OreSpec {
        kind: OreKind::Gold,
        height: HeightDist::Triangle { min: -64, max: 32 },
        count: CountRule::Fixed(4),
        size: 9,
        discard_chance: 0.5,
        salt: 0x4F52_4507_601D_0007,
        discard_salt: 0xD15C_0007_601D_0007,
    },
    OreSpec {
        kind: OreKind::Gold,
        height: HeightDist::Uniform { min: -64, max: -48 },
        count: CountRule::Rarity(2),
        size: 9,
        discard_chance: 0.5,
        salt: 0x4F52_4508_601D_0008,
        discard_salt: 0xD15C_0008_601D_0008,
    },
    OreSpec {
        kind: OreKind::Redstone,
        height: HeightDist::Uniform { min: -64, max: 15 },
        count: CountRule::Fixed(4),
        size: 8,
        discard_chance: 0.0,
        salt: 0x4F52_4509_FED5_0009,
        discard_salt: 0xD15C_0009_FED5_0009,
    },
    OreSpec {
        kind: OreKind::Redstone,
        height: HeightDist::Triangle { min: -96, max: -32 },
        count: CountRule::Fixed(8),
        size: 8,
        discard_chance: 0.0,
        salt: 0x4F52_450A_FED5_000A,
        discard_salt: 0xD15C_000A_FED5_000A,
    },
    OreSpec {
        kind: OreKind::Lapis,
        height: HeightDist::Triangle { min: -32, max: 32 },
        count: CountRule::Fixed(2),
        size: 7,
        discard_chance: 0.0,
        salt: 0x4F52_450B_1A91_000B,
        discard_salt: 0xD15C_000B_1A91_000B,
    },
    OreSpec {
        kind: OreKind::Lapis,
        height: HeightDist::Uniform { min: -64, max: 64 },
        count: CountRule::Fixed(4),
        size: 7,
        discard_chance: 1.0,
        salt: 0x4F52_450C_1A91_000C,
        discard_salt: 0xD15C_000C_1A91_000C,
    },
    OreSpec {
        kind: OreKind::Diamond,
        height: HeightDist::Triangle { min: -144, max: 16 },
        count: CountRule::Fixed(7),
        size: 4,
        discard_chance: 0.5,
        salt: 0x4F52_450D_D1A0_000D,
        discard_salt: 0xD15C_000D_D1A0_000D,
    },
    OreSpec {
        kind: OreKind::Diamond,
        height: HeightDist::Uniform { min: -64, max: -4 },
        count: CountRule::Fixed(2),
        size: 8,
        discard_chance: 0.5,
        salt: 0x4F52_450E_D1A0_000E,
        discard_salt: 0xD15C_000E_D1A0_000E,
    },
    OreSpec {
        kind: OreKind::Diamond,
        height: HeightDist::Triangle { min: -144, max: 16 },
        count: CountRule::Rarity(9),
        size: 12,
        discard_chance: 0.7,
        salt: 0x4F52_450F_D1A0_000F,
        discard_salt: 0xD15C_000F_D1A0_000F,
    },
    OreSpec {
        kind: OreKind::Diamond,
        height: HeightDist::Triangle { min: -144, max: 16 },
        count: CountRule::Fixed(4),
        size: 8,
        discard_chance: 1.0,
        salt: 0x4F52_4510_D1A0_0010,
        discard_salt: 0xD15C_0010_D1A0_0010,
    },
];

/// Selects stone or deepslate using Horizon's `vertical_gradient` rule (`y <= 0` full deepslate,
/// linear ramp over `y = 1..=7`, `y >= 8` full stone).
#[inline]
pub(in crate::worldgen) fn overworld_rock_at(
    seed: i64,
    x: i32,
    y: i32,
    z: i32,
    stone: u16,
    deepslate: u16,
) -> u16 {
    if y <= DEEPSLATE_FULL_MAX_Y {
        return deepslate;
    }
    if y >= DEEPSLATE_TRANSITION_MAX_Y {
        return stone;
    }
    let threshold = (DEEPSLATE_TRANSITION_MAX_Y - y) as u64;
    if (ore_hash(seed, x, y, z, DEEPSLATE_SALT) & 7) < threshold {
        deepslate
    } else {
        stone
    }
}

#[inline]
pub(in crate::worldgen) fn resolve_ore_block(
    kind: OreKind,
    is_deepslate: bool,
    m: &Materials,
    u: OverworldUnderground,
) -> Option<u16> {
    Some(match (kind, is_deepslate) {
        (OreKind::None, _) => return None,
        (OreKind::Coal, false) => m.coal_ore,
        (OreKind::Coal, true) => u.deepslate_coal_ore,
        (OreKind::Iron, false) => m.iron_ore,
        (OreKind::Iron, true) => u.deepslate_iron_ore,
        (OreKind::Copper, false) => u.copper_ore,
        (OreKind::Copper, true) => u.deepslate_copper_ore,
        (OreKind::Gold, false) => u.gold_ore,
        (OreKind::Gold, true) => u.deepslate_gold_ore,
        (OreKind::Redstone, false) => u.redstone_ore,
        (OreKind::Redstone, true) => u.deepslate_redstone_ore,
        (OreKind::Lapis, false) => u.lapis_ore,
        (OreKind::Lapis, true) => u.deepslate_lapis_ore,
        (OreKind::Diamond, false) => u.diamond_ore,
        (OreKind::Diamond, true) => u.deepslate_diamond_ore,
    })
}

#[inline]
pub(super) fn kind_from_byte(raw: u8) -> OreKind {
    match raw {
        1 => OreKind::Coal,
        2 => OreKind::Iron,
        3 => OreKind::Copper,
        4 => OreKind::Gold,
        5 => OreKind::Redstone,
        6 => OreKind::Lapis,
        7 => OreKind::Diamond,
        _ => OreKind::None,
    }
}

#[derive(Clone, Copy)]
pub(super) struct OreRng {
    state: u64,
}

impl OreRng {
    #[inline]
    pub(super) fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    #[inline]
    pub(super) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    pub(super) fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    #[inline]
    pub(super) fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    #[inline]
    pub(super) fn next_int_bound(&mut self, bound: i32) -> i32 {
        debug_assert!(bound > 0);
        (self.next_u64() % (bound as u64)) as i32
    }
}

#[inline]
pub(super) fn sample_height(dist: HeightDist, rng: &mut OreRng) -> i32 {
    match dist {
        HeightDist::Uniform { min, max } => min + rng.next_int_bound(max - min + 1),
        HeightDist::Triangle { min, max } => {
            let range = max - min;
            let slope = range / 2;
            let middle = range - slope;
            min + rng.next_int_bound(middle + 1) + rng.next_int_bound(slope + 1)
        }
    }
}
