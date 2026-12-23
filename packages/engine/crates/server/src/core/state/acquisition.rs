use super::*;

impl<'a> TickContext<'a> {
    /// Collects the automatic source owner facts over this context's read
    /// view plus the reducer's moved local books and the authority's real
    /// source session radii.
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

    /// Whether staged acquisition completions wait for the Acquire row.
    pub(crate) fn source_staged_present(&self) -> bool {
        self.authority.acquisition.has_staged()
    }

    /// Current live record facts for one chunk key, if any.
    pub(crate) fn source_chunk_facts(&self, key: ChunkKey) -> Option<LiveChunkFacts> {
        self.authority.acquisition.facts(key)
    }

    /// Replaces the authority's whole want set atomically through the
    /// existing replacement contract.
    pub(crate) fn replace_source_chunk_wants(
        &mut self,
        wants: BTreeSet<ChunkKey>,
    ) -> Result<(), ServerError> {
        self.authority.replace_chunk_wants(wants)
    }

    /// Sets this tick's completion override union; only the source goals
    /// call it, and only when staged completions exist.
    pub(crate) fn set_source_completion_wants(&mut self, wants: BTreeSet<ChunkKey>) {
        self.source_completion_wants = Some(wants);
    }

    /// Takes this tick's freshly missing generation keys.
    pub(crate) fn take_source_generation_keys(&mut self) -> Vec<ChunkKey> {
        std::mem::take(&mut self.source_generation_keys)
    }

    /// Consumes at most sixteen prepared owners at the existing Acquire row.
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
        // The source override is taken once: it adjusts only the completion
        // records' wanted bits, never the whole want set.
        let completion_wants = self.source_completion_wants.take();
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
                    // A wanted missing load under the source override is the
                    // generation lane's fresh candidate; manual missing keeps
                    // its existing behavior with no queued generation.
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
                    self.ready.insert(key, ready);
                    self.drops.insert(key, drops);
                    self.container_chunks.insert(key, containers);
                    report.applied += 1;
                }
                Err(error) => {
                    self.authority.acquisition.failed(key, error);
                    report.rejected += 1;
                }
            }
        }
        #[cfg(test)]
        if let Some(key) = observed_key {
            ACQUIRE_AVAILABILITY
                .with(|value| value.set(Some((key, before, self.read().ready_chunk(key)))));
        }
        report
    }

    /// Installs already validated compact data; preparation belongs off the tick.
    pub fn preload_ready_chunk(&mut self, chunk: ReadyChunk) {
        // Fixture replacement drops only this chunk's sparse owner off tick.
        self.blocks.take_chunk(chunk.key);
        self.changed.retain(|(key, _), _| *key != chunk.key);
        self.support_queue.retain_not_chunk(chunk.key);
        self.dirty_chunks.remove(&chunk.key);
        self.drops.insert(
            chunk.key,
            DropState::new(
                chunk.key,
                chunk
                    .drop_slots()
                    .try_into()
                    .expect("Ready chunks own exactly 32 drop slots"),
            ),
        );
        self.container_chunks
            .insert(chunk.key, chunk.container_state());
        self.ready.insert(chunk.key, chunk);
    }
}
