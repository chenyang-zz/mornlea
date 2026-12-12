use super::*;

/// Bound independent private producer vectors before rehearsal or journal capture.
pub(super) fn checked_effect_parts(effect: &RuleEffect) -> Result<&[RuleEffect], RuleReject> {
    let rejection = RuleReject::ResourceFull(Resource::RuleEffects);
    let parts = match effect {
        RuleEffect::Compound(parts) if parts.len() <= EFFECT_BUDGET => parts.as_slice(),
        RuleEffect::Compound(_) => return Err(rejection),
        _ => std::slice::from_ref(effect),
    };
    let mut totals = [0usize; 3];
    for part in parts {
        if matches!(part, RuleEffect::Compound(_)) {
            return Err(rejection);
        }
        if let RuleEffect::Blocks(txn) = part {
            let lengths = [
                txn.writes.len(),
                txn.containers.len(),
                txn.read_basis.as_ref().map_or(0, |basis| basis.cells.len()),
            ];
            for (total, length) in totals.iter_mut().zip(lengths) {
                *total = total
                    .checked_add(length)
                    .filter(|sum| *sum <= EFFECT_BUDGET)
                    .ok_or(rejection)?;
            }
        }
    }
    Ok(parts)
}

impl<'a> TickContext<'a> {
    /// Reducer-carried sleep record under settlement.
    pub fn sleep_record(&self) -> &SleepState {
        &self.sleep_record
    }

    /// Persists the threaded sleep record: the entered copy after each bed
    /// entry, the settled copy after the settlement batch.
    pub fn set_sleep_record(&mut self, record: SleepState) {
        self.sleep_record_touched = true;
        self.sleep_record = record;
    }

    /// Reducer-owned sleeping sessions in ascending order.
    pub fn sleeping(&self) -> Vec<SessionKey> {
        self.sleeping.iter().copied().collect()
    }

    /// Persists the sleeping set: grown on bed entry, shrunk by settlement
    /// wakes and the morning transition. Collection restores the ascending
    /// order the settlement scans rely on.
    pub fn set_sleeping(&mut self, sessions: Vec<SessionKey>) {
        self.sleeping = sessions.into_iter().collect();
    }

    pub(crate) fn can_rescan_section(&self) -> bool {
        self.spent.rescan.iter().sum::<usize>() < self.budget.fluid_rescan_target_per_dimension()
    }

    pub fn charge(&mut self, kind: WorkKind, units: usize) -> Result<(), ServerError> {
        match kind {
            WorkKind::Commands => charge_ceiling(
                &mut self.spent.commands,
                units,
                self.budget.commands(),
                Resource::Commands,
            ),
            WorkKind::FluidUpdates(dimension) => {
                let index = dimension_index(dimension)?;
                charge_ceiling(
                    &mut self.spent.fluid[index],
                    units,
                    self.budget.fluid_updates_per_dimension(),
                    Resource::Commands,
                )
            }
            WorkKind::RescanCells(dimension) => {
                let index = dimension_index(dimension)?;
                let target = self.budget.fluid_rescan_target_per_dimension();
                // The mixed-dimension FIFO shares one quota; counters only attribute work.
                let spent = self
                    .spent
                    .rescan
                    .iter()
                    .try_fold(0usize, |total, spent| total.checked_add(*spent))
                    .ok_or(ServerError::InvalidInput { field: "rescan" })?;
                if target == 0 || spent >= target || units > RESCAN_SECTION {
                    return Err(ServerError::Capacity {
                        resource: Resource::Commands,
                        limit: target.saturating_add(RESCAN_MAX_OVERSHOOT),
                        observed: spent.saturating_add(units),
                    });
                }
                let next = spent
                    .checked_add(units)
                    .ok_or(ServerError::InvalidInput { field: "rescan" })?;
                if next > target + RESCAN_MAX_OVERSHOOT {
                    return Err(ServerError::Capacity {
                        resource: Resource::Commands,
                        limit: target + RESCAN_MAX_OVERSHOOT,
                        observed: next,
                    });
                }
                let dimension_next = self.spent.rescan[index]
                    .checked_add(units)
                    .ok_or(ServerError::InvalidInput { field: "rescan" })?;
                self.spent.rescan[index] = dimension_next;
                Ok(())
            }
            WorkKind::FarmlandChecks => charge_ceiling(
                &mut self.spent.farmland_checks,
                units,
                self.budget.farmland_checks(),
                Resource::Commands,
            ),
            WorkKind::FarmlandReads => charge_ceiling(
                &mut self.spent.farmland_reads,
                units,
                self.budget.farmland_block_reads(),
                Resource::Commands,
            ),
            WorkKind::Effects => charge_ceiling(
                &mut self.spent.effects,
                units,
                EFFECT_BUDGET,
                Resource::RuleEffects,
            ),
            WorkKind::SnapshotChunks => charge_ceiling(
                &mut self.spent.snapshot_chunks,
                units,
                self.authority.limits.snapshot_chunks(),
                Resource::Snapshots,
            ),
            WorkKind::SnapshotBytes => charge_ceiling(
                &mut self.spent.snapshot_bytes,
                units,
                self.authority.limits.snapshot_bytes(),
                Resource::SaveBytes,
            ),
        }
    }

    /// Tick-charged fluid updates for one dimension. The reducer attributes
    /// the per-dimension counters from these readers after the last row.
    pub fn spent_fluid(&self, dimension: Dimension) -> usize {
        dimension_index(dimension)
            .map(|index| self.spent.fluid[index])
            .unwrap_or(0)
    }

    /// Tick-charged rescan cells for one dimension, with the shared overshoot
    /// already applied by the charging path.
    pub fn spent_rescan(&self, dimension: Dimension) -> usize {
        dimension_index(dimension)
            .map(|index| self.spent.rescan[index])
            .unwrap_or(0)
    }

    /// Tick-charged farmland candidates.
    pub fn spent_farmland_checks(&self) -> usize {
        self.spent.farmland_checks
    }

    /// Tick-charged farmland block reads.
    pub fn spent_farmland_reads(&self) -> usize {
        self.spent.farmland_reads
    }
}
