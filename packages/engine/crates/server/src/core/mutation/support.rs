use super::*;
use world::{SupportFace, SupportType};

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
fn placement_support_block(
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

fn support_face_sturdy(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
    face: SupportFace,
    kind: SupportType,
) -> bool {
    world::is_face_sturdy(
        block,
        || {
            pos.y()
                .checked_sub(1)
                .and_then(|y| view.block(dimension, BlockPos::new(pos.x(), y, pos.z())))
        },
        face,
        kind,
    )
}

/// Requires a full sturdy top face below a placed door.
pub(super) fn require_door_support(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> Result<(), RuleReject> {
    let block = placement_support_block(view, dimension, pos)?;
    if support_face_sturdy(
        view,
        dimension,
        pos,
        block,
        SupportFace::Up,
        SupportType::Full,
    ) {
        Ok(())
    } else {
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    }
}

/// Local placement collision boxes for body-overlap admission checks.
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

/// Strict AABB overlap against player bounds. Boundary contact remains legal.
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

/// Validates placement substrate for crops, saplings, and torches.
/// All support offsets are checked before observation so unavailable world
/// coordinates retain the same refusal as an unavailable support cell.
pub(super) fn require_single_cell_support(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    target: BlockPos,
    form: u16,
) -> Result<(), RuleReject> {
    let unavailable = RuleReject::Wire(RejectReason::ChunkNotReady);
    if is_crop(form) || is_sapling(form) {
        let support = BlockPos::new(
            target.x(),
            target.y().checked_sub(1).ok_or(unavailable)?,
            target.z(),
        );
        let block = placement_support_block(view, dimension, support)?;
        let supported = if is_crop(form) {
            world::supports_crop(block)
        } else {
            world::supports_sapling(block)
        };
        return if supported {
            Ok(())
        } else {
            Err(RuleReject::Wire(RejectReason::InvalidBlock))
        };
    }
    let Some(((dx, dy, dz), face, kind)) = world::torch_attachment(form) else {
        return Ok(());
    };
    let support = BlockPos::new(
        target.x().checked_add(dx).ok_or(unavailable)?,
        target.y().checked_add(dy).ok_or(unavailable)?,
        target.z().checked_add(dz).ok_or(unavailable)?,
    );
    let block = placement_support_block(view, dimension, support)?;
    if support_face_sturdy(view, dimension, support, block, face, kind) {
        Ok(())
    } else {
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    }
}
