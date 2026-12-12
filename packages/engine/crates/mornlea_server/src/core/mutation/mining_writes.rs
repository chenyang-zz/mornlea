use super::*;

/// Captures the full slot record of a mined container block. A mined
/// container with no staged record is unready — the same `ChunkNotReady`
/// refusal the Go completion path publishes for a missing container record
/// (`packages/server/sim/entity/mining.go`).
pub(super) fn capture_container(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
    unobserved: RuleReject,
) -> Result<ContainerRecord, RuleReject> {
    let kind = match block {
        CHEST_BLOCK => ContainerKind::Chest,
        FURNACE_BLOCK => ContainerKind::Furnace,
        _ => return Err(unobserved),
    };
    view.container_at(dimension, pos, kind).ok_or(unobserved)
}

/// The non-empty contents of one container record in fixed slot order — a
/// chest in 27-slot order, a furnace in input/fuel/output order — skipping
/// empty stacks exactly as the Go output paths do.
pub(super) fn container_stacks(record: &ContainerRecord) -> Vec<ItemStack> {
    let slots = match &record.slots {
        ContainerSlots::Chest(slots) => slots.as_slice(),
        ContainerSlots::Furnace { slots, .. } => slots.as_slice(),
    };
    slots
        .iter()
        .copied()
        .filter(|stack| stack.item != ITEM_NONE && stack.count > 0)
        .collect()
}

pub(super) fn output_stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

/// Prefetches both structural cells before output rehearsal. Coordinates are
/// checked before arithmetic and against the source world height, so an
/// unavailable partner can never turn a paired clear into a single clear.
pub(super) fn mining_writes(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    struck: BlockObservation,
    companion: bool,
) -> Result<(Vec<BlockWrite>, BlockPos), RuleReject> {
    mining_writes_checked(view, dimension, struck, companion)
        .map_err(MiningResolveFailure::into_raw)
}

// A derived clear is trusted independently of the constructor's raw error shape.
pub(super) fn mining_write(
    observed: BlockObservation,
    replacement: u16,
) -> Result<BlockWrite, MiningResolveFailure> {
    BlockWrite::try_new(observed, replacement).map_err(MiningResolveFailure::Trusted)
}

pub(super) fn mining_writes_checked(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    struck: BlockObservation,
    companion: bool,
) -> Result<(Vec<BlockWrite>, BlockPos), MiningResolveFailure> {
    let target = struck.pos;
    let mut positions = Vec::with_capacity(2);
    let mut anchor = target;
    if is_bed(struck.block) {
        let facing = ((struck.block - BED_FOOT_SOUTH) % 4) as u8;
        let (dx, dz) = bed_head_offset(facing);
        let head = struck.block >= BED_FOOT_SOUTH + 4;
        let other = BlockPos::new(
            target
                .x()
                .checked_add(if head { -dx } else { dx })
                .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?,
            target.y(),
            target
                .z()
                .checked_add(if head { -dz } else { dz })
                .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?,
        );
        positions.push(if head { other } else { target });
        positions.push(if head { target } else { other });
    } else if is_door(struck.block) && !companion {
        let upper = struck.block == DOOR_UPPER;
        let other_y = target
            .y()
            .checked_add(if upper { -1 } else { 1 })
            .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?;
        let other = BlockPos::new(target.x(), other_y, target.z());
        anchor = if upper { other } else { target };
        positions.push(anchor);
        positions.push(if upper { target } else { other });
    } else {
        positions.push(target);
    }
    let mut writes = Vec::with_capacity(positions.len());
    for pos in positions {
        if !(-64..320).contains(&pos.y()) {
            return Err(MiningResolveFailure::Refused(RejectReason::ChunkNotReady));
        }
        let observed = if pos == target {
            struck
        } else {
            view.observation(dimension, pos)
                .ok_or(MiningResolveFailure::Refused(RejectReason::ChunkNotReady))?
        };
        writes.push(mining_write(observed, AIR)?);
    }
    Ok((writes, anchor))
}
