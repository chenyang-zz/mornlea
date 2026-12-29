use domain::blocks::{
    BlockId, DoorHinge, HorizontalFacing, SlabType, StairShape, TorchMount, VerticalHalf, block_id,
    state_of,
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

const fn face_matches_dir(face: SupportFace, dir: HorizontalFacing) -> bool {
    match dir {
        HorizontalFacing::North => matches!(face, SupportFace::North),
        HorizontalFacing::South => matches!(face, SupportFace::South),
        HorizontalFacing::East => matches!(face, SupportFace::East),
        HorizontalFacing::West => matches!(face, SupportFace::West),
    }
}

/// Reports whether `block` provides `kind` support on `face`.
pub const fn is_face_sturdy(block: u16, face: SupportFace, kind: SupportType) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    let id = state.block();
    if crate::is_empty_collision_block(block) || matches!(id, BlockId::Cactus) || id.is_leaves() {
        return false;
    }
    if id.is_bed() {
        return matches!(face, SupportFace::Down);
    }
    match id {
        BlockId::Farmland => matches!(face, SupportFace::Down),
        BlockId::Composter => !matches!(face, SupportFace::Up),
        BlockId::Door => match door_slab_face(block) {
            Some(slab) => slab as u8 == face as u8,
            None => false,
        },
        BlockId::OakSlab | BlockId::CobblestoneSlab => match state.slab_type() {
            Some(SlabType::Double) => true,
            Some(SlabType::Bottom) => matches!(face, SupportFace::Down),
            Some(SlabType::Top) => matches!(face, SupportFace::Up),
            None => false,
        },
        BlockId::OakStairs | BlockId::CobblestoneStairs => {
            let half_face = match state.vertical_half() {
                Some(VerticalHalf::Bottom) if matches!(face, SupportFace::Down) => true,
                Some(VerticalHalf::Top) if matches!(face, SupportFace::Up) => true,
                _ => false,
            };
            let side_face = match (state.stair_shape(), state.facing()) {
                (Some(StairShape::Straight), Some(facing)) => face_matches_dir(face, facing),
                (Some(StairShape::InnerLeft), Some(facing)) => {
                    face_matches_dir(face, facing)
                        || face_matches_dir(face, facing.counter_clockwise())
                }
                (Some(StairShape::InnerRight), Some(facing)) => {
                    face_matches_dir(face, facing) || face_matches_dir(face, facing.clockwise())
                }
                _ => false,
            };
            half_face || side_face
        }
        BlockId::OakTrapdoor => {
            if matches!(state.open(), Some(true)) {
                match state.facing() {
                    Some(HorizontalFacing::North) => matches!(face, SupportFace::South),
                    Some(HorizontalFacing::South) => matches!(face, SupportFace::North),
                    Some(HorizontalFacing::West) => matches!(face, SupportFace::East),
                    Some(HorizontalFacing::East) => matches!(face, SupportFace::West),
                    None => false,
                }
            } else {
                match state.vertical_half() {
                    Some(VerticalHalf::Bottom) => matches!(face, SupportFace::Down),
                    Some(VerticalHalf::Top) => matches!(face, SupportFace::Up),
                    None => false,
                }
            }
        }
        BlockId::OakFence | BlockId::CobblestoneWall => {
            matches!(face, SupportFace::Up) && matches!(kind, SupportType::Center)
        }
        BlockId::Chest
        | BlockId::OakFenceGate
        | BlockId::Ladder
        | BlockId::GlassPane
        | BlockId::IronBars
        | BlockId::WhiteCarpet
        | BlockId::Lantern
        | BlockId::Campfire
        | BlockId::Anvil
        | BlockId::ChippedAnvil
        | BlockId::DamagedAnvil
        | BlockId::EnchantingTable
        | BlockId::OakSign
        | BlockId::OakWallSign
        | BlockId::DragonEgg
        | BlockId::PointedDripstone => false,
        _ => true,
    }
}

pub const fn lantern_attachment(block: u16) -> Option<TorchAttachment> {
    let Some(state) = state_of(block) else {
        return None;
    };
    let Some(hanging) = state.hanging() else {
        return None;
    };
    Some(if hanging {
        TorchAttachment {
            support_offset: (0, 1, 0),
            required_support_face: SupportFace::Down,
            support_type: SupportType::Center,
        }
    } else {
        TorchAttachment {
            support_offset: (0, -1, 0),
            required_support_face: SupportFace::Up,
            support_type: SupportType::Center,
        }
    })
}

pub const fn supports_standing_sign(below: u16) -> bool {
    !crate::is_empty_collision_block(below)
}

pub const fn supports_wall_sign(block: u16) -> bool {
    !crate::is_empty_collision_block(block)
}

pub const fn wall_sign_attachment(block: u16) -> Option<TorchAttachment> {
    let Some(state) = state_of(block) else {
        return None;
    };
    if !matches!(state.block(), BlockId::OakWallSign) {
        return None;
    }
    let Some(facing) = state.facing() else {
        return None;
    };
    Some(match facing {
        HorizontalFacing::North => TorchAttachment {
            support_offset: (0, 0, 1),
            required_support_face: SupportFace::North,
            support_type: SupportType::Full,
        },
        HorizontalFacing::South => TorchAttachment {
            support_offset: (0, 0, -1),
            required_support_face: SupportFace::South,
            support_type: SupportType::Full,
        },
        HorizontalFacing::West => TorchAttachment {
            support_offset: (1, 0, 0),
            required_support_face: SupportFace::West,
            support_type: SupportType::Full,
        },
        HorizontalFacing::East => TorchAttachment {
            support_offset: (-1, 0, 0),
            required_support_face: SupportFace::East,
            support_type: SupportType::Full,
        },
    })
}

pub const fn ladder_attachment(block: u16) -> Option<TorchAttachment> {
    let Some(state) = state_of(block) else {
        return None;
    };
    if !matches!(state.block(), BlockId::Ladder) {
        return None;
    }
    let Some(facing) = state.facing() else {
        return None;
    };
    Some(match facing {
        HorizontalFacing::North => TorchAttachment {
            support_offset: (0, 0, 1),
            required_support_face: SupportFace::North,
            support_type: SupportType::Full,
        },
        HorizontalFacing::South => TorchAttachment {
            support_offset: (0, 0, -1),
            required_support_face: SupportFace::South,
            support_type: SupportType::Full,
        },
        HorizontalFacing::West => TorchAttachment {
            support_offset: (1, 0, 0),
            required_support_face: SupportFace::West,
            support_type: SupportType::Full,
        },
        HorizontalFacing::East => TorchAttachment {
            support_offset: (-1, 0, 0),
            required_support_face: SupportFace::East,
            support_type: SupportType::Full,
        },
    })
}

pub const fn supports_carpet(below: u16) -> bool {
    !matches!(block_id(below), Some(BlockId::Air) | None)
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
    let Some(id) = block_id(block) else {
        return None;
    };
    if id.is_log() || id.is_leaves() {
        return Some(SnowSupport::Canopy);
    }
    match id {
        BlockId::Grass
        | BlockId::Dirt
        | BlockId::Stone
        | BlockId::Sand
        | BlockId::Sandstone
        | BlockId::Gravel
        | BlockId::SnowBlock => Some(SnowSupport::Ground),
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

pub const fn supports_ground_flora(below: u16) -> bool {
    matches!(block_id(below), Some(BlockId::Dirt | BlockId::Grass))
}

pub const fn supports_sugar_cane_base(below: u16) -> bool {
    matches!(
        block_id(below),
        Some(BlockId::Dirt | BlockId::Grass | BlockId::Sand)
    )
}

pub const fn supports_cactus_base(below: u16) -> bool {
    matches!(block_id(below), Some(BlockId::Sand | BlockId::Cactus))
}

pub const fn blocks_cactus_neighbor(neighbor: u16) -> bool {
    !crate::is_empty_collision_block(neighbor) || crate::is_lava(neighbor)
}

pub const fn supports_mushroom(below: u16) -> bool {
    is_face_sturdy(below, SupportFace::Up, SupportType::Full)
}

pub const fn farmland_survives_under(above: u16) -> bool {
    crate::is_empty_collision_block(above) && !crate::is_lava(above)
}

pub const fn supports_fire(below: u16, neighbors: [u16; 6]) -> bool {
    if is_face_sturdy(below, SupportFace::Up, SupportType::Full) {
        return true;
    }
    let mut i = 0usize;
    while i < neighbors.len() {
        if crate::fluid_rules::is_lava_flammable(neighbors[i]) {
            return true;
        }
        i += 1;
    }
    false
}

pub const fn grass_survives_under(above: u16) -> bool {
    let Some(state) = state_of(above) else {
        return false;
    };
    if crate::is_water_source(above) {
        return false;
    }
    let id = state.block();
    if id.is_bed() {
        return true;
    }
    match id {
        BlockId::Lava => false,
        BlockId::Fire
        | BlockId::Barrier
        | BlockId::Glass
        | BlockId::Farmland
        | BlockId::Door
        | BlockId::Cactus => true,
        _ => {
            id.is_leaves()
                || crate::is_empty_collision_block(above)
                || crate::arch_shapes::is_non_full_arch_block(above)
        }
    }
}

pub const fn is_core_random_tick_block(block: u16) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    let id = state.block();
    if id.is_sapling() {
        return true;
    }
    if id.is_leaves() {
        return matches!(state.leaf_distance(), Some(7))
            && matches!(state.persistent(), Some(false));
    }
    matches!(
        id,
        BlockId::Grass
            | BlockId::Farmland
            | BlockId::Wheat
            | BlockId::Potato
            | BlockId::Carrot
            | BlockId::SugarCane
            | BlockId::Cactus
            | BlockId::Lava
    )
}

#[cfg(test)]
#[path = "block_support_tests.rs"]
mod tests;
