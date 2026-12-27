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
    (BED_FOOT_SOUTH..=BED_HEAD_EAST).contains(&block)
}
pub(crate) fn is_bed_foot(block: u16) -> bool {
    (BED_FOOT_SOUTH..=BED_FOOT_EAST).contains(&block)
}
pub(crate) fn bed_dir(block: u16) -> Option<u8> {
    match block {
        BED_FOOT_SOUTH | BED_HEAD_SOUTH => Some(0),
        x if x == BED_FOOT_SOUTH + 1 || x == BED_HEAD_SOUTH + 1 => Some(1),
        x if x == BED_FOOT_SOUTH + 2 || x == BED_HEAD_SOUTH + 2 => Some(2),
        x if x == BED_FOOT_EAST || x == BED_HEAD_EAST => Some(3),
        _ => None,
    }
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

/// Returns true when another currently sleeping session occupies the same bed foot cell.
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
