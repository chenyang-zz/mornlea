use domain::blocks::{
    BlockId, BlockState, DripstoneThickness, HorizontalFacing, VerticalDirection, block_id,
    state_of,
};

use crate::block_support::{SupportFace, SupportType, is_face_sturdy};
use crate::ray_shapes::is_water;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GravityKind {
    Plain,
    ConcretePowder { solid: BlockId },
    Anvil { wear_next: Option<BlockId> },
    DragonEgg,
    PointedDripstone,
}

pub const fn gravity_kind(block: u16) -> Option<GravityKind> {
    let Some(id) = block_id(block) else {
        return None;
    };
    match id {
        BlockId::Sand | BlockId::RedSand | BlockId::Gravel => Some(GravityKind::Plain),
        BlockId::WhiteConcretePowder => Some(GravityKind::ConcretePowder {
            solid: BlockId::WhiteConcrete,
        }),
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            Some(GravityKind::Anvil {
                wear_next: id.anvil_wear_next(),
            })
        }
        BlockId::DragonEgg => Some(GravityKind::DragonEgg),
        BlockId::PointedDripstone => Some(GravityKind::PointedDripstone),
        _ => None,
    }
}

pub const fn is_gravity_block(block: u16) -> bool {
    matches!(
        gravity_kind(block),
        Some(
            GravityKind::Plain
                | GravityKind::ConcretePowder { .. }
                | GravityKind::Anvil { .. }
                | GravityKind::DragonEgg
        )
    )
}

pub const fn gravity_fall_delay(block: u16) -> Option<u64> {
    match gravity_kind(block) {
        Some(GravityKind::DragonEgg) => Some(5),
        Some(
            GravityKind::Plain | GravityKind::ConcretePowder { .. } | GravityKind::Anvil { .. },
        ) => Some(2),
        Some(GravityKind::PointedDripstone) | None => None,
    }
}

pub const fn is_free_for_falling(block: u16) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    match state.block() {
        BlockId::Air
        | BlockId::Fire
        | BlockId::SoulFire
        | BlockId::Water
        | BlockId::Lava
        | BlockId::ShortGrass
        | BlockId::Fern
        | BlockId::TallGrass
        | BlockId::LargeFern => true,
        BlockId::SnowLayer => matches!(state.snow_layers(), Some(1)),
        _ => false,
    }
}

pub const fn can_falling_replace(block: u16) -> bool {
    is_free_for_falling(block)
}

pub const fn falling_hurt_per_distance(block: u16) -> Option<f32> {
    match gravity_kind(block) {
        Some(GravityKind::Anvil { .. }) => Some(2.0),
        _ => None,
    }
}

pub const fn concrete_solid_block(block: u16) -> Option<u16> {
    let Some(id) = block_id(block) else {
        return None;
    };
    match id.concrete_solid_pair() {
        Some(solid) => Some(solid.default_state_id()),
        None => None,
    }
}

pub const fn is_water_solidifier(block: u16, face_toward_powder: SupportFace) -> bool {
    is_water(block) && !is_face_sturdy(block, face_toward_powder, SupportType::Full)
}

pub const fn wear_anvil_state(block: u16) -> Option<u16> {
    let Some(state) = state_of(block) else {
        return None;
    };
    let (Some(next), Some(facing)) = (state.block().anvil_wear_next(), state.facing()) else {
        return None;
    };
    match BlockState::anvil(next, facing) {
        Some(worn) => Some(worn.id()),
        None => None,
    }
}

const fn is_dripstone_with(block: u16, direction: VerticalDirection) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    if !matches!(state.block(), BlockId::PointedDripstone) {
        return false;
    }
    match state.vertical_direction() {
        Some(dir) => dir as u8 == direction as u8,
        None => false,
    }
}

pub const fn pointed_dripstone_can_survive(
    direction: VerticalDirection,
    behind_block: u16,
) -> bool {
    let tip_face = match direction {
        VerticalDirection::Up => SupportFace::Up,
        VerticalDirection::Down => SupportFace::Down,
    };
    is_face_sturdy(behind_block, tip_face, SupportType::Full)
        || is_dripstone_with(behind_block, direction)
}

pub const fn pointed_dripstone_thickness(
    direction: VerticalDirection,
    front_block: u16,
    behind_block: u16,
    merge_allowed: bool,
) -> DripstoneThickness {
    let base = direction.opposite();
    if is_dripstone_with(front_block, base) {
        let front_is_merged = match state_of(front_block) {
            Some(state) => matches!(
                state.dripstone_thickness(),
                Some(DripstoneThickness::TipMerge)
            ),
            None => false,
        };
        if !merge_allowed && !front_is_merged {
            DripstoneThickness::Tip
        } else {
            DripstoneThickness::TipMerge
        }
    } else if !is_dripstone_with(front_block, direction) {
        DripstoneThickness::Tip
    } else {
        let front_is_tip = match state_of(front_block) {
            Some(state) => matches!(
                state.dripstone_thickness(),
                Some(DripstoneThickness::Tip | DripstoneThickness::TipMerge)
            ),
            None => false,
        };
        if front_is_tip {
            DripstoneThickness::Frustum
        } else if !is_dripstone_with(behind_block, direction) {
            DripstoneThickness::Base
        } else {
            DripstoneThickness::Middle
        }
    }
}

pub const fn anvil_placement_facing(player_facing: HorizontalFacing) -> HorizontalFacing {
    player_facing.clockwise()
}

#[cfg(test)]
#[path = "gravity_rules_tests.rs"]
mod tests;
