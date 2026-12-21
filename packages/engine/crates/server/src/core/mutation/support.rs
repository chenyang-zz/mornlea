use super::*;

/// One observed cell that must be air; unobserved reports `unobserved` and a
/// non-air cell reports `Occupied`.
pub(super) fn require_air(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    unobserved: RuleReject,
) -> Result<BlockObservation, RuleReject> {
    match view.observation(dimension, pos) {
        None => Err(unobserved),
        Some(observed) if observed.block == AIR => Ok(observed),
        Some(_) => Err(RuleReject::Wire(RejectReason::Occupied)),
    }
}

/// Outside-world support is immutable air, not an unavailable mutation cell.
pub(super) fn placement_support_block(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> Result<u16, RuleReject> {
    if !(-64..320).contains(&pos.y()) {
        return Ok(AIR);
    }
    view.observation(dimension, pos)
        .map(|observed| observed.block)
        .ok_or(RuleReject::Wire(RejectReason::ChunkNotReady))
}

/// One observed cell below a footprint cell that must be solid support;
/// unobserved reports `ChunkNotReady` and a non-supporting block reports
/// `InvalidBlock` (the door and bed placement rules,
/// `packages/server/sim/entity/door.go` and `bed.go`).
pub(super) fn require_support(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> Result<(), RuleReject> {
    if solid_support(placement_support_block(view, dimension, pos)?) {
        Ok(())
    } else {
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    }
}

/// Local source shapes from `physics.BlockCollisionBoxes` in
/// `packages/shared/physics/types.go`. Current placement forms have at most
/// one box; this private admission check does not own shared motion geometry.
pub(super) fn placement_shape(form: u16) -> Option<[[f32; 3]; 2]> {
    if form == AIR
        || is_fluid(form)
        || is_plant(form)
        || is_torch(form)
        || is_snow_layer(form)
        || form == DOOR_UPPER
    {
        return None;
    }
    if (DOOR_LOWER_FIRST..DOOR_UPPER).contains(&form) {
        let index = form - DOOR_LOWER_FIRST;
        let direction = index / 2;
        let open = index % 2 == 1;
        let thin = 3.0 / 16.0;
        let wide = 1.0 - thin;
        return Some(match (direction, open) {
            (0, false) | (1, true) => [[0.0, 0.0, wide], [1.0, 1.0, 1.0]],
            (1, false) | (2, true) => [[0.0, 0.0, 0.0], [thin, 1.0, 1.0]],
            (2, false) | (3, true) => [[0.0, 0.0, 0.0], [1.0, 1.0, thin]],
            _ => [[wide, 0.0, 0.0], [1.0, 1.0, 1.0]],
        });
    }
    let top = if is_bed(form) {
        9.0 / 16.0
    } else if is_farmland(form) {
        15.0 / 16.0
    } else {
        1.0
    };
    Some([[0.0; 3], [1.0, top, 1.0]])
}

/// Strict volume overlap retains the source float32 order: player foot bounds
/// use `physics.PlayerBounds`, and each local shape is added to the cast cell
/// coordinates before `core.AABB.Overlaps`. Boundary contact remains legal.
pub(super) fn shape_overlaps_body(
    shape: [[f32; 3]; 2],
    target: BlockPos,
    position: [f32; 3],
    height: f32,
) -> bool {
    let minimum = [position[0] - 0.3, position[1] - 0.0, position[2] - 0.3];
    let maximum = [position[0] + 0.3, position[1] + height, position[2] + 0.3];
    let offset = [target.x() as f32, target.y() as f32, target.z() as f32];
    (0..3).all(|axis| {
        minimum[axis] < shape[1][axis] + offset[axis]
            && maximum[axis] > shape[0][axis] + offset[axis]
    })
}

pub(super) fn placement_overlaps_body(
    form: u16,
    target: BlockPos,
    position: [f32; 3],
    height: f32,
) -> bool {
    placement_shape(form).is_some_and(|shape| shape_overlaps_body(shape, target, position, height))
}

#[cfg(test)]
pub(super) fn placement_overlaps_player(form: u16, target: BlockPos, position: [f32; 3]) -> bool {
    placement_overlaps_body(form, target, position, 1.8)
}

/// Torch support follows nonempty `physics.BlockCollisionBoxes` in
/// `packages/shared/physics/types.go`, including glass and partial shapes.
/// Door/bed full-block support has a different contract and is not reused.
pub(super) fn torch_support_has_collision(block: u16) -> bool {
    registered_block(block)
        && block != AIR
        && !is_fluid(block)
        && !is_plant(block)
        && !is_torch(block)
        && !is_snow_layer(block)
        && block != DOOR_UPPER
}

/// Placement owns the substrate check; support-loss updates remain separate.
/// All support offsets are checked before observation so unavailable world
/// coordinates retain the same refusal as an unavailable support cell.
pub(super) fn require_single_cell_support(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    target: BlockPos,
    form: u16,
) -> Result<(), RuleReject> {
    let (dx, dy, dz) = if is_crop(form) || is_sapling(form) {
        (0, -1, 0)
    } else {
        match form {
            TORCH_STANDING => (0, -1, 0),
            TORCH_WALL_POS_X => (-1, 0, 0),
            TORCH_WALL_NEG_X => (1, 0, 0),
            TORCH_WALL_POS_Z => (0, 0, -1),
            TORCH_WALL_NEG_Z => (0, 0, 1),
            _ => return Ok(()),
        }
    };
    let unavailable = RuleReject::Wire(RejectReason::ChunkNotReady);
    let support = BlockPos::new(
        target.x().checked_add(dx).ok_or(unavailable)?,
        target.y().checked_add(dy).ok_or(unavailable)?,
        target.z().checked_add(dz).ok_or(unavailable)?,
    );
    let block = placement_support_block(view, dimension, support)?;
    let supported = if is_crop(form) {
        is_farmland(block)
    } else if is_sapling(form) {
        matches!(block, 3 | 4)
    } else {
        torch_support_has_collision(block)
    };
    if supported {
        Ok(())
    } else {
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    }
}
