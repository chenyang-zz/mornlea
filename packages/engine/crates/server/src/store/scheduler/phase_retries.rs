use super::*;

impl<B: DiskBackend> AutosaveScheduler<B> {
    /// Polls every tracked ticket once and applies the ready completions,
    /// counting durable and failed jobs. Returns the first completion error.
    pub(super) fn drain_ready(
        &mut self,
        authority: &mut dyn SaveAuthority,
        tick: u64,
        durable: &mut usize,
        failed: &mut usize,
    ) -> Option<ServerError> {
        let mut ready = Vec::new();
        let mut waiting = Vec::new();
        for tracked in self.tracked.drain(..) {
            match self.store.poll(tracked.ticket) {
                SavePoll::Pending => waiting.push(tracked),
                SavePoll::Completed(completion) => ready.push((tracked, completion)),
            }
        }
        self.tracked = waiting;
        let mut first_error = None;
        for (tracked, completion) in ready {
            if let Some(error) = self.apply_completion(tracked, completion, authority, tick) {
                *failed += 1;
                if first_error.is_none() {
                    first_error = Some(error);
                }
            } else {
                *durable += 1;
            }
        }
        first_error
    }
    /// Whether a waiting retry cohort holds any snapshot of `phase`.
    pub(super) fn pending_in_phase(&self, phase: ShutdownPhase) -> bool {
        self.pending.iter().any(|cohort| {
            cohort
                .snapshots
                .iter()
                .any(|snapshot| flush_phase(&snapshot.key) == phase)
        })
    }
    /// Dispatches, oldest first, the retry cohorts that hold snapshots of
    /// `phase`. A cohort mixing families is split: the other families keep
    /// their attempt and deadline in a new waiting cohort. A refusal stops
    /// with the remainder preserved.
    pub(super) fn dispatch_phase_retries(&mut self, phase: ShutdownPhase) -> bool {
        let mut order: Vec<(u64, u64)> = self
            .pending
            .iter()
            .filter(|cohort| {
                cohort
                    .snapshots
                    .iter()
                    .any(|snapshot| flush_phase(&snapshot.key) == phase)
            })
            .map(|cohort| (cohort.next_tick, cohort.id))
            .collect();
        order.sort();
        let mut submitted = false;
        for (_, id) in order {
            let Some(position) = self.pending.iter().position(|cohort| cohort.id == id) else {
                continue;
            };
            let mut cohort = self.pending.remove(position);
            let (inside, outside): (Vec<_>, Vec<_>) = cohort
                .snapshots
                .drain(..)
                .partition(|snapshot| flush_phase(&snapshot.key) == phase);
            cohort.snapshots = inside;
            if !outside.is_empty() {
                let id = self.allocate_retry_id();
                self.pending.push(PendingRetry {
                    id,
                    attempts: cohort.attempts,
                    next_tick: cohort.next_tick,
                    snapshots: outside,
                });
            }
            let (count, stop) = self.dispatch_retry(cohort);
            submitted |= count > 0;
            if stop {
                break;
            }
        }
        submitted
    }
}
