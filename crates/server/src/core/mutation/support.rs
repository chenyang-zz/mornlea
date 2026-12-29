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

pub(super) fn require_door_support(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> Result<(), RuleReject> {
    let block = placement_support_block(view, dimension, pos)?;
    if world::is_face_sturdy(block, SupportFace::Up, SupportType::Full) {
        Ok(())
    } else {
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    }
}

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
    if form == AIR || is_fluid(form) || is_plant(form) || is_torch(form) || is_snow_layer(form) {
        return None;
    }
    if is_cactus(form) {
        return Some([
            [1.0 / 16.0, 0.0, 1.0 / 16.0],
            [15.0 / 16.0, 1.0, 15.0 / 16.0],
        ]);
    }
    if let Some(slab_face) = world::door_slab_face(form) {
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
    if world::is_non_full_arch_block(form) {
        use engine::native::contracts::collision::CellBoxes;
        return match world::block_collision_boxes(form) {
            CellBoxes::Empty | CellBoxes::Unloaded => false,
            CellBoxes::One(local) => {
                let shape = [
                    local.minimum.map(|v| v as f32),
                    local.maximum.map(|v| v as f32),
                ];
                shape_overlaps_body(shape, target, position, height)
            }
            CellBoxes::Slice(boxes) => boxes
                .iter()
                .any(|b| shape_overlaps_body([b.minimum, b.maximum], target, position, height)),
        };
    }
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
    const HORIZONTAL_OFFSETS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let unavailable = RuleReject::Wire(RejectReason::ChunkNotReady);
    let invalid = RuleReject::Wire(RejectReason::InvalidBlock);
    let read_below = || -> Result<(BlockPos, u16), RuleReject> {
        let below = BlockPos::new(
            target.x(),
            target.y().checked_sub(1).ok_or(unavailable)?,
            target.z(),
        );
        let block = placement_support_block(view, dimension, below)?;
        Ok((below, block))
    };
    if is_crop(form) || is_sapling(form) {
        let (_, block) = read_below()?;
        let supported = if is_crop(form) {
            world::supports_crop(block)
        } else {
            world::supports_sapling(block)
        };
        return if supported { Ok(()) } else { Err(invalid) };
    }
    if is_flower(form) || block_id(form) == Some(BlockId::Fern) {
        let (_, block) = read_below()?;
        return if world::supports_ground_flora(block) {
            Ok(())
        } else {
            Err(invalid)
        };
    }
    if is_sugar_cane(form) {
        let (below, block) = read_below()?;
        if is_sugar_cane(block) {
            return Ok(());
        }
        if !world::supports_sugar_cane_base(block) {
            return Err(invalid);
        }
        let mut missing = false;
        for (dx, dz) in HORIZONTAL_OFFSETS {
            let (Some(nx), Some(nz)) = (below.x().checked_add(dx), below.z().checked_add(dz))
            else {
                missing = true;
                continue;
            };
            match placement_support_block(view, dimension, BlockPos::new(nx, below.y(), nz)) {
                Ok(neighbor) if world::is_water(neighbor) => return Ok(()),
                Ok(_) => {}
                Err(_) => missing = true,
            }
        }
        return Err(if missing { unavailable } else { invalid });
    }
    if is_cactus(form) {
        let (_, block) = read_below()?;
        if !world::supports_cactus_base(block) {
            return Err(invalid);
        }
        for (dx, dz) in HORIZONTAL_OFFSETS {
            let nx = target.x().checked_add(dx).ok_or(unavailable)?;
            let nz = target.z().checked_add(dz).ok_or(unavailable)?;
            let neighbor =
                placement_support_block(view, dimension, BlockPos::new(nx, target.y(), nz))?;
            if world::blocks_cactus_neighbor(neighbor) {
                return Err(invalid);
            }
        }
        return Ok(());
    }
    if is_mushroom(form) {
        let (_, block) = read_below()?;
        return if world::supports_mushroom(block) {
            Ok(())
        } else {
            Err(invalid)
        };
    }
    if block_id(form) == Some(BlockId::WhiteCarpet) {
        let (_, block) = read_below()?;
        return if world::supports_carpet(block) {
            Ok(())
        } else {
            Err(invalid)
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
    if world::is_face_sturdy(
        block,
        attachment.required_support_face,
        attachment.support_type,
    ) {
        Ok(())
    } else {
        Err(invalid)
    }
}
