use domain::blocks::{
    AIR, BlockId, BlockState, HorizontalFacing, SlabType, VerticalHalf, WATER_SOURCE, block_id,
    state_of,
};
use domain::{BlockPos, Dimension, RejectReason};
use engine::native::contracts::raycast::RayFace;

use super::placement::{PlacementResolveFailure, placement_write};
use super::support::{placement_overlaps_body, require_single_cell_support};
use super::{BlockObservation, BlockWrite, RuleReject};
use crate::core::state::AuthorityReadView;

pub(super) fn is_arch_block(block: u16) -> bool {
    block_id(block).is_some_and(BlockId::is_arch_block)
}

fn sample_horizontal(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    dir: HorizontalFacing,
) -> u16 {
    let (dx, dz) = dir.offset();
    let (Some(x), Some(z)) = (pos.x().checked_add(dx), pos.z().checked_add(dz)) else {
        return AIR;
    };
    view.block(dimension, BlockPos::new(x, pos.y(), z))
        .unwrap_or(AIR)
}

fn horizontal_ray_dir(face: RayFace) -> Option<HorizontalFacing> {
    match face {
        RayFace::PosZ => Some(HorizontalFacing::South),
        RayFace::NegX => Some(HorizontalFacing::West),
        RayFace::NegZ => Some(HorizontalFacing::North),
        RayFace::PosX => Some(HorizontalFacing::East),
        RayFace::PosY | RayFace::NegY => None,
    }
}

fn slab_merge_on_hit(
    slab_block: BlockId,
    hit_obs: BlockObservation,
    hit_face: RayFace,
    hit_location: [f64; 3],
) -> bool {
    let Some(state) = state_of(hit_obs.block) else {
        return false;
    };
    if state.block() != slab_block {
        return false;
    }
    let rel_y = hit_location[1] - f64::from(hit_obs.pos.y());
    match state.slab_type() {
        Some(SlabType::Bottom) => {
            hit_face == RayFace::PosY || (horizontal_ray_dir(hit_face).is_some() && rel_y > 0.5)
        }
        Some(SlabType::Top) => {
            hit_face == RayFace::NegY || (horizontal_ray_dir(hit_face).is_some() && rel_y < 0.5)
        }
        Some(SlabType::Double) | None => false,
    }
}

fn is_single_slab_of(block: u16, slab_block: BlockId) -> bool {
    state_of(block).is_some_and(|st| {
        st.block() == slab_block && matches!(st.slab_type(), Some(SlabType::Bottom | SlabType::Top))
    })
}

fn placed_half(target: BlockPos, hit_face: RayFace, hit_location: [f64; 3]) -> VerticalHalf {
    let rel_y = hit_location[1] - f64::from(target.y());
    match hit_face {
        RayFace::NegY => VerticalHalf::Top,
        RayFace::PosY => VerticalHalf::Bottom,
        _ => {
            if rel_y > 0.5 {
                VerticalHalf::Top
            } else {
                VerticalHalf::Bottom
            }
        }
    }
}

pub(super) struct ArchPlaceCtx<'a> {
    pub(super) view: &'a AuthorityReadView<'a>,
    pub(super) dimension: Dimension,
    pub(super) hit_face: RayFace,
    pub(super) hit_location: [f64; 3],
    pub(super) target: BlockPos,
    pub(super) target_obs: BlockObservation,
    pub(super) facing: HorizontalFacing,
    pub(super) body_pos: [f32; 3],
    pub(super) body_height: f32,
}

pub(super) fn try_merge_hit_slab(
    hit_obs: BlockObservation,
    hit_face: RayFace,
    hit_location: [f64; 3],
    form: u16,
    body_pos: [f32; 3],
    body_height: f32,
) -> Result<Option<Vec<BlockWrite>>, PlacementResolveFailure> {
    use PlacementResolveFailure::Refused;
    let Some(id) = block_id(form) else {
        return Ok(None);
    };
    if !id.is_slab() {
        return Ok(None);
    }
    if !slab_merge_on_hit(id, hit_obs, hit_face, hit_location) {
        return Ok(None);
    }
    let double_id = BlockState::slab(id, SlabType::Double)
        .expect("slab block id")
        .id();
    if placement_overlaps_body(double_id, hit_obs.pos, body_pos, body_height) {
        return Err(Refused(RejectReason::Occupied));
    }
    Ok(Some(vec![placement_write(hit_obs, double_id)?]))
}

pub(crate) fn recompute_arch_state(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    block: u16,
) -> Option<u16> {
    let state = state_of(block)?;
    let id = state.block();
    let waterlogged = state.is_waterlogged();
    let next = match id {
        BlockId::OakStairs | BlockId::CobblestoneStairs => {
            let facing = state.facing()?;
            let half = state.vertical_half()?;
            let shape = world::compute_stair_shape(facing, half, |dir| {
                sample_horizontal(view, dim, pos, dir)
            });
            BlockState::stairs(id, facing, half, shape)?
                .with_waterlogged(waterlogged)?
                .id()
        }
        BlockId::OakFence => {
            let mask =
                world::compute_fence_connections(|dir| sample_horizontal(view, dim, pos, dir));
            BlockState::fence(mask).with_waterlogged(waterlogged)?.id()
        }
        BlockId::OakFenceGate => {
            let facing = state.facing()?;
            let open = state.open()?;
            let in_wall = world::compute_fence_gate_in_wall(facing, |dir| {
                sample_horizontal(view, dim, pos, dir)
            });
            BlockState::fence_gate(facing, open, in_wall).id()
        }
        BlockId::CobblestoneWall => {
            let above = pos
                .y()
                .checked_add(1)
                .filter(|y| (-64..320).contains(y))
                .and_then(|y| view.block(dim, BlockPos::new(pos.x(), y, pos.z())))
                .unwrap_or(AIR);
            let (up, [n, e, s, w]) =
                world::compute_wall_state(|dir| sample_horizontal(view, dim, pos, dir), above);
            BlockState::wall(up, n, e, s, w)
                .with_waterlogged(waterlogged)?
                .id()
        }
        BlockId::GlassPane => {
            let mask =
                world::compute_pane_connections(|dir| sample_horizontal(view, dim, pos, dir));
            BlockState::glass_pane(mask)
                .with_waterlogged(waterlogged)?
                .id()
        }
        BlockId::IronBars => {
            let mask =
                world::compute_pane_connections(|dir| sample_horizontal(view, dim, pos, dir));
            BlockState::iron_bars(mask)
                .with_waterlogged(waterlogged)?
                .id()
        }
        _ => return None,
    };
    (next != block).then_some(next)
}

pub(super) fn try_merge_target_slab(
    ctx: &ArchPlaceCtx<'_>,
    form: u16,
) -> Result<Option<Vec<BlockWrite>>, PlacementResolveFailure> {
    use PlacementResolveFailure::Refused;
    let Some(id) = block_id(form) else {
        return Ok(None);
    };
    if !id.is_slab() || !is_single_slab_of(ctx.target_obs.block, id) {
        return Ok(None);
    }
    let double_id = BlockState::slab(id, SlabType::Double)
        .expect("slab block id")
        .id();
    if placement_overlaps_body(double_id, ctx.target, ctx.body_pos, ctx.body_height) {
        return Err(Refused(RejectReason::Occupied));
    }
    Ok(Some(vec![placement_write(ctx.target_obs, double_id)?]))
}

fn ladder_supports(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    target: BlockPos,
    facing: HorizontalFacing,
) -> Result<bool, RuleReject> {
    let ladder_id = BlockState::ladder(facing).id();
    let Some(att) = world::ladder_attachment(ladder_id) else {
        return Ok(false);
    };
    let (dx, dy, dz) = att.support_offset;
    let (Some(x), Some(y), Some(z)) = (
        target.x().checked_add(dx),
        target.y().checked_add(dy),
        target.z().checked_add(dz),
    ) else {
        return Ok(false);
    };
    if !(-64..320).contains(&y) {
        return Ok(false);
    }
    let block = view
        .observation(dimension, BlockPos::new(x, y, z))
        .map(|o| o.block)
        .ok_or(RuleReject::Wire(RejectReason::ChunkNotReady))?;
    Ok(world::is_face_sturdy(
        block,
        att.required_support_face,
        att.support_type,
    ))
}

fn resolve_ladder_facing(ctx: &ArchPlaceCtx<'_>) -> Result<Option<HorizontalFacing>, RuleReject> {
    if let Some(dir) = horizontal_ray_dir(ctx.hit_face)
        && ladder_supports(ctx.view, ctx.dimension, ctx.target, dir)?
    {
        return Ok(Some(dir));
    }
    for candidate in [
        ctx.facing.opposite(),
        ctx.facing.clockwise(),
        ctx.facing.counter_clockwise(),
        ctx.facing,
    ] {
        if ladder_supports(ctx.view, ctx.dimension, ctx.target, candidate)? {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

pub(super) fn resolve_arch_single_cell(
    ctx: &ArchPlaceCtx<'_>,
    form: u16,
) -> Result<Vec<BlockWrite>, PlacementResolveFailure> {
    use PlacementResolveFailure::Refused;
    let id = block_id(form).expect("arch block id");
    let placed = match id {
        BlockId::OakStairs | BlockId::CobblestoneStairs => {
            let half = placed_half(ctx.target, ctx.hit_face, ctx.hit_location);
            let shape = world::compute_stair_shape(ctx.facing, half, |dir| {
                sample_horizontal(ctx.view, ctx.dimension, ctx.target, dir)
            });
            BlockState::stairs(id, ctx.facing, half, shape)
                .expect("stair state")
                .id()
        }
        BlockId::OakSlab | BlockId::CobblestoneSlab => {
            let half = placed_half(ctx.target, ctx.hit_face, ctx.hit_location);
            let slab_type = match half {
                VerticalHalf::Bottom => SlabType::Bottom,
                VerticalHalf::Top => SlabType::Top,
            };
            BlockState::slab(id, slab_type).expect("slab state").id()
        }
        BlockId::OakFence => {
            let mask = world::compute_fence_connections(|dir| {
                sample_horizontal(ctx.view, ctx.dimension, ctx.target, dir)
            });
            BlockState::fence(mask).id()
        }
        BlockId::OakFenceGate => {
            let in_wall = world::compute_fence_gate_in_wall(ctx.facing, |dir| {
                sample_horizontal(ctx.view, ctx.dimension, ctx.target, dir)
            });
            BlockState::fence_gate(ctx.facing, false, in_wall).id()
        }
        BlockId::OakTrapdoor => {
            let (facing, half) = match horizontal_ray_dir(ctx.hit_face) {
                Some(dir) => (
                    dir,
                    if ctx.hit_location[1] - f64::from(ctx.target.y()) > 0.5 {
                        VerticalHalf::Top
                    } else {
                        VerticalHalf::Bottom
                    },
                ),
                None => (
                    ctx.facing.opposite(),
                    if ctx.hit_face == RayFace::PosY {
                        VerticalHalf::Bottom
                    } else {
                        VerticalHalf::Top
                    },
                ),
            };
            BlockState::trapdoor(facing, half, false).id()
        }
        BlockId::Ladder => {
            let facing = resolve_ladder_facing(ctx)
                .map_err(PlacementResolveFailure::from_preflight)?
                .ok_or(Refused(RejectReason::InvalidBlock))?;
            BlockState::ladder(facing).id()
        }
        BlockId::CobblestoneWall => {
            let above = ctx
                .target
                .y()
                .checked_add(1)
                .filter(|y| (-64..320).contains(y))
                .and_then(|y| {
                    ctx.view.block(
                        ctx.dimension,
                        BlockPos::new(ctx.target.x(), y, ctx.target.z()),
                    )
                })
                .unwrap_or(AIR);
            let (up, [n, e, s, w]) = world::compute_wall_state(
                |dir| sample_horizontal(ctx.view, ctx.dimension, ctx.target, dir),
                above,
            );
            BlockState::wall(up, n, e, s, w).id()
        }
        BlockId::GlassPane => {
            let mask = world::compute_pane_connections(|dir| {
                sample_horizontal(ctx.view, ctx.dimension, ctx.target, dir)
            });
            BlockState::glass_pane(mask).id()
        }
        BlockId::IronBars => {
            let mask = world::compute_pane_connections(|dir| {
                sample_horizontal(ctx.view, ctx.dimension, ctx.target, dir)
            });
            BlockState::iron_bars(mask).id()
        }
        BlockId::WhiteCarpet => {
            require_single_cell_support(ctx.view, ctx.dimension, ctx.target, form)
                .map_err(PlacementResolveFailure::from_preflight)?;
            form
        }
        _ => form,
    };
    let placed = if ctx.target_obs.block == WATER_SOURCE {
        state_of(placed)
            .and_then(|st| st.with_waterlogged(true))
            .map_or(placed, BlockState::id)
    } else {
        placed
    };
    if placement_overlaps_body(placed, ctx.target, ctx.body_pos, ctx.body_height) {
        return Err(Refused(RejectReason::Occupied));
    }
    Ok(vec![placement_write(ctx.target_obs, placed)?])
}
