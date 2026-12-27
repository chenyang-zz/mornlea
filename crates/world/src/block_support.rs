use domain::blocks::{
    BlockId, DOOR_UPPER, DoorHalf, DoorHinge, HorizontalFacing, TorchMount, block_id, state_of,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupportFace {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl SupportFace {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    pub const fn offset(self) -> (i32, i32, i32) {
        match self {
            Self::Down => (0, -1, 0),
            Self::Up => (0, 1, 0),
            Self::North => (0, 0, -1),
            Self::South => (0, 0, 1),
            Self::West => (-1, 0, 0),
            Self::East => (1, 0, 0),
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupportType {
    Full,
    Center,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnowSupport {
    Ground,
    Canopy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TorchAttachment {
    pub support_offset: (i32, i32, i32),
    pub required_support_face: SupportFace,
    pub support_type: SupportType,
}

pub const fn door_slab_face(block: u16) -> Option<SupportFace> {
    let Some(state) = state_of(block) else {
        return None;
    };
    if !matches!(state.block(), BlockId::Door) {
        return None;
    }
    let (Some(facing), Some(hinge), Some(open)) =
        (state.facing(), state.door_hinge(), state.open())
    else {
        return None;
    };
    let dir = if !open {
        facing
    } else {
        match hinge {
            DoorHinge::Left => facing.counter_clockwise(),
            DoorHinge::Right => facing.clockwise(),
        }
    };
    Some(match dir {
        HorizontalFacing::South => SupportFace::South,
        HorizontalFacing::West => SupportFace::West,
        HorizontalFacing::North => SupportFace::North,
        HorizontalFacing::East => SupportFace::East,
    })
}

pub const fn door_lower_slab_face(block: u16) -> Option<SupportFace> {
    let Some(state) = state_of(block) else {
        return None;
    };
    if matches!(state.door_half(), Some(DoorHalf::Lower)) {
        door_slab_face(block)
    } else {
        None
    }
}

/// Resolves the temporary legacy `DOOR_UPPER` bridge from the lower door state.
/// All other door states carry their own properties and never invoke `below`.
pub(crate) fn resolve_door_block(block: u16, below: impl FnOnce() -> Option<u16>) -> u16 {
    if block == DOOR_UPPER
        && let Some(lower) = below()
        && state_of(lower).is_some_and(|s| {
            s.block() == BlockId::Door && matches!(s.door_half(), Some(DoorHalf::Lower))
        })
    {
        return lower;
    }
    block
}

/// Reports whether `block` provides `kind` support on `face`.
/// `below` is queried lazily only for legacy `DOOR_UPPER`.
pub fn is_face_sturdy(
    block: u16,
    below: impl FnOnce() -> Option<u16>,
    face: SupportFace,
    kind: SupportType,
) -> bool {
    let _ = kind;
    let Some(state) = state_of(block) else {
        return false;
    };
    match state.block() {
        BlockId::Air
        | BlockId::Leaves
        | BlockId::Water
        | BlockId::Wheat
        | BlockId::Potato
        | BlockId::Carrot
        | BlockId::Torch
        | BlockId::ShortGrass
        | BlockId::SnowLayer
        | BlockId::Sapling => false,
        BlockId::Farmland | BlockId::Bed => matches!(face, SupportFace::Down),
        BlockId::Door => door_slab_face(resolve_door_block(block, below)) == Some(face),
        _ => true,
    }
}

pub const fn torch_attachment(block: u16) -> Option<TorchAttachment> {
    let Some(state) = state_of(block) else {
        return None;
    };
    let Some(mount) = state.torch_mount() else {
        return None;
    };
    Some(match mount {
        TorchMount::Standing => TorchAttachment {
            support_offset: (0, -1, 0),
            required_support_face: SupportFace::Up,
            support_type: SupportType::Center,
        },
        TorchMount::WallPosX => TorchAttachment {
            support_offset: (-1, 0, 0),
            required_support_face: SupportFace::East,
            support_type: SupportType::Full,
        },
        TorchMount::WallNegX => TorchAttachment {
            support_offset: (1, 0, 0),
            required_support_face: SupportFace::West,
            support_type: SupportType::Full,
        },
        TorchMount::WallPosZ => TorchAttachment {
            support_offset: (0, 0, -1),
            required_support_face: SupportFace::South,
            support_type: SupportType::Full,
        },
        TorchMount::WallNegZ => TorchAttachment {
            support_offset: (0, 0, 1),
            required_support_face: SupportFace::North,
            support_type: SupportType::Full,
        },
    })
}

pub const fn snow_support(block: u16) -> Option<SnowSupport> {
    match block_id(block) {
        Some(
            BlockId::Grass
            | BlockId::Dirt
            | BlockId::Stone
            | BlockId::Sand
            | BlockId::Gravel
            | BlockId::SnowBlock,
        ) => Some(SnowSupport::Ground),
        Some(BlockId::OakLog | BlockId::Leaves) => Some(SnowSupport::Canopy),
        _ => None,
    }
}

pub const fn is_snow_ground_block(block: u16) -> bool {
    matches!(snow_support(block), Some(SnowSupport::Ground))
}

pub const fn is_snow_canopy_block(block: u16) -> bool {
    matches!(snow_support(block), Some(SnowSupport::Canopy))
}

pub const fn supports_crop(below: u16) -> bool {
    matches!(block_id(below), Some(BlockId::Farmland))
}

pub const fn supports_sapling(below: u16) -> bool {
    matches!(block_id(below), Some(BlockId::Dirt | BlockId::Grass))
}

pub const fn supports_short_grass(below: u16) -> bool {
    matches!(block_id(below), Some(BlockId::Grass))
}

pub const fn farmland_survives_under(above: u16) -> bool {
    matches!(
        block_id(above),
        Some(
            BlockId::Air
                | BlockId::Water
                | BlockId::Wheat
                | BlockId::Potato
                | BlockId::Carrot
                | BlockId::Torch
                | BlockId::ShortGrass
                | BlockId::SnowLayer
                | BlockId::Sapling
        )
    )
}

pub const fn grass_survives_under(above: u16) -> bool {
    let Some(state) = state_of(above) else {
        return false;
    };
    match state.block() {
        BlockId::Air
        | BlockId::Barrier
        | BlockId::Leaves
        | BlockId::Glass
        | BlockId::Farmland
        | BlockId::Wheat
        | BlockId::Potato
        | BlockId::Carrot
        | BlockId::Door
        | BlockId::Torch
        | BlockId::Bed
        | BlockId::ShortGrass
        | BlockId::SnowLayer
        | BlockId::Sapling => true,
        BlockId::Water => !matches!(state.water_level(), Some(0)),
        _ => false,
    }
}

pub const fn is_core_random_tick_block(block: u16) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    match state.block() {
        BlockId::Grass
        | BlockId::Farmland
        | BlockId::Wheat
        | BlockId::Potato
        | BlockId::Carrot
        | BlockId::Sapling => true,
        BlockId::Leaves => {
            matches!(state.leaf_distance(), Some(7)) && matches!(state.persistent(), Some(false))
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "block_support_tests.rs"]
mod tests;
