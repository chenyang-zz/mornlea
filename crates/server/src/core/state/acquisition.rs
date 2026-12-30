use super::*;

impl<'a> TickContext<'a> {
    pub(crate) fn source_inputs(
        &self,
        players: &SourcePlayerBook,
        companions: &SourceCompanionBook,
    ) -> Result<SourceInputs, ServerError> {
        let view = self.read();
        SourceInputs::collect(
            &view,
            players,
            companions,
            |session| self.authority.source_session_radius(session),
            self.authority.trusted_observer_view_facts(),
        )
    }

    pub(crate) fn source_staged_present(&self) -> bool {
        self.authority.acquisition.has_staged()
    }

    pub(crate) fn source_chunk_facts(&self, key: ChunkKey) -> Option<LiveChunkFacts> {
        self.authority.acquisition.facts(key)
    }

    pub(crate) fn replace_source_chunk_wants(
        &mut self,
        wants: BTreeSet<ChunkKey>,
    ) -> Result<(), ServerError> {
        self.authority.replace_chunk_wants(wants)
    }

    pub(crate) fn set_source_completion_wants(&mut self, wants: BTreeSet<ChunkKey>) {
        self.source_completion_wants = Some(wants);
    }

    pub(crate) fn take_source_generation_keys(&mut self) -> Vec<ChunkKey> {
        std::mem::take(&mut self.source_generation_keys)
    }

    pub(crate) fn apply_live_acquisition(&mut self) -> PhaseReport {
        let events = self.authority.acquisition.drain();
        #[cfg(test)]
        let observed_key = events.first().map(|e| match e {
            AcquiredChunkEvent::Load { key, .. } | AcquiredChunkEvent::Generated { key, .. } => {
                *key
            }
        });
        #[cfg(test)]
        let before = observed_key.is_some_and(|key| self.read().ready_chunk(key));
        let mut report = PhaseReport {
            examined: events.len(),
            applied: 0,
            rejected: 0,
            carried: 0,
        };
        let completion_wants = self.source_completion_wants.take();
        let mut installed_keys = Vec::new();
        for event in events {
            if !self.authority.acquisition.settle(&event) {
                report.rejected += 1;
                continue;
            }
            let (key, result) = match event {
                AcquiredChunkEvent::Load { key, result, .. } => (key, result),
                AcquiredChunkEvent::Generated { key, result, .. } => (key, result.map(Some)),
            };
            if let Some(union) = &completion_wants {
                self.authority
                    .acquisition
                    .completion_wanted(key, union.contains(&key));
            }
            match result {
                Ok(None) => {
                    self.authority.acquisition.missing(key);
                    report.applied += 1;
                    if completion_wants
                        .as_ref()
                        .is_some_and(|union| union.contains(&key))
                        && self.source_generation_keys.len() < SOURCE_GENERATION_KEYS_MAX
                    {
                        self.source_generation_keys.push(key);
                    }
                }
                Ok(Some(prepared)) => {
                    let (ready, drops, containers, persisted, rewrite, recovered) =
                        prepared.into_live_parts();
                    self.authority.acquisition.installed(
                        key,
                        ready.revision,
                        persisted,
                        rewrite,
                        recovered,
                        ready.payload_estimate(),
                    );
                    self.register_restored_composters(key, ready.pending_composters());
                    self.ready.insert(key, ready);
                    self.drops.insert(key, drops);
                    self.container_chunks.insert(key, containers);
                    self.support_queue.on_chunk_ready(key);
                    installed_keys.push(key);
                    report.applied += 1;
                }
                Err(error) => {
                    self.authority.acquisition.failed(key, error);
                    report.rejected += 1;
                }
            }
        }
        self.light.on_chunks_installed(
            &self.ready,
            &installed_keys,
            &mut self.authority.light_scratch,
        );
        #[cfg(test)]
        if let Some(key) = observed_key {
            ACQUIRE_AVAILABILITY
                .with(|value| value.set(Some((key, before, self.read().ready_chunk(key)))));
        }
        report
    }

    pub(super) fn preload_ready_chunk_unlit(&mut self, chunk: ReadyChunk) -> ChunkKey {
        let key = chunk.key;
        self.blocks.take_chunk(key);
        self.changed
            .retain(|(changed_key, _), _| *changed_key != key);
        self.support_queue.retain_not_chunk(key);
        self.composter_ready.retain(|(dim, pos), _| {
            *dim != key.dimension || ChunkPos::new(pos.x() >> 4, pos.z() >> 4) != key.pos
        });
        self.dirty_chunks.remove(&key);
        self.drops.insert(
            key,
            DropState::new(
                key,
                chunk
                    .drop_slots()
                    .try_into()
                    .expect("Ready chunks own exactly 32 drop slots"),
            ),
        );
        self.container_chunks.insert(key, chunk.container_state());
        self.register_restored_composters(key, chunk.pending_composters());
        self.ready.insert(key, chunk);
        self.support_queue.on_chunk_ready(key);
        key
    }

    /// Installs already validated compact data; preparation belongs off the tick.
    pub fn preload_ready_chunk(&mut self, chunk: ReadyChunk) {
        let key = self.preload_ready_chunk_unlit(chunk);
        self.light
            .on_chunks_installed(&self.ready, &[key], &mut self.authority.light_scratch);
    }

    fn register_restored_composters(&mut self, key: ChunkKey, positions: &[BlockPos]) {
        if positions.is_empty() {
            return;
        }
        let ready_tick = self
            .authority
            .next_tick
            .saturating_add(crate::rules::world_mutation::COMPOSTER_READY_TICKS);
        for &pos in positions {
            self.composter_ready
                .entry((key.dimension, pos))
                .or_insert(ready_tick);
        }
    }
}
