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
pub enum RawWater {
    None,
    Source,
    Flowing(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaterState {
    Empty,
    Source,
    Flowing { amount: u8 },
    Falling,
}

impl WaterState {
    pub const fn amount(self) -> u8 {
        match self {
            Self::Empty => 0,
            Self::Source | Self::Falling => 8,
            Self::Flowing { amount } => amount,
        }
    }

    pub const fn is_source(self) -> bool {
        matches!(self, Self::Source)
    }

    pub const fn is_falling(self) -> bool {
        matches!(self, Self::Falling)
    }

    pub const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidBlockInfo {
    pub can_hold_water: bool,
    pub can_waterlog: bool,
    pub solid_support: bool,
    pub raw_water: RawWater,
    pub occludes_faces: u8,
}

impl FluidBlockInfo {
    pub const SEALED: Self = Self {
        can_hold_water: false,
        can_waterlog: false,
        solid_support: true,
        raw_water: RawWater::None,
        occludes_faces: OCCLUDES_ALL,
    };

    pub const fn occludes_face(self, dir: FluidDirection) -> bool {
        (self.occludes_faces & dir.bit()) != 0
    }

    pub const fn can_accept_water(self, state: WaterState) -> bool {
        if state.is_source() {
            self.can_hold_water || self.can_waterlog
        } else {
            self.can_hold_water
        }
    }

    pub const fn is_water(self) -> bool {
        !matches!(self.raw_water, RawWater::None)
    }

    pub const fn is_source(self) -> bool {
        matches!(self.raw_water, RawWater::Source)
    }

    pub const fn is_spread_target(self) -> bool {
        self.can_hold_water && matches!(self.raw_water, RawWater::None)
    }

    pub const fn is_source_spread_target(self) -> bool {
        (self.can_hold_water || self.can_waterlog) && matches!(self.raw_water, RawWater::None)
    }

    pub const fn supports_infinite_water(self) -> bool {
        self.solid_support || self.is_source()
    }
}

pub trait FluidWorld {
    fn block_info(&mut self, pos: [i32; 3]) -> FluidBlockInfo;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidTargetWrite {
    pub pos: [i32; 3],
    pub state: WaterState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidStepOutput {
    pub self_write: Option<WaterState>,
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
                state: WaterState::Empty,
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
