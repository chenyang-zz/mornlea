use crate::blocks::BlockId;
use crate::identity::DomainError;
use crate::sections::{MAX_Y, MIN_Y};

/// World dimension (`0` overworld, `1` depths).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Dimension(u8);

impl Dimension {
    pub const OVERWORLD: Self = Self(0);
    pub const DEPTHS: Self = Self(1);

    pub fn new(id: u8) -> Result<Self, DomainError> {
        match id {
            0 | 1 => Ok(Self(id)),
            _ => Err(DomainError::InvalidDimension),
        }
    }

    pub fn get(self) -> u8 {
        self.0
    }

    /// Static rules shared by gameplay and presentation for this dimension.
    pub const fn facts(self) -> &'static DimensionFacts {
        if self.0 == 0 {
            &OVERWORLD_FACTS
        } else {
            &DEPTHS_FACTS
        }
    }
}

/// Vertical gameplay range: inclusive floor, exclusive storage top, and
/// exclusive gameplay cap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DimensionHeight {
    min_y: i32,
    max_y: i32,
    logical_cap_y: i32,
}

impl DimensionHeight {
    pub const fn min_y(self) -> i32 {
        self.min_y
    }

    pub const fn max_y(self) -> i32 {
        self.max_y
    }

    pub const fn logical_cap_y(self) -> i32 {
        self.logical_cap_y
    }

    /// Whether `y` is inside the physical storage column.
    pub const fn contains(self, y: i32) -> bool {
        y >= self.min_y && y < self.max_y
    }

    /// Whether `y` is inside the playable height below the logical cap.
    pub const fn contains_logical(self, y: i32) -> bool {
        y >= self.min_y && y < self.logical_cap_y
    }
}

/// Ambient sky light a dimension provides.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SkyLight {
    has_skylight: bool,
    light_level: u8,
}

impl SkyLight {
    pub const fn has_skylight(self) -> bool {
        self.has_skylight
    }

    pub const fn light_level(self) -> u8 {
        self.light_level
    }
}

/// Sky rendering family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Skybox {
    None,
    Overworld,
}

/// Fog rendering family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FogType {
    Atmospheric,
    Enclosed,
}

/// Condition under which a bed rule permits an interaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BedRuleTest {
    Always,
    WhenDark,
    Never,
}

impl BedRuleTest {
    /// Evaluates the rule for whether the effective display phase is dark.
    pub const fn allows(self, dark_outside: bool) -> bool {
        match self {
            Self::Always => true,
            Self::WhenDark => dark_outside,
            Self::Never => false,
        }
    }
}

/// Bed permissions and destructive use policy for a dimension.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BedRule {
    can_sleep: BedRuleTest,
    can_set_spawn: BedRuleTest,
    destroy_on_use: bool,
}

impl BedRule {
    pub const fn can_sleep(self) -> BedRuleTest {
        self.can_sleep
    }

    pub const fn can_set_spawn(self) -> BedRuleTest {
        self.can_set_spawn
    }

    pub const fn destroy_on_use(self) -> bool {
        self.destroy_on_use
    }
}

/// Complete static rule table for one dimension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DimensionFacts {
    height: DimensionHeight,
    skylight: SkyLight,
    skybox: Skybox,
    fog_type: FogType,
    allows_precipitation: bool,
    fast_lava: bool,
    coordinate_scale: f64,
    bed_rule: BedRule,
    infiniburn: &'static [BlockId],
}

impl DimensionFacts {
    pub const fn height(self) -> DimensionHeight {
        self.height
    }

    pub const fn skylight(self) -> SkyLight {
        self.skylight
    }

    pub const fn skybox(self) -> Skybox {
        self.skybox
    }

    pub const fn fog_type(self) -> FogType {
        self.fog_type
    }

    pub const fn allows_precipitation(self) -> bool {
        self.allows_precipitation
    }

    pub const fn fast_lava(self) -> bool {
        self.fast_lava
    }

    pub const fn coordinate_scale(self) -> f64 {
        self.coordinate_scale
    }

    pub const fn bed_rule(self) -> BedRule {
        self.bed_rule
    }

    pub const fn infiniburn_blocks(&self) -> &'static [BlockId] {
        self.infiniburn
    }

    pub const fn is_infiniburn(&self, block: BlockId) -> bool {
        let mut i = 0;
        while i < self.infiniburn.len() {
            if self.infiniburn[i] as u8 == block as u8 {
                return true;
            }
            i += 1;
        }
        false
    }
}

static OVERWORLD_FACTS: DimensionFacts = DimensionFacts {
    height: DimensionHeight {
        min_y: MIN_Y,
        max_y: MAX_Y,
        logical_cap_y: MAX_Y,
    },
    skylight: SkyLight {
        has_skylight: true,
        light_level: 15,
    },
    skybox: Skybox::Overworld,
    fog_type: FogType::Atmospheric,
    allows_precipitation: true,
    fast_lava: false,
    coordinate_scale: 1.0,
    bed_rule: BedRule {
        can_sleep: BedRuleTest::WhenDark,
        can_set_spawn: BedRuleTest::Always,
        destroy_on_use: false,
    },
    infiniburn: &[BlockId::Netherrack],
};

static DEPTHS_FACTS: DimensionFacts = DimensionFacts {
    height: DimensionHeight {
        min_y: MIN_Y,
        max_y: MAX_Y,
        logical_cap_y: 127,
    },
    skylight: SkyLight {
        has_skylight: false,
        light_level: 4,
    },
    skybox: Skybox::None,
    fog_type: FogType::Enclosed,
    allows_precipitation: false,
    fast_lava: true,
    coordinate_scale: 8.0,
    bed_rule: BedRule {
        can_sleep: BedRuleTest::Never,
        can_set_spawn: BedRuleTest::Never,
        destroy_on_use: true,
    },
    infiniburn: &[BlockId::Netherrack],
};
