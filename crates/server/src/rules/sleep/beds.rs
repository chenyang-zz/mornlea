use domain::blocks::{BedPart, state_of};

use super::*;

pub(super) fn cast_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<BlockObservation>, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput {
        field: "interaction",
    };
    cast_target_ray(view, dimension, origin, direction, reach)
        .map(|hit| hit.map(|hit| hit.observed))
        .map_err(|_| REFUSAL)
}
pub(super) fn is_bed(block: u16) -> bool {
    state_of(block).is_some_and(|state| state.block().is_bed())
}
pub(crate) fn is_bed_foot(block: u16) -> bool {
    state_of(block)
        .is_some_and(|state| state.block().is_bed() && state.bed_part() == Some(BedPart::Foot))
}
pub(crate) fn bed_dir(block: u16) -> Option<u8> {
    let state = state_of(block)?;
    if !state.block().is_bed() {
        return None;
    }
    state.facing().map(|facing| facing as u8)
}
pub(crate) fn bed_head_neighbor(foot: BlockPos, dir: u8) -> Option<BlockPos> {
    let (dx, dz) = match dir {
        0 => (0, 1),
        1 => (-1, 0),
        2 => (0, -1),
        _ => (1, 0),
    };
    Some(BlockPos::new(
        foot.x().checked_add(dx)?,
        foot.y(),
        foot.z().checked_add(dz)?,
    ))
}
pub(super) fn bed_half_positions(target: BlockPos, block: u16) -> Option<(BlockPos, BlockPos)> {
    let dir = bed_dir(block)?;
    if is_bed_foot(block) {
        return Some((target, bed_head_neighbor(target, dir)?));
    }
    let (dx, dz) = match dir {
        0 => (0, -1),
        1 => (1, 0),
        2 => (0, 1),
        _ => (-1, 0),
    };
    let foot = BlockPos::new(
        target.x().checked_add(dx)?,
        target.y(),
        target.z().checked_add(dz)?,
    );
    Some((foot, target))
}

pub(super) fn is_bed_occupied_by_other(
    ctx: &TickContext<'_>,
    record: &SleepState,
    session: SessionKey,
    dimension: Dimension,
    foot: BlockPos,
) -> bool {
    let sleeping = ctx.sleeping();
    record.beds.iter().any(|&(other, other_dim, other_foot)| {
        other != session
            && other_dim == dimension
            && other_foot == foot
            && sleeping.contains(&other)
    })
}
