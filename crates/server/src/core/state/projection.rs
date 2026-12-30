use super::*;

impl<'a> TickContext<'a> {
    /// Snapshots committed changed cells in deterministic chunk/index order.
    pub fn changed_blocks(&self) -> Vec<BlockObservation> {
        self.changed.values().copied().collect()
    }

    pub(crate) fn has_pending_support_work(&self) -> bool {
        !self.changed.is_empty() || self.support_queue.has_ready_work()
    }

    pub(crate) fn take_support_queue(&mut self) -> SupportQueue {
        std::mem::take(&mut self.support_queue)
    }

    pub(crate) fn restore_support_queue(&mut self, queue: SupportQueue) {
        self.support_queue = queue;
    }

    pub(crate) fn take_composter_ready(&mut self) -> BTreeMap<(Dimension, BlockPos), u64> {
        std::mem::take(&mut self.composter_ready)
    }

    pub(crate) fn restore_composter_ready(&mut self, ready: BTreeMap<(Dimension, BlockPos), u64>) {
        self.composter_ready = ready;
    }

    pub(crate) fn composter_ready_mut(&mut self) -> &mut BTreeMap<(Dimension, BlockPos), u64> {
        &mut self.composter_ready
    }

    pub(crate) fn changed_block_coords(&self) -> impl Iterator<Item = (Dimension, BlockPos)> + '_ {
        self.changed
            .values()
            .map(|observed| (observed.key.dimension, observed.pos))
    }

    pub(crate) fn record_resync(&mut self, entry: (SessionKey, Dimension, domain::ChunkPos)) {
        self.outcome.resyncs.push(entry);
    }

    pub(crate) fn record_passive_quiet_removal(&mut self, id: PassiveId) {
        self.outcome.quiet_passive_removals.insert(id);
    }

    pub(crate) fn record_passive_snow_owned(&mut self, id: PassiveId) -> Result<(), ServerError> {
        if self
            .passive_snow_owned
            .iter()
            .any(|slot| slot.is_some_and(|held| held == id))
        {
            return Ok(());
        }
        let Some(free) = self
            .passive_snow_owned
            .iter_mut()
            .find(|slot| slot.is_none())
        else {
            return Err(ServerError::Internal {
                invariant: "passive snow ownership capacity",
            });
        };
        *free = Some(id);
        Ok(())
    }

    pub(crate) fn passive_snow_owned(&self, id: PassiveId) -> bool {
        self.passive_snow_owned
            .iter()
            .any(|slot| slot.is_some_and(|held| held == id))
    }

    pub(crate) fn capture_publication_outcome(&mut self) -> TickOutcome {
        let mut batches: BTreeMap<ChunkKey, Vec<BlockChange>> = BTreeMap::new();
        for observed in self.changed.values() {
            if let Ok(change) = BlockChange::try_new(observed.pos, observed.block) {
                batches.entry(observed.key).or_default().push(change);
            }
        }
        for key in &self.dirty_chunks {
            batches.entry(*key).or_default();
        }
        let mut block_batches = Vec::with_capacity(batches.len());
        for (key, changes) in batches {
            let Some(chunk) = self.ready.get(&key) else {
                continue;
            };
            let slots_dirty = self.drops.get(&key).is_some_and(|state| state.dirty)
                || self
                    .container_chunks
                    .get(&key)
                    .is_some_and(|state| state.dirty);
            let base = chunk.revision;
            let new = chunk.pending_revision(slots_dirty);
            if new == base {
                continue;
            }
            block_batches.push((key, base, new, changes));
        }
        self.outcome.block_batches = block_batches;
        std::mem::take(&mut self.outcome)
    }

    pub(crate) fn retain_publication_inputs(&mut self, inputs: SourceInputs) {
        self.outcome.source_inputs = Some(inputs);
    }

    pub(crate) fn record_inventory_publication_dirty(&mut self, session: SessionKey) {
        self.outcome.inventory_dirty.insert(session);
    }

    pub(crate) fn record_crafting_command_publication_dirty(&mut self, session: SessionKey) {
        self.record_inventory_publication_dirty(session);
        self.record_crafting_publication_dirty(session);
    }

    pub(crate) fn record_crafting_publication_dirty(&mut self, session: SessionKey) {
        self.outcome.crafting_dirty.insert(session);
    }
}
