use super::*;

/// Snow-layer tier of one block number, `core.SnowLayerTier`
/// (`packages/shared/core/block.go`): tier 1..=4, or nothing for non-layers.
pub(super) fn snow_layer_tier(block: u16) -> Option<u8> {
    if (SNOW_LAYER_FIRST..=SNOW_LAYER_LAST).contains(&block) {
        Some((block - SNOW_LAYER_FIRST + 1) as u8)
    } else {
        None
    }
}
/// One entity's transient snow-footprint accumulator
/// (`snowFootprintTracker`): travel since the last sample plus the last
/// sampled cell, remembered (whether or not that sample wrote) so the same
/// cell is never re-sampled before the entity leaves it. Purely in-tick
/// serial state, never saved.
#[derive(Clone, Copy, Debug)]
pub(super) struct SnowTracker {
    travel: f32,
    cell: BlockPos,
    cell_valid: bool,
}
/// Caller-owned legacy footprint candidates and per-actor Snow trackers.
/// A caller may retain this value across calls; the actual reducer recreates it each tick.
/// Actual source-player trample coordinates travel in a separate private fixed batch.
#[derive(Clone, Debug, Default)]
pub struct FootprintSchedule {
    pub(super) trample_pending: Vec<TrampleCandidate>,
    pub(super) snow_pending: Vec<FootprintCell>,
    trackers: BTreeMap<ActorKey, SnowTracker>,
}
/// Snow-footprint-phase body: accumulates each staged active player's and
/// passive's horizontal travel, samples foot cells at stride crossings, then
/// settles the whole pending batch and clears it (Go `settleSnowFootprints`).
/// Trackers persist in the schedule across ticks; a dead actor simply stops
/// being enumerated and its stale entry is inert.
///
/// `examined` counts sampled candidates, `applied` counts tier reductions
/// that committed, `carried` stays zero and `rejected` stays zero — footprints
/// have no refusal channel either.
pub fn settle_snow_footprints(
    schedule: &mut FootprintSchedule,
    ctx: &mut TickContext<'_>,
) -> Result<PhaseReport, ServerError> {
    collect_snow_samples(schedule, ctx);
    let cells = std::mem::take(&mut schedule.snow_pending);
    let mut applied = 0usize;
    for cell in &cells {
        if settle_snow_cell(ctx, cell) {
            applied += 1;
        }
    }
    Ok(PhaseReport {
        examined: cells.len(),
        applied,
        carried: 0,
        rejected: 0,
    })
}
/// Accumulates each staged active actor's grounded horizontal travel and
/// samples the foot cell at stride crossings (`noteSnowFootprint`). An
/// airborne tick accumulates nothing and resets nothing; a sample inside the
/// already-remembered cell clears the travel but registers nothing.
pub(super) fn collect_snow_samples(schedule: &mut FootprintSchedule, ctx: &TickContext<'_>) {
    let view = ctx.read();
    for actor in view.actors() {
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            continue;
        }
        if let ActorKey::Player(session) = actor.key
            && ctx.source_player_death_deferred(session)
        {
            continue;
        }
        if let ActorKey::Passive(id) = actor.key
            && ctx.passive_snow_owned(id)
        {
            // The retained producer owns this resident's stride from its first
            // registered tick; the legacy single-tick schedule must not
            // double-count it.
            continue;
        }
        let Some(pre) = view.pre_step_motion(actor.key) else {
            continue;
        };
        let before = pre.position().get();
        let after = actor.motion.position().get();
        let tracker = schedule
            .trackers
            .entry(actor.key)
            .or_insert_with(SnowTracker::new);
        let dx = after[0] - before[0];
        let dz = after[2] - before[2];
        tracker.travel += (dx * dx + dz * dz).sqrt();
        if tracker.travel < SNOW_STRIDE {
            continue;
        }
        tracker.travel = 0.0;
        let cell = BlockPos::new(
            after[0].floor() as i32,
            after[1].floor() as i32,
            after[2].floor() as i32,
        );
        if tracker.cell_valid && tracker.cell == cell {
            continue;
        }
        tracker.cell = cell;
        tracker.cell_valid = true;
        schedule.snow_pending.push(FootprintCell {
            dimension: actor.dimension,
            pos: cell,
        });
    }
}
/// Settles original copied cells through the existing fresh Snow transaction.
pub(crate) fn settle_captured_source_snow(
    cells: &[FootprintCell],
    ctx: &mut TickContext<'_>,
) -> Result<PhaseReport, ServerError> {
    if cells.len() > SOURCE_SNOW_CAPACITY {
        return Err(ServerError::Capacity {
            resource: Resource::Players,
            limit: SOURCE_SNOW_CAPACITY,
            observed: cells.len(),
        });
    }
    let mut applied = 0;
    for cell in cells {
        if settle_snow_cell(ctx, cell) {
            applied += 1;
        }
    }
    Ok(PhaseReport {
        examined: cells.len(),
        applied,
        carried: 0,
        rejected: 0,
    })
}
/// Settles one snow candidate with a fresh read (`settleSnowFootprintCell`):
/// lowers one tier, tier 1 shatters to air, through the accepted transaction.
/// Non-snow, unobserved and refused cells are silently skipped — there is no
/// refusal channel, and the skip itself is observable (the layer stays).
pub(super) fn settle_snow_cell(ctx: &mut TickContext<'_>, cell: &FootprintCell) -> bool {
    let Some(observed) = ctx.read().observation(cell.dimension, cell.pos) else {
        return false;
    };
    let Some(tier) = snow_layer_tier(observed.block) else {
        return false;
    };
    let next = if tier > 1 { observed.block - 1 } else { AIR };
    let Ok(write) = BlockWrite::try_new(observed, next) else {
        return false;
    };
    ctx.transaction()
        .try_system(SystemRule::Footprint, vec![write])
        .is_ok()
}

impl SnowTracker {
    fn new() -> Self {
        Self {
            travel: 0.0,
            cell: BlockPos::ORIGIN,
            cell_valid: false,
        }
    }
}
impl FootprintSchedule {
    /// Creates an empty schedule with no pending work and no trackers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts the pending trample candidates not yet settled.
    pub fn trample_pending(&self) -> usize {
        self.trample_pending.len()
    }

    /// Counts the pending snow candidates not yet settled.
    pub fn snow_pending(&self) -> usize {
        self.snow_pending.len()
    }
}
