use super::*;

/// Bounded update: selects the due items of each sorted dimension, evaluates
/// their tick-start snapshots through the engine kernel, merges overlapping
/// outputs strongest-first, settles each target in sorted order, and requeues.
///
/// Selection pops at most the frozen per-dimension ceiling can charge: each
/// popped item charges one [`WorkKind::FluidUpdates`] unit, stale skips
/// included, and the first refusal restores that item and carries every still-
/// due remainder with unchanged due ticks. `examined` counts evaluated items,
/// `applied` counts cells whose value actually changed, `carried` counts
/// due-but-unevaluated leftovers, and `rejected` stays zero — fluid has no
/// refusal class, only skips and carries.
pub fn update(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "fluid" };
    // The environment is a tick-wide authority input. Refusing before the
    // first pop preserves the caller-owned schedule for a later valid tick.
    let Some(environment) = ctx.read().environment().cloned() else {
        return Err(ServerError::InvalidInput {
            field: "environment",
        });
    };
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for dimension in SORTED_DIMENSIONS {
        let queue = &mut schedule.fluid[dimension_slot(dimension)];
        let mut batch: Vec<(ChunkKey, BlockPos)> = Vec::new();
        while let Some((key, pos, due)) = queue.pop_due(now) {
            if ctx.charge(WorkKind::FluidUpdates(dimension), 1).is_err() {
                // Exhaustion is deterministic carry, never a fatal tick error:
                // the unstarted item returns to its exact due slot, and the
                // carried count covers it with every still-due remainder.
                queue.insert(key, pos, due);
                report.carried += queue.count_due(now);
                break;
            }
            batch.push((key, pos));
        }
        if batch.is_empty() {
            continue;
        }
        report.examined += batch.len();
        // Snapshot every selected neighborhood before writing anything, so no
        // evaluation can observe another item's output of this same tick.
        // Unobserved cells read as the sealed stand-in, mirroring the Go
        // rescan side's `Barrier` for reads outside ready data.
        let mut items: Vec<[u16; 7]> = Vec::with_capacity(batch.len());
        {
            let view = ctx.read();
            for (_, pos) in &batch {
                items.push(snapshot_neighborhood(schedule, &view, dimension, *pos));
            }
        }
        let mut dst: Vec<FluidWrites> = vec![FluidWrites::default(); items.len()];
        // The native limit bounds one call. All calls share the same
        // snapshot and compete in one merge before the first world write.
        for (input, output) in items
            .chunks(MAX_BATCH_ITEMS)
            .zip(dst.chunks_mut(MAX_BATCH_ITEMS))
        {
            NativeFluidEval
                .evaluate(input, output)
                .map_err(|_| REFUSAL)?;
        }
        // Merge overlapping outputs strongest-first over the sorted target
        // order, so the commit order never depends on evaluation order.
        let mut merged: BTreeMap<SortedTargetKey, (BlockObservation, u16)> = BTreeMap::new();
        {
            let view = ctx.read();
            for ((_, pos), writes) in batch.iter().zip(dst.iter()) {
                for change in writes.changes() {
                    let Some(target) = slot_pos(*pos, change.slot) else {
                        continue;
                    };
                    if !schedule.in_scope(dimension, target) {
                        continue;
                    }
                    let Some(observed) = view.observation(dimension, target) else {
                        // Unreachable: the kernel only targets cells the snapshot
                        // read as replaceable, and replaceable cells are observed.
                        // Skipping keeps a basis gap from failing the tick.
                        continue;
                    };
                    let key = (
                        observed.key.pos.x(),
                        observed.key.pos.z(),
                        observed.pos.y(),
                        observed.pos.z(),
                        observed.pos.x(),
                    );
                    merged
                        .entry(key)
                        .and_modify(|(_, held)| *held = stronger_write(*held, change.block))
                        .or_insert((observed, change.block));
                }
            }
        }
        // Each target is one source SetBlock decision. A plant capacity retry
        // cannot discard an independent water write from the same evaluation.
        let mut changed: Vec<(ChunkKey, BlockPos)> = Vec::new();
        let mut retries: Vec<(ChunkKey, BlockPos)> = Vec::new();
        for (observed, block) in merged.values() {
            if observed.block == *block {
                continue;
            }
            let write = BlockWrite::try_new(*observed, *block).map_err(|_| REFUSAL)?;
            if let Some(stacks) = environment_plant_outputs(
                environment.seed,
                now,
                dimension,
                observed.pos,
                observed.block,
            ) {
                let pos = observed.pos;
                let drops = DropBatch::try_new(
                    DropSource::System {
                        rule: SystemRule::Fluid,
                        tick: ctx.read().tick(),
                        target: pos,
                    },
                    dimension,
                    FiniteVec3::try_new([
                        pos.x() as f32 + 0.5,
                        pos.y() as f32 + 0.5,
                        pos.z() as f32 + 0.5,
                    ])
                    .map_err(|_| REFUSAL)?,
                    stacks,
                    environment.tunables.drop_pickup_delay_ticks(),
                )
                .map_err(|_| REFUSAL)?;
                match ctx.read().check_drop_batch(&drops) {
                    Ok(()) => {}
                    Err(RuleReject::Wire(RejectReason::DropCapacity)) => {
                        retries.push((observed.key, pos));
                        continue;
                    }
                    Err(_) => return Err(REFUSAL),
                }
                match ctx
                    .transaction()
                    .try_system_with_drops(SystemRule::Fluid, vec![write], drops)
                {
                    Ok(_) => {}
                    Err(RuleReject::Wire(RejectReason::DropCapacity)) => {
                        retries.push((observed.key, pos));
                        continue;
                    }
                    Err(_) => return Err(REFUSAL),
                }
            } else {
                ctx.transaction()
                    .try_system(SystemRule::Fluid, vec![write])
                    .map_err(|_| REFUSAL)?;
            }
            changed.push((observed.key, observed.pos));
        }
        report.applied += changed.len();
        // Each changed cell plus its six neighbors requeues at `now + delay`,
        // with earliest-due dedup folding overlaps, mirroring Go's requeue of
        // the changed set after commit.
        let due = now.saturating_add(delay);
        for (key, pos) in changed.into_iter().chain(retries) {
            schedule.enqueue_fluid(key, pos, due);
            for (dx, dy, dz) in SIX_NEIGHBORS {
                let Some(neighbor) = checked_add_pos(pos, dx, dy, dz) else {
                    continue;
                };
                schedule.enqueue_fluid(
                    ChunkKey {
                        dimension,
                        pos: chunk_of(neighbor),
                    },
                    neighbor,
                    due,
                );
            }
        }
    }
    Ok(report)
}
/// Reads the seven-cell evaluation neighborhood of one queued cell in kernel
/// slot order (self, above, below, +x, -x, +z, -z). Adjacent faces may
/// seed the queue, but cells outside the active scope stay sealed.
pub(super) fn snapshot_neighborhood(
    schedule: &FluidSchedule,
    view: &crate::core::state::AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> [u16; 7] {
    const OFFSETS: [(i32, i32, i32); 7] = [
        (0, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (1, 0, 0),
        (-1, 0, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    let mut cells = [BARRIER; 7];
    for (slot, (dx, dy, dz)) in OFFSETS.iter().enumerate() {
        let Some(cell) = checked_add_pos(pos, *dx, *dy, *dz) else {
            continue;
        };
        if schedule.in_scope(dimension, cell) {
            cells[slot] = view.block(dimension, cell).unwrap_or(BARRIER);
        }
    }
    cells
}
