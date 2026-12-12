use super::*;

impl<B: DiskBackend> AutosaveScheduler<B> {
    /// Routes one ready completion through the authority. Chunk kinds convert
    /// uncommitted originals into backoff cohorts; the metadata kind drives
    /// the fixed schedule. Returns the completion error, if any.
    pub(super) fn apply_completion(
        &mut self,
        tracked: TrackedSubmit,
        completion: SaveCompletion,
        authority: &mut dyn SaveAuthority,
        tick: u64,
    ) -> Option<ServerError> {
        match tracked.kind {
            TrackedKind::Metadata { sequence } => {
                let ack = authority.apply_completion(completion);
                let failed = !ack.errors.is_empty();
                let error = ack.errors.first().copied();
                self.apply_metadata_completion(sequence, ack, tick);
                if failed { error } else { None }
            }
            TrackedKind::Fresh => {
                let ack = authority.apply_completion(completion);
                self.absorb_chunk_ack(ack, 1, tick)
            }
            TrackedKind::Retry { id, attempt } => {
                // The dispatched cohort resolves here, success or failure; a
                // failure enqueues a fresh cohort below instead of reviving it.
                self.dispatched.remove(&id);
                let ack = authority.apply_completion(completion);
                self.absorb_chunk_ack(ack, attempt, tick)
            }
        }
    }
    /// Absorbs a chunk acknowledgment: clean acks vanish, failures record and
    /// cohort their uncommitted originals under the failed attempt's backoff.
    pub(super) fn absorb_chunk_ack(
        &mut self,
        ack: AckReport,
        attempt: u32,
        tick: u64,
    ) -> Option<ServerError> {
        if ack.errors.is_empty() && ack.retry.is_empty() {
            return None;
        }
        if let Some(error) = ack.errors.first() {
            self.last_error = Some(*error);
        }
        let error = ack.errors.first().copied();
        self.enqueue_retry(ack.retry, attempt, tick);
        error
    }
    /// Applies the metadata acknowledgment: success commits the sequence and
    /// clears the schedule, failure preserves the frozen target with a bounded
    /// backoff for the next attempt.
    pub(super) fn apply_metadata_completion(
        &mut self,
        sequence: u64,
        ack: AckReport,
        tick: u64,
    ) -> Option<ServerError> {
        self.metadata.in_flight = false;
        if ack.errors.is_empty() {
            self.metadata.committed = self.metadata.committed.max(sequence);
            self.metadata.attempts = 0;
            self.metadata.next_retry = 0;
            self.metadata.pending = false;
            return None;
        }
        self.metadata.attempts = self.metadata.attempts.saturating_add(1);
        self.metadata.pending = true;
        self.metadata.next_retry = tick.saturating_add(retry_delay(
            self.config.retry_base_ticks,
            self.config.retry_max_ticks,
            self.metadata.attempts,
        ));
        let error = ack.errors.first().copied();
        self.last_error = error;
        error
    }
}
