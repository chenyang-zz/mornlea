use super::*;

impl SourceChunkKind {
    fn phase(self) -> LiveChunkPhase {
        match self {
            Self::Load => LiveChunkPhase::Loading,
            Self::Generate => LiveChunkPhase::Generating,
        }
    }
}

impl AcquisitionState {
    pub(super) fn requests_mut(&mut self, kind: SourceChunkKind) -> &mut ChunkRequests {
        match kind {
            SourceChunkKind::Load => &mut self.loads,
            SourceChunkKind::Generate => &mut self.generations,
        }
    }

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
        capacity(
            Resource::ChunkRequests,
            self.loads.reserved + 1,
            MAX_ATTEMPTS,
        )?;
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
        self.loads.reserved += 1;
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
            self.generations.reserved + 1,
            MAX_ATTEMPTS,
        )?;
        let r = self.records.get_mut(&key).expect("validated record");
        r.facts.phase = LiveChunkPhase::Generating;
        self.generations.reserved += 1;
        Ok(ChunkGenerationReservation {
            key,
            generation: r.facts.generation,
        })
    }

    fn unbound(
        &self,
        key: ChunkKey,
        generation: u64,
        kind: SourceChunkKind,
    ) -> Result<(), ServerError> {
        if self.records.get(&key).is_some_and(|r| {
            r.facts.generation == generation && r.facts.phase == kind.phase() && r.request.is_none()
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
        self.bind(r.key, r.generation, SourceChunkKind::Load, request)
    }

    pub(crate) fn bind_generation(
        &mut self,
        r: ChunkGenerationReservation,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.bind(r.key, r.generation, SourceChunkKind::Generate, request)
    }

    fn bind(
        &mut self,
        key: ChunkKey,
        generation: u64,
        kind: SourceChunkKind,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.unbound(key, generation, kind)?;
        let aliases = &mut self.requests_mut(kind).aliases;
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
        self.abort(r.key, r.generation, SourceChunkKind::Load, error)
    }

    pub(crate) fn abort_generation(
        &mut self,
        r: ChunkGenerationReservation,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.abort(r.key, r.generation, SourceChunkKind::Generate, error)
    }

    fn abort(
        &mut self,
        key: ChunkKey,
        generation: u64,
        kind: SourceChunkKind,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.unbound(key, generation, kind)?;
        self.requests_mut(kind).reserved -= 1;
        self.failed(key, error);
        Ok(())
    }

    pub(super) fn expected(&self, e: &AcquiredChunkEvent) -> bool {
        let (kind, key, generation, request) = e.identity();
        let requests = match kind {
            SourceChunkKind::Load => &self.loads,
            SourceChunkKind::Generate => &self.generations,
        };
        requests.aliases.get(&request) == Some(&(key, generation))
            && self.records.get(&key).is_some_and(|r| {
                r.facts.generation == generation
                    && r.request == Some(request)
                    && r.facts.phase == kind.phase()
            })
    }
}
