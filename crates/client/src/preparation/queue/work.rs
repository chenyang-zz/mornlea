use super::*;
use parallel::{DESTINATION, Workers};

impl PreparationQueue {
    pub(crate) fn parallel_near(mut self, enabled: bool) -> Self {
        self.parallel_near = enabled;
        self
    }

    pub(crate) fn streaming_near(&self) -> bool {
        self.parallel_near
    }

    pub(crate) fn has_pending_or_completed_section(
        &self,
        epoch: SessionEpoch,
        dimension: Dimension,
        section: SectionKey,
        content_revision: u64,
    ) -> bool {
        let terrain = TerrainKey::Section(section);
        let matches = |key: &PreparedResourceKey| {
            key.epoch() == epoch
                && key.dimension() == dimension
                && *key.key() == terrain
                && key.content_revision() == content_revision
                && !self.is_stale_delivery(key)
        };
        self.pending.iter().any(|unit| {
            !unit.cancelled.load(std::sync::atomic::Ordering::Relaxed) && matches(unit.job.key())
        }) || self.completed.iter().any(|unit| matches(unit.result.key()))
    }

    pub(super) fn worker_bytes(&self) -> usize {
        self.workers.as_deref().map_or(0, Workers::bytes)
    }

    pub(crate) fn discard_far_work(&mut self) {
        let running = self.workers.as_deref().map_or(0, Workers::in_flight);
        for index in 0..self.pending.len() {
            let unit = self.pending.pop_front().expect("queued unit");
            if index >= running && matches!(unit.job.payload(), PreparationPayload::Far(_)) {
                self.release_ownership(unit.charge, &unit.references);
                self.prune_high_water(unit.job.key());
            } else {
                self.pending.push_back(unit);
            }
        }
        if let Some(pool) = self.workers.as_deref_mut() {
            pool.stop_far_if_idle();
        }
        self.native.release_far_scratch();
    }

    /// Retire a completed FIFO prefix and start at most one step's worth of
    /// fresh work. A zero budget advances neither side. Starting work does
    /// not count as completion and never waits for the worker.
    pub fn work(&mut self, budget: ClientWorkBudget) -> u16 {
        let limit = usize::from(budget.meshes()).min(self.limits.mesh_work());
        let mut consumed = 0;
        while consumed < limit {
            let Some(result) = self.workers.as_deref_mut().and_then(Workers::pop_ready) else {
                break;
            };
            self.finish_front(Some(result));
            consumed += 1;
        }
        for _ in 0..limit {
            let running = self.workers.as_deref().map_or(0, Workers::in_flight);
            let Some(unit) = self.pending.get(running) else {
                break;
            };
            let key = unit.job.key();
            if self.parallel_near && !self.is_stale_delivery(key) && self.start_worker(running) {
                continue;
            }
            if running != 0 || consumed == limit {
                break;
            }
            self.finish_front(None);
            consumed += 1;
        }
        if limit != 0
            && self.pending.is_empty()
            && self.workers.is_some()
            && self
                .limits
                .preparation_bytes()
                .saturating_sub(self.charge())
                < DESTINATION
        {
            self.workers = None;
        }
        consumed as u16
    }

    pub(crate) fn replace_near(
        &mut self,
        source: PreparedResourceKey,
        job: PreparationJob,
    ) -> Result<(), ClientError> {
        let PreparationPayload::Far(request) = job.payload() else {
            return Err(ClientError::InvalidInput);
        };
        let available = self
            .limits
            .preparation_bytes()
            .saturating_sub(self.charge + self.worker_bytes())
            .saturating_sub(request.owned_bytes() + size_of::<WorldgenParams>());
        let geometry = self.native.build(job.payload(), available)?;
        self.stage_shell(source, *job.key(), geometry)
    }

    fn start_worker(&mut self, index: usize) -> bool {
        let available = self
            .limits
            .preparation_bytes()
            .saturating_sub(self.charge());
        match *self.pending[index].job.key().key() {
            TerrainKey::Section(section) => {
                if available < DESTINATION {
                    return false;
                }
                if self.workers.is_none() {
                    self.workers = Workers::start(available).map(Box::new);
                }
                self.workers
                    .as_mut()
                    .is_some_and(|pool| pool.submit_near(&self.pending[index], section))
            }
            TerrainKey::LodTile(_) => {
                if self.workers.is_none() {
                    if available < parallel::LANE_PEAK {
                        return false;
                    }
                    self.workers = Workers::start(available).map(Box::new);
                }
                let available = self
                    .limits
                    .preparation_bytes()
                    .saturating_sub(self.charge());
                self.workers
                    .as_mut()
                    .is_some_and(|pool| pool.submit_far(&self.pending[index], available))
            }
        }
    }

    pub(super) fn near_fits(&self, total: usize) -> bool {
        let available = self.limits.preparation_bytes().saturating_sub(total);
        if !self.parallel_near {
            return available >= self.native.near_scratch_needed() + DESTINATION;
        }
        let fallback = native::NEAR_SCRATCH_BYTES + DESTINATION;
        let Some(workers) = &self.workers else {
            return available >= fallback;
        };
        available >= DESTINATION
            || available
                .checked_add(workers.scratch_bytes())
                .is_some_and(|room| room >= fallback)
    }

    pub(super) fn refreshes(key: &PreparedResourceKey, old: &PreparedResourceKey) -> bool {
        old.epoch() == key.epoch()
            && old.dimension() == key.dimension()
            && old.key() == key.key()
            && old < key
    }

    pub(super) fn refresh_source(
        &self,
        key: &PreparedResourceKey,
        published: &[PreparedResourceKey],
    ) -> Option<PreparedResourceKey> {
        if self.refresh.is_some() || !matches!(key.key(), TerrainKey::Section(_)) {
            return None;
        }
        let source = published.iter().find(|old| Self::refreshes(key, old))?;
        self.retained
            .iter()
            .any(|slot| slot.current.key == *source && slot.proposed.is_none())
            .then_some(*source)
    }

    pub(super) fn take_refresh(
        &mut self,
        ticket: PreparationTicket,
    ) -> Option<PreparedResourceKey> {
        self.refresh
            .take_if(|(reserved, _)| *reserved == ticket)
            .map(|(_, source)| source)
    }

    fn finish_front(&mut self, outcome: Option<Result<PreparedGeometry, ClientError>>) {
        let unit = self.pending.pop_front().expect("checked job prefix");
        let key = *unit.job.key();
        let deferred = outcome.is_none()
            && unit.frame_near
            && !self.near_fits(self.charge())
            && self
                .retained
                .iter()
                .any(|slot| Self::refreshes(&key, &slot.current.key));
        if self.is_retired(key.epoch()) || self.is_stale_delivery(&key) || deferred {
            self.take_refresh(unit.ticket);
            self.release_ownership(unit.charge, &unit.references);
        } else {
            let result = outcome.unwrap_or_else(|| self.build_serial(&unit.job));
            self.complete(&unit, result);
        }
        self.prune_high_water(&key);
    }

    fn complete(&mut self, unit: &PendingUnit, geometry: Result<PreparedGeometry, ClientError>) {
        let ticket = unit.ticket;
        let key = *unit.job.key();
        self.release_ownership(unit.charge, &unit.references);
        let (outcome, charge) = match geometry.map(Arc::new) {
            Ok(geometry) => {
                let geometry_charge = geometry_allocation(&geometry);
                match self.charge().checked_add(geometry_charge) {
                    Some(total) if total <= self.limits.preparation_bytes() => {
                        (Ok(geometry), geometry_charge)
                    }
                    _ => (Err(ClientError::Capacity), 0),
                }
            }
            Err(error) => (Err(error), 0),
        };
        let result = PreparationResult::try_new(ticket, key, outcome).expect("checked result");
        self.charge += charge;
        self.completed.push_back(CompletedUnit {
            result,
            charge,
            surface_sections: coverage::surface_sections(unit.job.payload()),
        });
    }

    fn build_serial(&mut self, job: &PreparationJob) -> Result<PreparedGeometry, ClientError> {
        if self
            .limits
            .preparation_bytes()
            .saturating_sub(self.charge())
            < DESTINATION
        {
            self.workers = None;
        }
        let available = self
            .limits
            .preparation_bytes()
            .saturating_sub(self.charge + self.worker_bytes());
        if self.parallel_near && matches!(job.payload(), PreparationPayload::Near(_)) {
            return native::NativePreparation::new_streaming().build_streaming(
                job.key(),
                job.payload(),
                available.saturating_sub(self.native.bytes()),
            );
        }
        self.native.build(job.payload(), available)
    }
}
