use super::*;

/// Retained stride threshold: a crossing resets the accumulator and discards
/// the overshoot exactly like the source tracker row.
pub(super) const PASSIVE_SNOW_STRIDE: f32 = 0.6;
/// Tracker slots: one per resident under the global passive cap.
pub(super) const PASSIVE_SNOW_SLOTS: usize = 32;
/// Pending copied-candidate bound; the late settle drains it in slices.
pub(super) const PASSIVE_SNOW_PENDING: usize = 32;
/// The existing fresh-cell consumer settles at most eight cells per call.
pub(super) const PASSIVE_SNOW_SETTLE_SLICE: usize = 8;
/// One resident's retained Snow accumulator: travel since the last sample
/// plus the last sampled cell, remembered even when the sample wrote nothing,
/// so the same cell is never re-sampled before the resident leaves it. The
/// cell is remembered whatever it holds, snow or not.
#[derive(Copy, Clone)]
pub(super) struct PassiveSnowTracker {
    travel: f32,
    cell: BlockPos,
    cell_valid: bool,
}
impl PassiveSnowTracker {
    fn new() -> Self {
        Self {
            travel: 0.0,
            cell: BlockPos::ORIGIN,
            cell_valid: false,
        }
    }

    /// Pure preview geometry, byte-identical to the accepted source tracker:
    /// source-f32 squares widened through the square root, the 0.6 threshold
    /// discarding overshoot, same-cell suppression, the checked foot cell.
    fn preview(
        &self,
        before: [f32; 3],
        after: [f32; 3],
    ) -> Result<(Self, Option<BlockPos>), ServerError> {
        let mut next = *self;
        let dx = after[0] - before[0];
        let dz = after[2] - before[2];
        let distance = (f64::from(dx * dx + dz * dz).sqrt()) as f32;
        next.travel += distance;
        if next.travel < PASSIVE_SNOW_STRIDE {
            return Ok((next, None));
        }
        next.travel = 0.0;
        let cell = crate::core::actor_placement::snow_cell(after)?;
        if next.cell_valid && next.cell == cell {
            return Ok((next, None));
        }
        next.cell = cell;
        next.cell_valid = true;
        Ok((next, Some(cell)))
    }
}
/// The reducer-owned retained passive Snow book: fixed tracker slots for
/// current residents plus the fixed pending batch of copied candidates.
/// Trackers persist across ticks; the pending batch drains each tick through
/// the existing fresh-cell consumer. Reconciliation forgets only tracker
/// slots, so queued coordinates always survive retirement and death.
pub(crate) struct PassiveSnowBook {
    trackers: [Option<(domain::PassiveId, PassiveSnowTracker)>; PASSIVE_SNOW_SLOTS],
    pending: [crate::rules::crops::FootprintCell; PASSIVE_SNOW_PENDING],
    len: usize,
}
impl Default for PassiveSnowBook {
    fn default() -> Self {
        Self {
            trackers: [None; PASSIVE_SNOW_SLOTS],
            pending: [crate::rules::crops::FootprintCell {
                dimension: Dimension::OVERWORLD,
                pos: BlockPos::ORIGIN,
            }; PASSIVE_SNOW_PENDING],
            len: 0,
        }
    }
}
impl PassiveSnowBook {
    #[cfg(test)]
    fn snow_test_state(&self, id: domain::PassiveId) -> Option<(f32, BlockPos, bool)> {
        self.trackers
            .iter()
            .find(|slot| slot.is_some_and(|(held, _)| held == id))
            .map(|slot| match slot {
                Some((_, tracker)) => (tracker.travel, tracker.cell, tracker.cell_valid),
                None => unreachable!("matched slot holds a tracker"),
            })
    }

    /// Exact owned-id qualification: only a registered resident's tracker is
    /// visible to capture.
    fn tracker_mut(&mut self, id: domain::PassiveId) -> Option<&mut PassiveSnowTracker> {
        self.trackers.iter_mut().find_map(|slot| match slot {
            Some((held, tracker)) if *held == id => Some(tracker),
            _ => None,
        })
    }

    fn owns(&self, id: domain::PassiveId) -> bool {
        self.trackers
            .iter()
            .any(|slot| slot.is_some_and(|(held, _)| held == id))
    }

    fn commit_tracker(&mut self, id: domain::PassiveId, tracker: PassiveSnowTracker) {
        if let Some(held) = self.tracker_mut(id) {
            *held = tracker;
        }
    }

    /// Death-side forget: clears only the tracker slot, never the pending
    /// batch, so a dying resident's queued coordinates still settle.
    pub(super) fn forget(&mut self, id: domain::PassiveId) {
        for slot in &mut self.trackers {
            if slot.is_some_and(|(held, _)| held == id) {
                *slot = None;
            }
        }
    }

    /// Lookup-or-insert reconciliation over the borrowed resident keys:
    /// retired identities free their slots first, so a stale entry can never
    /// refuse a new resident's admission; matched ids keep their accumulated
    /// travel and remembered cell, and the pending prefix is untouched.
    fn reconcile(&mut self, current: &[ActorKey]) {
        for slot in &mut self.trackers {
            if slot
                .as_ref()
                .is_some_and(|(held, _)| !current_holds(current, *held))
            {
                *slot = None;
            }
        }
        for key in current {
            let ActorKey::Passive(id) = key else {
                continue;
            };
            if self.owns(*id) {
                continue;
            }
            if let Some(free) = self.trackers.iter_mut().find(|slot| slot.is_none()) {
                *free = Some((*id, PassiveSnowTracker::new()));
            }
        }
    }

    fn append(&mut self, dimension: Dimension, pos: BlockPos) -> Result<(), ServerError> {
        if self.len >= PASSIVE_SNOW_PENDING {
            return Err(ServerError::Internal {
                invariant: "passive snow capacity",
            });
        }
        self.pending[self.len] = crate::rules::crops::FootprintCell { dimension, pos };
        self.len += 1;
        Ok(())
    }

    fn pending_len(&self) -> usize {
        self.len
    }

    fn pending_slice(&self, start: usize, count: usize) -> &[crate::rules::crops::FootprintCell] {
        &self.pending[start..start + count]
    }

    fn clear_pending(&mut self) {
        self.len = 0;
    }
}
/// Whether the borrowed resident slice holds this passive identity.
pub(super) fn current_holds(current: &[ActorKey], id: domain::PassiveId) -> bool {
    current
        .iter()
        .any(|key| matches!(key, ActorKey::Passive(held) if *held == id))
}
/// Registers every current resident into the retained book and marks the
/// tick-local ownership lane the legacy single-tick collector excludes. The
/// bound preflight runs before any tracker change, so an oversize set refuses
/// instead of silently leaving a resident untracked.
pub(super) fn register_snow_residents(
    ctx: &mut TickContext<'_>,
    book: &mut PassiveSnowBook,
    residents: &[ActorKey],
) -> Result<(), ServerError> {
    let count = residents
        .iter()
        .filter(|key| matches!(key, ActorKey::Passive(_)))
        .count();
    if count > PASSIVE_SNOW_SLOTS {
        return Err(ServerError::Internal {
            invariant: "passive snow capacity",
        });
    }
    book.reconcile(residents);
    for key in residents {
        if let ActorKey::Passive(id) = key {
            ctx.record_passive_snow_owned(*id)?;
        }
    }
    Ok(())
}
/// Captures one resident's accepted step into the retained book. The preview
/// geometry and the append preflight both complete before the tracker
/// commits, so a refused append leaves the previous accumulator untouched. An
/// airborne step preserves travel without sampling or resetting; the home
/// rollback arrives as a zero-distance step.
pub(super) fn capture_passive_snow(
    book: &mut PassiveSnowBook,
    dimension: Dimension,
    id: domain::PassiveId,
    before: [f32; 3],
    after: [f32; 3],
    grounded: bool,
) -> Result<(), ServerError> {
    if !grounded {
        return Ok(());
    }
    let Some(tracker) = book.tracker_mut(id) else {
        return Ok(());
    };
    let (next, candidate) = tracker.preview(before, after)?;
    if let Some(pos) = candidate {
        book.append(dimension, pos)?;
    }
    book.commit_tracker(id, next);
    Ok(())
}
/// Late settle: settles the copied candidates through the existing fresh-cell
/// consumer in bounded in-order slices, reusing its transactions unchanged.
/// Only a fully settled batch clears the prefix; a refusal leaves the whole
/// prefix charged and untouched.
pub(crate) fn settle_snow(
    book: &mut PassiveSnowBook,
    ctx: &mut TickContext<'_>,
) -> Result<PhaseReport, ServerError> {
    let len = book.pending_len();
    if len > PASSIVE_SNOW_PENDING {
        return Err(ServerError::Internal {
            invariant: "passive snow capacity",
        });
    }
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    let mut settled_count = 0;
    while settled_count < len {
        let take = (len - settled_count).min(PASSIVE_SNOW_SETTLE_SLICE);
        let settled = crate::rules::crops::settle_captured_source_snow(
            book.pending_slice(settled_count, take),
            ctx,
        )?;
        report.examined += settled.examined;
        report.applied += settled.applied;
        settled_count += take;
    }
    book.clear_pending();
    Ok(report)
}

#[cfg(test)]
#[path = "passive_snow_tests.rs"]
mod tests;
