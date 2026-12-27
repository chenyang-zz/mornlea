use super::*;
use world::{SupportFace, SupportType};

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

/// Enforces full sturdy support beneath both the foot and head cells of a bed.
pub(super) fn require_bed_support(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    foot: BlockPos,
    head: BlockPos,
) -> Result<(), RuleReject> {
    let unavailable = RuleReject::Wire(RejectReason::ChunkNotReady);
    for cell in [foot, head] {
        let below = BlockPos::new(
            cell.x(),
            cell.y().checked_sub(1).ok_or(unavailable)?,
            cell.z(),
        );
        require_door_support(view, dimension, below)?;
    }
    Ok(())
}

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
    if let Some(slab_face) = world::door_lower_slab_face(form) {
        let thin = 3.0 / 16.0;
        let wide = 1.0 - thin;
        return Some(match slab_face {
            SupportFace::South => [[0.0, 0.0, wide], [1.0, 1.0, 1.0]],
            SupportFace::West => [[0.0, 0.0, 0.0], [thin, 1.0, 1.0]],
            SupportFace::North => [[0.0, 0.0, 0.0], [1.0, 1.0, thin]],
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
    let Some(attachment) = world::torch_attachment(form) else {
        return Ok(());
    };
    let (dx, dy, dz) = attachment.support_offset;
    let support = BlockPos::new(
        target.x().checked_add(dx).ok_or(unavailable)?,
        target.y().checked_add(dy).ok_or(unavailable)?,
        target.z().checked_add(dz).ok_or(unavailable)?,
    );
    let block = placement_support_block(view, dimension, support)?;
    if support_face_sturdy(
        view,
        dimension,
        support,
        block,
        attachment.required_support_face,
        attachment.support_type,
    ) {
        Ok(())
    } else {
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    }
}
