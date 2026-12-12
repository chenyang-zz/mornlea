use super::*;

impl<B: DiskBackend> AutosaveScheduler<B> {
    /// Holds failed originals for retry with the failed attempt's backoff. An
    /// empty handoff keeps no cohort; snapshots the scheduler already owns are
    /// never duplicated, and one clone survives per key with the higher
    /// revision winning.
    pub(super) fn enqueue_retry(
        &mut self,
        snapshots: Vec<OwnedSnapshot>,
        failed_attempt: u32,
        now: u64,
    ) {
        if snapshots.is_empty() {
            return;
        }
        let attempts = failed_attempt.max(1);
        let next_tick = now.saturating_add(retry_delay(
            self.config.retry_base_ticks,
            self.config.retry_max_ticks,
            attempts,
        ));
        let mut fresh: Vec<OwnedSnapshot> = Vec::with_capacity(snapshots.len());
        for snapshot in snapshots {
            if self.owns_retry_snapshot(&snapshot) {
                continue;
            }
            if let Some(held) = fresh.iter_mut().find(|held| held.key == snapshot.key) {
                if snapshot.revision > held.revision {
                    *held = snapshot;
                }
                continue;
            }
            fresh.push(snapshot);
        }
        if fresh.is_empty() {
            return;
        }
        if let Some(cohort) = self
            .pending
            .iter_mut()
            .find(|cohort| cohort.attempts == attempts && cohort.next_tick == next_tick)
        {
            for snapshot in fresh {
                if let Some(held) = cohort
                    .snapshots
                    .iter_mut()
                    .find(|held| held.key == snapshot.key)
                {
                    if snapshot.revision > held.revision {
                        *held = snapshot;
                    }
                } else {
                    cohort.snapshots.push(snapshot);
                }
            }
            return;
        }
        let id = self.allocate_retry_id();
        self.pending.push(PendingRetry {
            id,
            attempts,
            next_tick,
            snapshots: fresh,
        });
    }
    pub(super) fn owns_retry_snapshot(&self, snapshot: &OwnedSnapshot) -> bool {
        self.pending
            .iter()
            .flat_map(|cohort| &cohort.snapshots)
            .chain(
                self.dispatched
                    .values()
                    .flat_map(|cohort| &cohort.snapshots),
            )
            .any(|held| held.key == snapshot.key && held.revision == snapshot.revision)
    }
    pub(super) fn allocate_retry_id(&mut self) -> u64 {
        loop {
            self.next_retry_id = self.next_retry_id.wrapping_add(1);
            if self.next_retry_id == 0 {
                self.next_retry_id += 1;
            }
            let id = self.next_retry_id;
            if self.dispatched.contains_key(&id)
                || self.pending.iter().any(|cohort| cohort.id == id)
            {
                continue;
            }
            return id;
        }
    }
    /// Tries the original batch before adapting only capacity refusals.
    /// Prefix/suffix moves preserve immutable owners and source order. Any
    /// non-capacity admission refusal returns the whole original selection;
    /// backend identity validation remains per admitted request.
    pub(super) fn submit_prefix(
        &mut self,
        mut request: SaveRequest,
    ) -> Result<(SaveTicket, Vec<OwnedSnapshot>), SubmitSaveError> {
        let mut tail = Vec::new();
        loop {
            match self.store.submit(request) {
                Ok(ticket) => return Ok((ticket, tail)),
                Err(mut refused) => {
                    self.last_error = Some(refused.error);
                    if matches!(refused.error, ServerError::Capacity { .. })
                        && refused.request.snapshots.len() > 1
                    {
                        let middle = refused.request.snapshots.len() / 2;
                        let mut suffix = refused.request.snapshots.split_off(middle);
                        suffix.append(&mut tail);
                        tail = suffix;
                        request = refused.request;
                    } else {
                        refused.request.snapshots.append(&mut tail);
                        return Err(refused);
                    }
                }
            }
        }
    }
    /// Returns every unadmitted fresh owner exactly once, while the admitted
    /// prefix stays correlated with its own ticket and authority flights.
    pub(super) fn submit_fresh(
        &mut self,
        snapshots: Vec<OwnedSnapshot>,
        authority: &mut dyn SaveAuthority,
    ) -> usize {
        if snapshots.is_empty() {
            return 0;
        }
        let count = snapshots.len();
        match self.submit_prefix(SaveRequest { snapshots }) {
            Ok((ticket, tail)) => {
                self.tracked.push(TrackedSubmit {
                    ticket,
                    kind: TrackedKind::Fresh,
                });
                let admitted = count - tail.len();
                for snapshot in tail {
                    authority.return_dirty(snapshot);
                }
                admitted
            }
            Err(refused) => {
                for snapshot in refused.request.snapshots {
                    authority.return_dirty(snapshot);
                }
                0
            }
        }
    }
    /// Splits retry ownership only after an actual prefix admission. The tail
    /// keeps its old deadline/attempt, independently of the dispatched prefix.
    /// A partial admission stops this pass so a tight lane is never spun on.
    pub(super) fn dispatch_retry(&mut self, mut cohort: PendingRetry) -> (usize, bool) {
        let count = cohort.snapshots.len();
        let request = SaveRequest {
            snapshots: cohort.snapshots.clone(),
        };
        match self.submit_prefix(request) {
            Ok((ticket, tail)) => {
                let admitted = count - tail.len();
                let retained = cohort.snapshots.split_off(admitted);
                self.tracked.push(TrackedSubmit {
                    ticket,
                    kind: TrackedKind::Retry {
                        id: cohort.id,
                        attempt: cohort.attempts.saturating_add(1),
                    },
                });
                let attempts = cohort.attempts;
                let next_tick = cohort.next_tick;
                self.dispatched.insert(cohort.id, cohort);
                if retained.is_empty() {
                    (admitted, false)
                } else {
                    let id = self.allocate_retry_id();
                    self.pending.push(PendingRetry {
                        id,
                        attempts,
                        next_tick,
                        snapshots: retained,
                    });
                    (admitted, true)
                }
            }
            Err(_) => {
                // Refusal changes no retry attempt or deadline, and the
                // scheduler keeps the original retained payload allocation.
                self.pending.push(cohort);
                (0, true)
            }
        }
    }
    /// Dispatches due cohorts oldest first. A refused dispatch stops the drain
    /// with the cohort preserved and no attempt advanced; the refusal surfaces
    /// as the latest scheduling error.
    pub(super) fn dispatch_due_retries(&mut self, tick: u64) -> usize {
        let mut due: Vec<(u64, u64)> = self
            .pending
            .iter()
            .filter(|cohort| cohort.next_tick <= tick)
            .map(|cohort| (cohort.next_tick, cohort.id))
            .collect();
        due.sort();
        let mut submitted = 0;
        for (_, id) in due {
            let Some(position) = self.pending.iter().position(|cohort| cohort.id == id) else {
                continue;
            };
            let cohort = self.pending.remove(position);
            let (count, stop) = self.dispatch_retry(cohort);
            submitted += count;
            if stop {
                break;
            }
        }
        submitted
    }
    /// Dispatches every waiting cohort regardless of deadline, oldest first,
    /// for the final flush. A refusal stops with the remainder preserved.
    pub(super) fn dispatch_all_retries(&mut self) -> bool {
        let mut order: Vec<(u64, u64)> = self
            .pending
            .iter()
            .map(|cohort| (cohort.next_tick, cohort.id))
            .collect();
        order.sort();
        let mut submitted = false;
        for (_, id) in order {
            let Some(position) = self.pending.iter().position(|cohort| cohort.id == id) else {
                continue;
            };
            let cohort = self.pending.remove(position);
            let (count, stop) = self.dispatch_retry(cohort);
            submitted |= count > 0;
            if stop {
                break;
            }
        }
        submitted
    }
}
