use super::*;

pub(super) fn capture_container(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
    unobserved: RuleReject,
) -> Result<ContainerRecord, RuleReject> {
    let kind = match block_id(block) {
        Some(BlockId::Chest | BlockId::Barrel) => ContainerKind::Chest,
        Some(BlockId::Furnace) => ContainerKind::Furnace,
        _ => return Err(unobserved),
    };
    view.container_at(dimension, pos, kind).ok_or(unobserved)
}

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

pub(super) fn mining_writes(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    struck: BlockObservation,
) -> Result<(Vec<BlockWrite>, BlockPos), RuleReject> {
    mining_writes_checked(view, dimension, struck).map_err(MiningResolveFailure::into_raw)
}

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
) -> Result<(Vec<BlockWrite>, BlockPos), MiningResolveFailure> {
    let target = struck.pos;
    let mut positions = Vec::with_capacity(2);
    let mut anchor = target;
    if let Some(state) = state_of(struck.block)
        && state.block().is_bed()
    {
        let facing = state.facing().expect("bed facing");
        let (dx, dz) = facing.offset();
        let head = matches!(state.bed_part(), Some(BedPart::Head));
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
    } else if is_door(struck.block) {
        let upper = state_of(struck.block).and_then(BlockState::door_half) == Some(DoorHalf::Upper);
        let other_y = target
            .y()
            .checked_add(if upper { -1 } else { 1 })
            .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?;
        let other = BlockPos::new(target.x(), other_y, target.z());
        anchor = if upper { other } else { target };
        positions.push(anchor);
        positions.push(if upper { target } else { other });
    } else if let Some(state) = state_of(struck.block)
        && state.block().is_double_plant()
    {
        let upper = state.plant_half() == Some(PlantHalf::Upper);
        let expected_partner = BlockState::double_plant(
            state.block(),
            if upper {
                PlantHalf::Lower
            } else {
                PlantHalf::Upper
            },
        )
        .expect("double plant partner")
        .id();
        if let Some(other_y) = target.y().checked_add(if upper { -1 } else { 1 })
            && (-64..320).contains(&other_y)
        {
            let other = BlockPos::new(target.x(), other_y, target.z());
            let other_obs = view
                .observation(dimension, other)
                .ok_or(MiningResolveFailure::Refused(RejectReason::ChunkNotReady))?;
            if other_obs.block == expected_partner {
                anchor = if upper { other } else { target };
                positions.push(anchor);
                positions.push(if upper { target } else { other });
            } else {
                positions.push(target);
            }
        } else {
            positions.push(target);
        }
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
        let replacement = if state_of(observed.block).is_some_and(BlockState::is_waterlogged) {
            WATER_SOURCE
        } else {
            AIR
        };
        writes.push(mining_write(observed, replacement)?);
    }
    Ok((writes, anchor))
}
