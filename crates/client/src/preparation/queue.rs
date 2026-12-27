use super::*;

mod coverage;
mod parallel;
mod work;

/// The bounded near-preparation owner: the real `PreparationPort` provider
/// and the retained prepared-resource arena.
pub struct PreparationQueue {
    parallel_near: bool,
    workers: Option<Box<parallel::Workers>>,
    native: native::NativePreparation,
    limits: ClientLimits,
    pub(super) pending: VecDeque<Arc<PendingUnit>>,
    completed: VecDeque<CompletedUnit>,
    retained: VecDeque<RetainedSlot>,
    refresh: Option<(PreparationTicket, PreparedResourceKey)>,
    pub(super) high_water: Vec<HighWaterMark>,
    pub(super) shared: Vec<(usize, usize)>,
    pub(super) charge: usize,
    next_ticket: u64,
    tickets_issued: u64,
    retired_through: Option<u64>,
}

impl PreparationQueue {
    pub fn new(limits: ClientLimits) -> Self {
        Self {
            parallel_near: false,
            workers: None,
            native: native::NativePreparation::default(),
            limits,
            pending: VecDeque::new(),
            completed: VecDeque::new(),
            retained: VecDeque::new(),
            refresh: None,
            high_water: Vec::new(),
            shared: Vec::new(),
            charge: 0,
            next_ticket: 1,
            tickets_issued: 0,
            retired_through: None,
        }
    }

    /// The total owned byte charge: queue-held payloads plus worker-held and
    /// retained geometry and reusable native scratch.
    pub fn charge(&self) -> usize {
        self.charge + self.native.bytes() + self.worker_bytes()
    }

    pub fn tickets_issued(&self) -> u64 {
        self.tickets_issued
    }

    /// Admitted jobs, including the FIFO prefix currently held by workers.
    pub fn pending_jobs(&self) -> usize {
        self.pending.len()
    }

    /// Worker-held completed results not yet delivered.
    pub fn completed_results(&self) -> usize {
        self.completed.len()
    }

    /// Retained slots outside the pending and completed counts, including
    /// slots with a staged replacement.
    pub fn retained_resources(&self) -> usize {
        self.retained.len() - usize::from(self.refresh.is_some())
    }

    fn occupied_slots(&self) -> usize {
        self.pending_jobs() + self.completed_results() + self.retained_resources()
    }

    /// Safe Rust-only lookup of one retained prepared geometry. A key of a
    /// retired epoch is the typed stale rejection; an unknown or already
    /// released key is the typed invalid input; no fabricated resource is
    /// ever returned.
    pub fn prepared_resource(
        &self,
        key: &PreparedResourceKey,
    ) -> Result<Arc<PreparedGeometry>, ClientError> {
        if self.is_retired(key.epoch()) {
            return Err(ClientError::StaleEpoch);
        }
        self.retained
            .iter()
            .flat_map(RetainedSlot::units)
            .find(|entry| entry.key == *key)
            .map(|entry| Arc::clone(entry.visible()))
            .ok_or(ClientError::InvalidInput)
    }

    #[cfg(test)]
    pub(crate) fn owns_key(&self, key: &PreparedResourceKey) -> bool {
        self.owned_keys().any(|held| held == key)
    }

    pub(crate) fn owned_keys(&self) -> impl Iterator<Item = &PreparedResourceKey> {
        self.pending
            .iter()
            .map(|unit| unit.job.key())
            .chain(self.completed.iter().map(|unit| unit.result.key()))
            .chain(
                self.retained
                    .iter()
                    .flat_map(RetainedSlot::units)
                    .map(|unit| &unit.key),
            )
    }

    pub(crate) fn cancel_pending(&mut self, key: &PreparedResourceKey) {
        if let Some(unit) = self.pending.iter().find(|unit| unit.job.key() == key) {
            unit.cancelled
                .store(true, std::sync::atomic::Ordering::Relaxed);
        } else if !self.completed.iter().any(|unit| unit.result.key() == key) {
            if self.replacement_source(key).is_some() {
                let _ = self.forget(key);
            }
            return;
        }
        let identity = (
            key.epoch().get(),
            key.generation(),
            key.content_revision(),
            key.job_id().get(),
        );
        if let Some(mark) = self.high_water.iter_mut().find(|mark| {
            mark.dimension == key.dimension()
                && mark.terrain == *key.key()
                && mark.identity() == identity
        }) {
            mark.delivered = true;
        }
    }

    fn arc_identity<T: ?Sized>(arc: &Arc<T>) -> usize {
        Arc::as_ptr(arc) as *const () as usize
    }

    fn is_retired(&self, epoch: SessionEpoch) -> bool {
        self.retired_through
            .is_some_and(|bound| epoch.get() <= bound)
    }

    fn is_stale_delivery(&self, key: &PreparedResourceKey) -> bool {
        let identity = (
            key.epoch().get(),
            key.generation(),
            key.content_revision(),
            key.job_id().get(),
        );
        self.high_water.iter().any(|mark| {
            mark.dimension == key.dimension()
                && mark.terrain == *key.key()
                && (identity < mark.identity() || (identity == mark.identity() && mark.delivered))
        })
    }

    fn bump_high_water(&mut self, key: &PreparedResourceKey, delivered: bool) {
        let identity = (
            key.epoch().get(),
            key.generation(),
            key.content_revision(),
            key.job_id().get(),
        );
        if let Some(mark) = self
            .high_water
            .iter_mut()
            .find(|mark| mark.dimension == key.dimension() && mark.terrain == *key.key())
        {
            if identity > mark.identity() {
                mark.epoch = identity.0;
                mark.generation = identity.1;
                mark.content = identity.2;
                mark.job_id = identity.3;
                mark.delivered = delivered;
            }
            return;
        }
        self.high_water.push(HighWaterMark {
            dimension: key.dimension(),
            terrain: *key.key(),
            epoch: identity.0,
            generation: identity.1,
            content: identity.2,
            job_id: identity.3,
            delivered,
        });
    }

    fn prune_high_water(&mut self, key: &PreparedResourceKey) {
        let matches = |held: &PreparedResourceKey| {
            held.dimension() == key.dimension() && held.key() == key.key()
        };
        if self.owned_keys().any(matches) {
            return;
        }
        self.high_water
            .retain(|mark| mark.dimension != key.dimension() || mark.terrain != *key.key());
    }

    fn payload_charge(job: &PreparationJob) -> (usize, Vec<(usize, usize)>) {
        match job.payload() {
            PreparationPayload::Near(near) => {
                let identity = Self::arc_identity(near.registry());
                (
                    near.owned_bytes(),
                    vec![(identity, registry_allocation(near.registry()))],
                )
            }
            PreparationPayload::Far(far) => {
                let identity = Self::arc_identity(far.params());
                (
                    far.owned_bytes(),
                    vec![(identity, std::mem::size_of::<WorldgenParams>())],
                )
            }
        }
    }

    fn release_ownership(&mut self, charge: usize, references: &[usize]) -> u64 {
        let mut released = charge;
        self.charge -= charge;
        for identity in references {
            if !self
                .pending
                .iter()
                .any(|other| other.references.contains(identity))
                && let Some(index) = self.shared.iter().position(|(held, _)| held == identity)
            {
                let (_, bytes) = self.shared.remove(index);
                released += bytes;
                self.charge -= bytes;
            }
        }
        released as u64
    }

    pub(crate) fn submit_for_frame(
        &mut self,
        job: PreparationJob,
        published: &[PreparedResourceKey],
    ) -> Result<PreparationTicket, RejectedPreparation> {
        if self.is_retired(job.key().epoch()) {
            return Err(
                RejectedPreparation::try_new(ClientError::StaleEpoch, job).expect("rejection")
            );
        }
        let source = if self.occupied_slots() >= self.limits.preparation_results() {
            let Some(source) = self.refresh_source(job.key(), published) else {
                return Err(
                    RejectedPreparation::try_new(ClientError::Capacity, job).expect("rejection")
                );
            };
            Some(source)
        } else {
            None
        };
        let (payload_bytes, references) = Self::payload_charge(&job);
        let extra = references
            .iter()
            .filter(|(identity, _)| !self.shared.iter().any(|(held, _)| held == identity))
            .try_fold(payload_bytes, |total, (_, bytes)| total.checked_add(*bytes));
        let Some(new_charge) = extra.and_then(|extra| self.charge.checked_add(extra)) else {
            return Err(
                RejectedPreparation::try_new(ClientError::Capacity, job).expect("rejection")
            );
        };
        let frame_near =
            !published.is_empty() && matches!(job.payload(), PreparationPayload::Near(_));
        if new_charge
            .checked_add(self.native.bytes())
            .and_then(|bytes| bytes.checked_add(self.worker_bytes()))
            .is_none_or(|total| {
                total > self.limits.preparation_bytes()
                    || (frame_near
                        && !self.near_fits(total)
                        && published.iter().any(|old| Self::refreshes(job.key(), old)))
            })
        {
            return Err(
                RejectedPreparation::try_new(ClientError::Capacity, job).expect("rejection")
            );
        }
        let Some(next) = self.next_ticket.checked_add(1) else {
            return Err(
                RejectedPreparation::try_new(ClientError::Capacity, job).expect("rejection")
            );
        };
        let ticket = PreparationTicket::try_new(self.next_ticket).expect("monotonic ticket");
        if let Some(source) = source {
            self.refresh = Some((ticket, source));
        }
        self.next_ticket = next;
        self.tickets_issued = self.tickets_issued.saturating_add(1);
        self.charge = new_charge;
        for (identity, bytes) in &references {
            if !self.shared.iter().any(|(held, _)| held == identity) {
                self.shared.push((*identity, *bytes));
            }
        }
        self.bump_high_water(job.key(), false);
        self.pending.push_back(Arc::new(PendingUnit {
            cancelled: false.into(),
            frame_near,
            ticket,
            job,
            charge: payload_bytes,
            references: references
                .into_iter()
                .map(|(identity, _)| identity)
                .collect(),
        }));
        Ok(ticket)
    }
}

impl PreparationPort for PreparationQueue {
    fn try_submit(
        &mut self,
        job: PreparationJob,
    ) -> Result<PreparationTicket, RejectedPreparation> {
        self.submit_for_frame(job, &[])
    }

    fn poll_ready(&mut self) -> Option<PreparationResult> {
        loop {
            let unit = self.completed.pop_front()?;
            let CompletedUnit {
                result,
                charge,
                surface_sections,
            } = unit;
            let key = *result.key();
            let source = self.take_refresh(result.ticket());
            if self.is_retired(key.epoch()) || self.is_stale_delivery(&key) {
                self.charge -= charge;
                self.prune_high_water(&key);
                continue;
            }
            if let Ok(geometry) = result.outcome() {
                let current = RetainedUnit {
                    key,
                    geometry: Arc::clone(geometry),
                    cutout: None,
                    surface_sections,
                };
                if let Some(source) = source {
                    let slot = self
                        .retained
                        .iter_mut()
                        .find(|slot| slot.current.key == source)
                        .expect("reserved near slot");
                    slot.proposed = Some(current);
                } else {
                    self.retained.push_back(RetainedSlot {
                        current,
                        proposed: None,
                    });
                }
            }
            if let Some(mark) = self
                .high_water
                .iter_mut()
                .find(|mark| mark.dimension == key.dimension() && mark.terrain == *key.key())
            {
                mark.delivered = true;
            }
            self.prune_high_water(&key);
            return Some(result);
        }
    }

    fn invalidate(&mut self, epoch: SessionEpoch) -> InvalidationReport {
        self.retired_through = Some(
            self.retired_through
                .map_or(epoch.get(), |prev| prev.max(epoch.get())),
        );
        self.refresh.take_if(|(_, source)| source.epoch() <= epoch);
        let mut jobs_cancelled = 0u32;
        let mut results_stale = 0u32;
        let mut bytes_released = self.worker_bytes() as u64;
        self.workers = None;

        let remaining = self.pending.len();
        for _ in 0..remaining {
            let unit = self.pending.pop_front().expect("queued unit");
            if self.is_retired(unit.job.key().epoch()) {
                jobs_cancelled += 1;
                bytes_released += self.release_ownership(unit.charge, &unit.references);
            } else {
                self.pending.push_back(unit);
            }
        }
        let remaining = self.completed.len();
        for _ in 0..remaining {
            let unit = self.completed.pop_front().expect("completed unit");
            if self.is_retired(unit.result.key().epoch()) {
                results_stale += 1;
                bytes_released += unit.charge as u64;
                self.charge -= unit.charge;
            } else {
                self.completed.push_back(unit);
            }
        }
        let remaining = self.retained.len();
        for _ in 0..remaining {
            let slot = self.retained.pop_front().expect("retained slot");
            if self.is_retired(slot.current.key.epoch()) {
                let bytes = slot.bytes();
                self.charge -= bytes;
                bytes_released += bytes as u64;
            } else {
                self.retained.push_back(slot);
            }
        }
        let bound = self.retired_through.expect("just set");
        self.high_water.retain(|mark| mark.epoch > bound);
        if self.pending.is_empty() && self.completed.is_empty() && self.retained.is_empty() {
            bytes_released += self.native.bytes() as u64;
            self.native = native::NativePreparation::default();
        }
        InvalidationReport::try_new(jobs_cancelled, results_stale, bytes_released)
            .expect("checked report")
    }
}
