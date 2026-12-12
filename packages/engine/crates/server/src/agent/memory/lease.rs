use super::*;

impl MemoryOwner {
    /// Failed reclamation remains charged without replaying its settlement.
    pub(super) fn reap_retirements(&mut self) {
        let deadline = Deadline::at(self.clock.monotonic());
        self.pending_retirements
            .retain(|id| self.agent.cancel(*id, deadline).is_err());
    }

    pub(super) fn retire_request(&mut self, id: AgentRequestId) {
        if self
            .agent
            .cancel(id, Deadline::at(self.clock.monotonic()))
            .is_err()
        {
            self.pending_retirements.insert(id);
        }
    }

    pub(super) fn check_business_capacity(&self) -> Result<(), ServerError> {
        let owned = self.commits.len()
            + self.reconciles.len()
            + self.deletes.len()
            + self.pending_retirements.len();
        if owned >= 64 {
            return Err(ServerError::Capacity {
                resource: Resource::AgentRuns,
                limit: 64,
                observed: 65,
            });
        }
        Ok(())
    }

    /// Replaces the lease after acquire or reacquire; in-flight RPCs keep
    /// their frozen request lease and bind on their own identities.
    pub fn set_lease(&mut self, lease: LeaseId) {
        self.lease = Some(lease);
    }

    /// Adopts reservations and their still-owned request identities from the
    /// tick planner. Validation completes before any entry is inserted.
    pub(crate) fn adopt_reservations(
        &mut self,
        entries: Vec<(CommitReservation, Option<AgentRequestId>)>,
    ) -> Result<(), ServerError> {
        let mut seen = BTreeSet::new();
        for (reservation, _request_id) in &entries {
            if !Self::valid_authority_proposal(reservation)
                || !seen.insert(reservation.companion)
                || self.reservations.contains_key(&reservation.companion)
                || self.commits.contains_key(&reservation.companion)
            {
                return Err(ServerError::InvalidInput {
                    field: "memory_reservation_handoff",
                });
            }
        }
        for (reservation, request_id) in entries {
            let companion = reservation.companion;
            self.reservations.insert(companion, reservation);
            if let Some(request_id) = request_id {
                self.commits
                    .insert(companion, CommitInflight { request_id });
            }
        }
        Ok(())
    }

    /// Current shutdown attempt index, zero before the first attempt.
    pub fn attempt(&self) -> u64 {
        self.attempt
    }

    /// Fresh context deadline of the current shutdown attempt, if any.
    pub fn attempt_deadline(&self) -> Option<Deadline> {
        self.attempt_deadline
    }

    /// Working mirror for the companion, if seeded.
    pub fn mirror(&self, companion: CompanionId) -> Option<&MemoryMirror> {
        self.mirrors.get(&companion)
    }

    /// Seeds the working mirror from the tick-side durable lifecycle.
    pub fn set_mirror(&mut self, companion: CompanionId, mirror: MemoryMirror) {
        self.mirrors.insert(companion, mirror);
    }

    /// Pending terminal reservation for the companion, if any.
    pub fn reservation(&self, companion: CompanionId) -> Option<&CommitReservation> {
        self.reservations.get(&companion)
    }

    /// Whether the companion converged with the service.
    pub fn is_ready(&self, companion: CompanionId) -> bool {
        self.ready.get(&companion).copied().unwrap_or(false)
    }

    /// Retry attempts recorded for the companion.
    pub fn retry_attempts(&self, companion: CompanionId) -> u32 {
        self.retries
            .get(&companion)
            .copied()
            .unwrap_or_default()
            .attempts
    }

    /// Retry wait in ticks still armed for the companion.
    pub fn retry_wait(&self, companion: CompanionId) -> u64 {
        self.retries
            .get(&companion)
            .copied()
            .unwrap_or_default()
            .wait_ticks
    }

    /// Advances one tick: armed reconcile waits count down toward dispatch.
    pub fn tick(&mut self) {
        for retry in self.retries.values_mut() {
            retry.wait_ticks = retry.wait_ticks.saturating_sub(1);
        }
    }
}
