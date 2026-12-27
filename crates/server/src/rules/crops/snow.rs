use super::*;

pub(super) fn snow_layer_tier(block: u16) -> Option<u8> {
    if (SNOW_LAYER_FIRST..=SNOW_LAYER_LAST).contains(&block) {
        Some((block - SNOW_LAYER_FIRST + 1) as u8)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SnowTracker {
    travel: f32,
    cell: BlockPos,
    cell_valid: bool,
}

/// Caller-owned legacy footprint candidates and per-actor Snow trackers.
#[derive(Clone, Debug, Default)]
pub struct FootprintSchedule {
    pub(super) trample_pending: Vec<TrampleCandidate>,
    pub(super) snow_pending: Vec<FootprintCell>,
    trackers: BTreeMap<ActorKey, SnowTracker>,
}

/// Accumulates active actors' grounded horizontal travel, samples snow foot cells at stride
/// crossings, and settles the pending batch.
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
    pub fn new() -> Self {
        Self::default()
    }

    pub fn trample_pending(&self) -> usize {
        self.trample_pending.len()
    }

    pub fn snow_pending(&self) -> usize {
        self.snow_pending.len()
    }
}
