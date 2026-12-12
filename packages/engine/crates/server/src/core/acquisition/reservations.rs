use super::*;

impl AcquisitionState {
    pub(crate) fn reserve_load(
        &mut self,
        key: ChunkKey,
    ) -> Result<ChunkLoadReservation, ServerError> {
        if !self.wants.contains(&key)
            || self
                .records
                .get(&key)
                .is_some_and(|r| r.facts.phase != LiveChunkPhase::Failed)
        {
            return Err(invalid("chunk_reservation"));
        }
        capacity(Resource::ChunkRequests, self.load_count + 1, MAX_ATTEMPTS)?;
        capacity(
            Resource::ResidentChunks,
            self.records.len() + usize::from(!self.records.contains_key(&key)),
            MAX_WANTS.max(self.wants.len()) + MAX_STAGED,
        )?;
        let generation = self
            .last_generation
            .checked_add(1)
            .ok_or(invalid("chunk_generation"))?;
        self.records.insert(
            key,
            Record {
                facts: LiveChunkFacts {
                    generation,
                    revision: 0,
                    persisted_revision: 0,
                    needs_rewrite: false,
                    recovered: false,
                    wanted: true,
                    phase: LiveChunkPhase::Loading,
                },
                request: None,
                error: None,
                estimate: None,
            },
        );
        self.last_generation = generation;
        self.load_count += 1;
        Ok(ChunkLoadReservation { key, generation })
    }

    pub(crate) fn reserve_generation(
        &mut self,
        key: ChunkKey,
    ) -> Result<ChunkGenerationReservation, ServerError> {
        let r = self.records.get(&key).ok_or(invalid("chunk_reservation"))?;
        if !r.facts.wanted || r.facts.phase != LiveChunkPhase::NeedsGeneration {
            return Err(invalid("chunk_reservation"));
        }
        capacity(
            Resource::ChunkRequests,
            self.generation_count + 1,
            MAX_ATTEMPTS,
        )?;
        let r = self.records.get_mut(&key).expect("validated record");
        r.facts.phase = LiveChunkPhase::Generating;
        self.generation_count += 1;
        Ok(ChunkGenerationReservation {
            key,
            generation: r.facts.generation,
        })
    }

    pub(super) fn unbound(
        &self,
        key: ChunkKey,
        generation: u64,
        generated: bool,
    ) -> Result<(), ServerError> {
        let phase = if generated {
            LiveChunkPhase::Generating
        } else {
            LiveChunkPhase::Loading
        };
        if self.records.get(&key).is_some_and(|r| {
            r.facts.generation == generation && r.facts.phase == phase && r.request.is_none()
        }) {
            Ok(())
        } else {
            Err(invalid("chunk_reservation"))
        }
    }

    pub(crate) fn bind_load(
        &mut self,
        r: ChunkLoadReservation,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.bind(r.key, r.generation, false, request)
    }

    pub(crate) fn bind_generation(
        &mut self,
        r: ChunkGenerationReservation,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.bind(r.key, r.generation, true, request)
    }

    fn bind(
        &mut self,
        key: ChunkKey,
        generation: u64,
        generated: bool,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.unbound(key, generation, generated)?;
        let aliases = if generated {
            &mut self.generations
        } else {
            &mut self.loads
        };
        if aliases.contains_key(&request) {
            return Err(invalid("chunk_request_identity"));
        }
        aliases.insert(request, (key, generation));
        self.records
            .get_mut(&key)
            .expect("validated record")
            .request = Some(request);
        Ok(())
    }

    pub(crate) fn abort_load(
        &mut self,
        r: ChunkLoadReservation,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.abort(r.key, r.generation, false, error)
    }

    pub(crate) fn abort_generation(
        &mut self,
        r: ChunkGenerationReservation,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.abort(r.key, r.generation, true, error)
    }

    fn abort(
        &mut self,
        key: ChunkKey,
        generation: u64,
        generated: bool,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.unbound(key, generation, generated)?;
        if generated {
            self.generation_count -= 1;
        } else {
            self.load_count -= 1;
        }
        self.failed(key, error);
        Ok(())
    }

    pub(super) fn expected(&self, e: &AcquiredChunkEvent) -> bool {
        let (generated, key, generation, request) = e.identity();
        let aliases = if generated {
            &self.generations
        } else {
            &self.loads
        };
        aliases.get(&request) == Some(&(key, generation))
            && self.records.get(&key).is_some_and(|r| {
                r.facts.generation == generation
                    && r.request == Some(request)
                    && r.facts.phase
                        == if generated {
                            LiveChunkPhase::Generating
                        } else {
                            LiveChunkPhase::Loading
                        }
            })
    }
}
