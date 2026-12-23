use super::*;

impl AuthorityState {
    /// Starts managed acquisition only on an empty world; actor state may exist.
    pub fn enable_live_chunks(&mut self) -> Result<(), ServerError> {
        if self.acquisition.enabled() {
            return Ok(());
        }
        if self.phase != ServerPhase::Running
            || !self.residents.blocks.is_empty()
            || !self.residents.ready.is_empty()
            || !self.residents.drops.is_empty()
            || !self.residents.containers.is_empty()
            || !self.residents.container_chunks.is_empty()
            || !self.residents.dirty_chunks.is_empty()
            || !self.residents.support_queue.is_empty()
            || !self.chunk_results.is_empty()
            || !self.dirty.is_empty()
            || !self.in_flight.is_empty()
        {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        self.acquisition.enable();
        Ok(())
    }

    pub(super) fn require_live_chunks(&self, running: bool) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if !self.acquisition.enabled()
            || self.phase == ServerPhase::Closed
            || (running && self.phase != ServerPhase::Running)
        {
            Err(ServerError::InvalidState { phase: self.phase })
        } else {
            Ok(())
        }
    }

    /// Transfers clean unwanted bodies; admission is separate from CPU disposal.
    pub fn retire_unwanted_chunks(
        &mut self,
        port: &mut dyn super::super::chunk_retirement::ChunkRetirementPort,
        max_chunks: usize,
    ) -> Result<ChunkRetirementReport, ServerError> {
        use super::super::chunk_retirement::{MAX_CHUNK_RETIREMENTS, RetiredChunk};
        self.require_live_chunks(false)?;
        if !self.residents.dirty_chunks.is_empty() {
            return Err(ServerError::Internal {
                invariant: "uncommitted chunk retirement",
            });
        }
        if !self.residents.containers.is_empty() {
            return Err(ServerError::Internal {
                invariant: "managed sparse containers",
            });
        }
        let mut report = ChunkRetirementReport::default();
        for _ in 0..max_chunks.min(MAX_CHUNK_RETIREMENTS) {
            if port.occupied() >= MAX_CHUNK_RETIREMENTS {
                break;
            }
            let Some((key, generation)) = self.acquisition.next_retirement() else {
                break;
            };
            if !self
                .residents
                .ready
                .get(&key)
                .is_some_and(|r| r.key == key && r.generation == generation)
                || !self.residents.drops.contains_key(&key)
                || !self.residents.container_chunks.contains_key(&key)
            {
                report.first_error = Some(ServerError::Internal {
                    invariant: "managed chunk ownership",
                });
                break;
            }
            // Keep scalar eligibility intact until admission accepts all owners.
            let owner = RetiredChunk::new(
                self.residents
                    .ready
                    .remove(&key)
                    .expect("validated Ready owner"),
                self.residents
                    .drops
                    .remove(&key)
                    .expect("validated drop owner"),
                self.residents
                    .container_chunks
                    .remove(&key)
                    .expect("validated container owner"),
                self.residents.blocks.take_chunk(key),
            );
            match port.submit(owner) {
                Ok(()) => {
                    self.residents.support_queue.retain_not_chunk(key);
                    self.acquisition.retired(key, generation);
                    report.retired += 1;
                }
                Err(rejected) => {
                    // The port returns the same complete body, including tree nodes.
                    let (ready, drops, containers, observations) = rejected.owner.into_parts();
                    self.residents.ready.insert(key, ready);
                    self.residents.drops.insert(key, drops);
                    self.residents.container_chunks.insert(key, containers);
                    if let Some(owner) = observations {
                        self.residents.blocks.restore_chunk(key, owner);
                    }
                    report.first_error = Some(rejected.error);
                    break;
                }
            }
        }
        Ok(report)
    }

    pub fn replace_chunk_wants(&mut self, wants: BTreeSet<ChunkKey>) -> Result<(), ServerError> {
        self.require_live_chunks(true)?;
        if self.trusted_observers.is_empty() {
            self.acquisition.replace_wants(wants)
        } else {
            self.acquisition.replace_observer_wants(wants)
        }
    }

    pub fn live_chunk_facts(&self, key: ChunkKey) -> Option<LiveChunkFacts> {
        self.acquisition.facts(key)
    }

    pub fn live_chunk_error(&self, key: ChunkKey) -> Option<&ServerError> {
        self.acquisition.error(key)
    }

    pub fn reserve_chunk_load(
        &mut self,
        key: ChunkKey,
    ) -> Result<ChunkLoadReservation, ServerError> {
        self.require_live_chunks(true)?;
        self.acquisition.reserve_load(key)
    }

    pub fn bind_chunk_load(
        &mut self,
        r: ChunkLoadReservation,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.bind_load(r, request)
    }

    pub fn abort_chunk_load(
        &mut self,
        r: ChunkLoadReservation,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.abort_load(r, error)
    }

    pub fn reserve_chunk_generation(
        &mut self,
        key: ChunkKey,
    ) -> Result<ChunkGenerationReservation, ServerError> {
        self.require_live_chunks(true)?;
        self.acquisition.reserve_generation(key)
    }

    pub fn bind_chunk_generation(
        &mut self,
        r: ChunkGenerationReservation,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.bind_generation(r, request)
    }

    pub fn abort_chunk_generation(
        &mut self,
        r: ChunkGenerationReservation,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.abort_generation(r, error)
    }

    // Return the whole refused event; its prepared owner must never be cloned.
    #[allow(clippy::result_large_err)]
    pub fn offer_acquired(
        &mut self,
        event: AcquiredChunkEvent,
    ) -> Result<(), RejectedAcquiredChunk> {
        if let Err(error) = self.require_live_chunks(false) {
            return Err(RejectedAcquiredChunk { error, event });
        }
        self.acquisition.offer(event)
    }

    // Refusal returns the original owned chunk result, including in managed
    // mode; the mailbox never stores or copies a rejected record.
    #[allow(clippy::result_large_err)]
    pub fn admit_chunk(&mut self, result: ChunkResult) -> Result<(), ChunkResult> {
        if self.acquisition.enabled() {
            return Err(result);
        }
        if self.cancelled_chunks.remove(&result.request) {
            // The tombstone rejects exactly one late completion. The consumed
            // request stays recorded so one further repeat classifies as a
            // duplicate instead of entering the queue.
            self.chunk_cancel_discards += 1;
            self.chunk_consumed_cancels.insert(result.request);
            return Ok(());
        }
        if self
            .chunk_results
            .iter()
            .any(|queued| queued.request == result.request)
            || self.chunk_consumed_cancels.contains(&result.request)
        {
            // A repeated completion for an already-queued or already-discarded
            // request is silently discarded; ownership is released here.
            self.chunk_duplicate_discards += 1;
            return Ok(());
        }
        if self.chunk_results.len() >= self.limits.ready_chunk_results() {
            return Err(result);
        }
        self.chunk_results.push(result);
        Ok(())
    }

    pub fn drain_chunks(&mut self, max: usize) -> Vec<ChunkResult> {
        let count = max.min(self.chunk_results.len());
        self.chunk_results.drain(..count).collect()
    }

    pub fn cancel_chunk(&mut self, request: ChunkRequestId) {
        if self.acquisition.enabled() {
            return;
        }
        self.chunk_results
            .retain(|result| result.request != request);
        self.cancelled_chunks.insert(request);
    }

    /// Counted chunk-result discards: completions rejected by a cancellation
    /// tombstone first, repeats second. Neither is ever installed.
    pub fn chunk_discard_counts(&self) -> (usize, usize) {
        (self.chunk_cancel_discards, self.chunk_duplicate_discards)
    }
}
