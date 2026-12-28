//! Single-source-of-truth architectural block geometry, collision, outline, and
//! neighbor connection rules adapted from Horizon `level/shapes.rs` and `climbing.rs`.

mod cache;
mod connect;
mod geometry;

use domain::blocks::{BlockId, SlabType, state_of};
use engine::native::contracts::collision::{Aabb, CellBoxes, CollisionBox};
use engine::native::contracts::mesh::SubBox;
use engine::native::contracts::raycast::{RayBox, RayShape};

pub use connect::{
    compute_fence_connections, compute_fence_gate_in_wall, compute_pane_connections,
    compute_stair_shape, compute_wall_state,
};

/// Reports whether `block` is one of the ten non-full architectural component families
/// (excluding double slabs, which behave as full opaque cubes).
pub const fn is_non_full_arch_block(block: u16) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    match state.block() {
        BlockId::OakStairs
        | BlockId::CobblestoneStairs
        | BlockId::OakFence
        | BlockId::OakFenceGate
        | BlockId::OakTrapdoor
        | BlockId::Ladder
        | BlockId::CobblestoneWall
        | BlockId::GlassPane
        | BlockId::IronBars
        | BlockId::WhiteCarpet => true,
        BlockId::OakSlab | BlockId::CobblestoneSlab => {
            !matches!(state.slab_type(), Some(SlabType::Double))
        }
        _ => false,
    }
}

/// Returns the authoritative multi-box collision shape for `block`.
/// Returns `None` for non-architectural blocks so callers can fall back cleanly.
pub fn arch_collision_boxes(block: u16) -> Option<CellBoxes<'static>> {
    if !is_non_full_arch_block(block) {
        return None;
    }
    let boxes: &'static [Aabb] = cache::collision_boxes(block);
    if boxes.is_empty() {
        Some(CellBoxes::Empty)
    } else if boxes.len() == 1 {
        let b = boxes[0];
        Some(CellBoxes::One(CollisionBox::new(
            b.minimum.map(f64::from),
            b.maximum.map(f64::from),
        )))
    } else {
        Some(CellBoxes::Slice(boxes))
    }
}

/// Returns the authoritative outline/selection ray shape for non-full architectural blocks.
pub fn arch_outline_shape(block: u16) -> Option<RayShape> {
    if !is_non_full_arch_block(block) {
        return None;
    }
    let boxes: &'static [RayBox] = cache::outline_boxes(block);
    Some(match boxes.len() {
        0 => RayShape::Empty,
        1 => RayShape::Box(boxes[0]),
        _ => RayShape::Boxes(boxes),
    })
}

/// Returns the authoritative collider ray shape for non-full architectural blocks.
pub fn arch_collider_ray_shape(block: u16) -> Option<RayShape> {
    if !is_non_full_arch_block(block) {
        return None;
    }
    let boxes: &'static [RayBox] = cache::collider_ray_boxes(block);
    Some(match boxes.len() {
        0 => RayShape::Empty,
        1 => RayShape::Box(boxes[0]),
        _ => RayShape::Boxes(boxes),
    })
}

/// Returns the sub-block mesh boxes (1/16 voxel units) for `block`.
/// Double slabs and standard blocks return an empty slice.
pub fn block_mesh_sub_boxes(block: u16) -> &'static [SubBox] {
    if !is_non_full_arch_block(block) {
        return &[];
    }
    cache::mesh_boxes(block)
}

/// Reports whether a cell containing `block` above `below` is climbable
/// (ladders, or open trapdoors whose facing matches a ladder directly below).
pub const fn is_climbable_at(block: u16, below: u16) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    match state.block() {
        BlockId::Ladder => true,
        BlockId::OakTrapdoor => {
            if !matches!(state.open(), Some(true)) {
                return false;
            }
            let Some(below_state) = state_of(below) else {
                return false;
            };
            matches!(below_state.block(), BlockId::Ladder)
                && matches!(
                    (state.facing(), below_state.facing()),
                    (Some(t), Some(l)) if t as u8 == l as u8
                )
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
