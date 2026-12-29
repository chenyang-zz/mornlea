pub const OCCLUDES_NONE: u8 = 0;
pub const OCCLUDES_ALL: u8 = 0b0011_1111;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FluidDirection {
    Down = 0,
    Up = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

impl FluidDirection {
    pub const HORIZONTAL: [Self; 4] = [Self::North, Self::South, Self::West, Self::East];

    pub const fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    pub const fn offset(self) -> [i32; 3] {
        match self {
            Self::Down => [0, -1, 0],
            Self::Up => [0, 1, 0],
            Self::North => [0, 0, -1],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::East => [1, 0, 0],
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FluidKind {
    Water = 0,
    Lava = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidConfig {
    pub drop_off: i32,
    pub slope_find_distance: i32,
    pub converts_to_source: bool,
}

impl FluidConfig {
    pub const WATER: Self = Self {
        drop_off: 1,
        slope_find_distance: 4,
        converts_to_source: true,
    };

    pub const LAVA_OVERWORLD: Self = Self {
        drop_off: 2,
        slope_find_distance: 2,
        converts_to_source: false,
    };

    pub const LAVA_FAST: Self = Self {
        drop_off: 1,
        slope_find_distance: 4,
        converts_to_source: false,
    };

    pub const fn for_fluid(kind: FluidKind, fast_lava: bool) -> Self {
        match kind {
            FluidKind::Water => Self::WATER,
            FluidKind::Lava if fast_lava => Self::LAVA_FAST,
            FluidKind::Lava => Self::LAVA_OVERWORLD,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawFluid {
    None,
    Source(FluidKind),
    Flowing { kind: FluidKind, amount: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluidState {
    Empty,
    Source(FluidKind),
    Flowing { kind: FluidKind, amount: u8 },
    Falling(FluidKind),
}

impl FluidState {
    pub const fn kind(self) -> Option<FluidKind> {
        match self {
            Self::Empty => None,
            Self::Source(kind) | Self::Flowing { kind, .. } | Self::Falling(kind) => Some(kind),
        }
    }

    pub const fn amount(self) -> u8 {
        match self {
            Self::Empty => 0,
            Self::Source(_) | Self::Falling(_) => 8,
            Self::Flowing { amount, .. } => amount,
        }
    }

    pub const fn is_source(self) -> bool {
        matches!(self, Self::Source(_))
    }

    pub const fn is_falling(self) -> bool {
        matches!(self, Self::Falling(_))
    }

    pub const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidBlockInfo {
    pub can_hold_fluid: bool,
    pub can_waterlog: bool,
    pub waterlogged_container: bool,
    pub solid_support: bool,
    pub raw_fluid: RawFluid,
    pub occludes_faces: u8,
    pub lava_catalyst: bool,
}

impl FluidBlockInfo {
    pub const SEALED: Self = Self {
        can_hold_fluid: false,
        can_waterlog: false,
        waterlogged_container: false,
        solid_support: true,
        raw_fluid: RawFluid::None,
        occludes_faces: OCCLUDES_ALL,
        lava_catalyst: false,
    };

    pub const fn occludes_face(self, dir: FluidDirection) -> bool {
        (self.occludes_faces & dir.bit()) != 0
    }

    pub const fn can_accept_fluid(self, state: FluidState) -> bool {
        match state {
            FluidState::Source(FluidKind::Water) => self.can_hold_fluid || self.can_waterlog,
            _ => self.can_hold_fluid,
        }
    }

    pub const fn fluid_kind(self) -> Option<FluidKind> {
        match self.raw_fluid {
            RawFluid::None => None,
            RawFluid::Source(kind) | RawFluid::Flowing { kind, .. } => Some(kind),
        }
    }

    pub const fn is_fluid(self) -> bool {
        !matches!(self.raw_fluid, RawFluid::None)
    }
    pub const fn is_water(self) -> bool {
        matches!(
            self.raw_fluid,
            RawFluid::Source(FluidKind::Water)
                | RawFluid::Flowing {
                    kind: FluidKind::Water,
                    ..
                }
        )
    }

    pub const fn is_lava(self) -> bool {
        matches!(
            self.raw_fluid,
            RawFluid::Source(FluidKind::Lava)
                | RawFluid::Flowing {
                    kind: FluidKind::Lava,
                    ..
                }
        )
    }

    pub const fn is_source(self) -> bool {
        matches!(self.raw_fluid, RawFluid::Source(_))
    }

    pub const fn is_source_of(self, kind: FluidKind) -> bool {
        match self.raw_fluid {
            RawFluid::Source(found) => found as u8 == kind as u8,
            _ => false,
        }
    }

    pub const fn is_fluid_of(self, kind: FluidKind) -> bool {
        match self.fluid_kind() {
            Some(found) => found as u8 == kind as u8,
            None => false,
        }
    }

    pub const fn is_spread_target(self) -> bool {
        self.can_hold_fluid && matches!(self.raw_fluid, RawFluid::None)
    }

    pub const fn is_source_spread_target(self, kind: FluidKind) -> bool {
        let can_hold = match kind {
            FluidKind::Water => self.can_hold_fluid || self.can_waterlog,
            FluidKind::Lava => self.can_hold_fluid,
        };
        can_hold && matches!(self.raw_fluid, RawFluid::None)
    }

    pub const fn supports_infinite_fluid(self, kind: FluidKind) -> bool {
        self.solid_support || self.is_source_of(kind)
    }
}

pub trait FluidWorld {
    fn block_info(&mut self, pos: [i32; 3]) -> FluidBlockInfo;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluidTargetAction {
    SetFluid(FluidState),
    SolidifyStone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidTargetWrite {
    pub pos: [i32; 3],
    pub action: FluidTargetAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidStepOutput {
    pub self_write: Option<FluidState>,
    pub requeue_self: bool,
    pub(crate) spread_writes: [FluidTargetWrite; 5],
    pub(crate) spread_len: u8,
}

impl Default for FluidStepOutput {
    fn default() -> Self {
        Self {
            self_write: None,
            requeue_self: false,
            spread_writes: [FluidTargetWrite {
                pos: [0; 3],
                action: FluidTargetAction::SetFluid(FluidState::Empty),
            }; 5],
            spread_len: 0,
        }
    }
}

impl FluidStepOutput {
    pub fn spread_writes(&self) -> &[FluidTargetWrite] {
        &self.spread_writes[..usize::from(self.spread_len)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RescanRange {
    pub x0: u8,
    pub x1: u8,
    pub z0: u8,
    pub z1: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RescanSectionOutcome {
    pub spent: u32,
    pub emitted: usize,
}

pub trait FluidRescanWorld {
    fn section_uniform(&self, section: usize) -> Option<FluidBlockInfo>;
    fn section_has_fluid(&self, section: usize) -> Option<bool>;
    fn neighbor_section_uniform(&self, dx: i32, dz: i32, section: usize) -> Option<FluidBlockInfo>;
    fn cell_info(&self, lx: i32, y: i32, lz: i32) -> FluidBlockInfo;
    fn world_pos(&self, lx: i32, y: i32, lz: i32) -> [i32; 3];
}
