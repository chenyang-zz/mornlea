//! Typed block property enums and generic property keys/values.

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    pub const fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            "z" => Some(Self::Z),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum HorizontalFacing {
    South = 0,
    West = 1,
    North = 2,
    East = 3,
}

impl HorizontalFacing {
    pub const ALL: [Self; 4] = [Self::South, Self::West, Self::North, Self::East];

    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::South),
            1 => Some(Self::West),
            2 => Some(Self::North),
            3 => Some(Self::East),
            _ => None,
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::South => Self::North,
            Self::West => Self::East,
            Self::North => Self::South,
            Self::East => Self::West,
        }
    }

    pub const fn clockwise(self) -> Self {
        match self {
            Self::North => Self::East,
            Self::East => Self::South,
            Self::South => Self::West,
            Self::West => Self::North,
        }
    }

    pub const fn counter_clockwise(self) -> Self {
        match self {
            Self::North => Self::West,
            Self::West => Self::South,
            Self::South => Self::East,
            Self::East => Self::North,
        }
    }

    pub const fn offset(self) -> (i32, i32) {
        match self {
            Self::South => (0, 1),
            Self::West => (-1, 0),
            Self::North => (0, -1),
            Self::East => (1, 0),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::South => "south",
            Self::West => "west",
            Self::North => "north",
            Self::East => "east",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "south" => Some(Self::South),
            "west" => Some(Self::West),
            "north" => Some(Self::North),
            "east" => Some(Self::East),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum ChestType {
    Single,
    Left,
    Right,
}

impl ChestType {
    pub const ALL: [Self; 3] = [Self::Single, Self::Left, Self::Right];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Single => Self::Single,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "single" => Some(Self::Single),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum DoorHalf {
    Lower,
    Upper,
}

impl DoorHalf {
    pub const ALL: [Self; 2] = [Self::Lower, Self::Upper];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Lower => Self::Upper,
            Self::Upper => Self::Lower,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Lower => "lower",
            Self::Upper => "upper",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "lower" => Some(Self::Lower),
            "upper" => Some(Self::Upper),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum PlantHalf {
    Lower,
    Upper,
}

impl PlantHalf {
    pub const ALL: [Self; 2] = [Self::Lower, Self::Upper];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Lower => Self::Upper,
            Self::Upper => Self::Lower,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Lower => "lower",
            Self::Upper => "upper",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "lower" => Some(Self::Lower),
            "upper" => Some(Self::Upper),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum DoorHinge {
    Left,
    Right,
}

impl DoorHinge {
    pub const ALL: [Self; 2] = [Self::Left, Self::Right];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum TorchMount {
    Standing,
    WallPosX,
    WallNegX,
    WallPosZ,
    WallNegZ,
}

impl TorchMount {
    pub const ALL: [Self; 5] = [
        Self::Standing,
        Self::WallPosX,
        Self::WallNegX,
        Self::WallPosZ,
        Self::WallNegZ,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Standing => "standing",
            Self::WallPosX => "wall_pos_x",
            Self::WallNegX => "wall_neg_x",
            Self::WallPosZ => "wall_pos_z",
            Self::WallNegZ => "wall_neg_z",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "standing" => Some(Self::Standing),
            "wall_pos_x" => Some(Self::WallPosX),
            "wall_neg_x" => Some(Self::WallNegX),
            "wall_pos_z" => Some(Self::WallPosZ),
            "wall_neg_z" => Some(Self::WallNegZ),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum BedPart {
    Foot,
    Head,
}

impl BedPart {
    pub const ALL: [Self; 2] = [Self::Foot, Self::Head];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Foot => Self::Head,
            Self::Head => Self::Foot,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Foot => "foot",
            Self::Head => "head",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "foot" => Some(Self::Foot),
            "head" => Some(Self::Head),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum VerticalDirection {
    Up = 0,
    Down = 1,
}

impl VerticalDirection {
    pub const ALL: [Self; 2] = [Self::Up, Self::Down];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum DripstoneThickness {
    Tip = 0,
    TipMerge = 1,
    Frustum = 2,
    Middle = 3,
    Base = 4,
}

impl DripstoneThickness {
    pub const ALL: [Self; 5] = [
        Self::Tip,
        Self::TipMerge,
        Self::Frustum,
        Self::Middle,
        Self::Base,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Tip => "tip",
            Self::TipMerge => "tip_merge",
            Self::Frustum => "frustum",
            Self::Middle => "middle",
            Self::Base => "base",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "tip" => Some(Self::Tip),
            "tip_merge" => Some(Self::TipMerge),
            "frustum" => Some(Self::Frustum),
            "middle" => Some(Self::Middle),
            "base" => Some(Self::Base),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum PropertyKey {
    Axis,
    Facing,
    Lit,
    ChestType,
    Distance,
    Persistent,
    Half,
    Hinge,
    Open,
    Level,
    Moisture,
    Age,
    Mount,
    Part,
    Layers,
    VerticalHalf,
    StairShape,
    SlabType,
    North,
    East,
    South,
    West,
    InWall,
    Up,
    Waterlogged,
    Hanging,
    SignalFire,
    Rotation,
    VerticalDirection,
    Thickness,
}

impl PropertyKey {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Axis => "axis",
            Self::Facing => "facing",
            Self::Lit => "lit",
            Self::ChestType => "type",
            Self::Distance => "distance",
            Self::Persistent => "persistent",
            Self::Half => "half",
            Self::Hinge => "hinge",
            Self::Open => "open",
            Self::Level => "level",
            Self::Moisture => "moisture",
            Self::Age => "age",
            Self::Mount => "mount",
            Self::Part => "part",
            Self::Layers => "layers",
            Self::VerticalHalf => "vertical_half",
            Self::StairShape => "shape",
            Self::SlabType => "slab_type",
            Self::North => "north",
            Self::East => "east",
            Self::South => "south",
            Self::West => "west",
            Self::InWall => "in_wall",
            Self::Up => "up",
            Self::Waterlogged => "waterlogged",
            Self::Hanging => "hanging",
            Self::SignalFire => "signal_fire",
            Self::Rotation => "rotation",
            Self::VerticalDirection => "vertical_direction",
            Self::Thickness => "thickness",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum PropertyValue {
    Axis(Axis),
    Facing(HorizontalFacing),
    Facing6(super::survival::Facing6),
    Bool(bool),
    ChestType(ChestType),
    U8(u8),
    DoorHalf(DoorHalf),
    PlantHalf(PlantHalf),
    DoorHinge(DoorHinge),
    TorchMount(TorchMount),
    BedPart(BedPart),
    VerticalHalf(super::arch::VerticalHalf),
    StairShape(super::arch::StairShape),
    SlabType(super::arch::SlabType),
    WallSide(super::arch::WallSide),
    VerticalDirection(VerticalDirection),
    DripstoneThickness(DripstoneThickness),
}
