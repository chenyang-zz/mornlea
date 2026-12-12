use super::*;

/// Walks the numerical ray kernel batch by batch and returns the full
/// observation of the first target cell, the same walk the accepted
/// placement geometry performs: an unobserved cell refuses because the
/// authority cannot certify geometry it has not observed, cells the shared
/// `target_block` classifier passes over continue the walk, and no hit within
/// reach reports `None`.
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
    let normalized = normalized_direction(direction).ok_or(REFUSAL)?;
    let mut cursor = RayCursor::try_new(Ray {
        origin,
        direction: normalized,
        maximum: reach,
    })
    .map_err(|_| REFUSAL)?;
    loop {
        let batch = NativeRaycast.next_batch(&mut cursor).map_err(|_| REFUSAL)?;
        for record in batch.records() {
            let cell = BlockPos::new(record.cell[0], record.cell[1], record.cell[2]);
            match view.observation(dimension, cell) {
                None => return Err(REFUSAL),
                Some(observed) if !target_block(view, dimension, cell, observed.block) => {}
                Some(observed) => return Ok(Some(observed)),
            }
        }
        if batch.is_done() {
            return Ok(None);
        }
    }
}
/// Reports whether a block number is any bed half (`core.IsBed`,
/// `packages/shared/core/bed.go`).
pub(super) fn is_bed(block: u16) -> bool {
    (BED_FOOT_SOUTH..=BED_HEAD_EAST).contains(&block)
}
/// Reports whether a block number is a bed-foot form (`core.IsBedFoot`).
pub(crate) fn is_bed_foot(block: u16) -> bool {
    (BED_FOOT_SOUTH..=BED_FOOT_EAST).contains(&block)
}
/// Direction encoding of a bed form, south 0 / west 1 / north 2 / east 3
/// (`core.BedDir`); the head segment translates the foot segment by four, so
/// paired halves share the code.
pub(crate) fn bed_dir(block: u16) -> Option<u8> {
    match block {
        BED_FOOT_SOUTH | BED_HEAD_SOUTH => Some(0),
        x if x == BED_FOOT_SOUTH + 1 || x == BED_HEAD_SOUTH + 1 => Some(1),
        x if x == BED_FOOT_SOUTH + 2 || x == BED_HEAD_SOUTH + 2 => Some(2),
        x if x == BED_FOOT_EAST || x == BED_HEAD_EAST => Some(3),
        _ => None,
    }
}
/// Head-cell neighbor of a foot cell in the bed's facing
/// (`core.BedHeadNeighbor`): south +Z, west -X, north -Z, east +X.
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
/// Resolves the (foot, head) pair of a bed hit (`bedHalfPositions`,
/// `packages/server/sim/entity/bed.go`): a foot hit names the pair directly,
/// a head hit derives the foot by stepping against the facing.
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
