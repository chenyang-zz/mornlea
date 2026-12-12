use super::*;

impl<'a> TickContext<'a> {
    /// Snapshots only committed changed cells; support passes each take their
    /// own snapshot so their writes cannot recursively extend that pass.
    pub fn changed_blocks(&self) -> Vec<BlockObservation> {
        self.changed.values().copied().collect()
    }

    /// Records one provider resync request from the command intake.
    pub(crate) fn record_resync(&mut self, entry: (SessionKey, Dimension, domain::ChunkPos)) {
        self.resync_lane.push(entry);
    }

    /// Records one quiet passive removal after the movement rule's fall-out
    /// termination stages successfully. Only that branch calls this; death
    /// settlement leaves the lane untouched so its removals keep the died
    /// reason. The marker is tick-local: the outcome capture drains it and
    /// the context owns no cross-tick retention.
    pub(crate) fn record_passive_quiet_removal(&mut self, id: PassiveId) {
        self.quiet_passive_removals.insert(id);
    }

    /// Records one resident passive as owned by the retained Snow book for
    /// this tick's legacy collection exclusion. A deduplicated id is a no-op;
    /// a full lane refuses instead of dropping the resident silently.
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

    /// Whether the retained passive Snow producer owns this identity this
    /// tick; the legacy collector skips exactly these residents.
    pub(crate) fn passive_snow_owned(&self, id: PassiveId) -> bool {
        self.passive_snow_owned
            .iter()
            .any(|slot| slot.is_some_and(|held| held == id))
    }

    /// Captures the publication projection's tick inputs before the carried
    /// commit: block batches grouped per Ready chunk whose revision advances
    /// this tick, plus the dispatch resync lane. The base revision is the
    /// pre-commit committed revision and the new one includes this tick's
    /// accepted work, exactly the transition the commit finalizes. A chunk
    /// whose physical slots advanced without block changes emits one empty
    /// barrier, preserving the next block delta's contiguous revision base.
    /// Counter-only drop aging stays outside the dirty key index.
    pub(crate) fn capture_publication_outcome(&mut self) -> TickOutcome {
        let mut batches: BTreeMap<ChunkKey, Vec<BlockChange>> = BTreeMap::new();
        for observed in self.changed_blocks() {
            // Unregistered fixture cells cannot cross the checked boundary;
            // skipping the cell keeps the tick alive while the batch stays a
            // prefix of the committed work.
            if let Ok(change) = BlockChange::try_new(observed.pos, observed.block) {
                batches.entry(observed.key).or_default().push(change);
            }
        }
        // The same accepted dirty index covers blocks, drops and containers.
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
        TickOutcome {
            source_inputs: self.source_publication_inputs.take(),
            block_batches,
            resyncs: std::mem::take(&mut self.resync_lane),
            quiet_passive_removals: std::mem::take(&mut self.quiet_passive_removals),
            inventory_dirty: std::mem::take(&mut self.inventory_publication_dirty),
            crafting_dirty: std::mem::take(&mut self.crafting_publication_dirty),
        }
    }

    /// The serial reducer supplies one mid-tick capture, never settled replacement facts.
    pub(crate) fn retain_publication_inputs(&mut self, inputs: SourceInputs) {
        self.source_publication_inputs = Some(inputs);
    }

    /// Records accepted inventory intent only after successful owner settlement.
    /// Equal final records still publish after accepted swaps or exchanges; a
    /// refusal or arbitrary session cannot manufacture owner publication.
    pub(crate) fn record_inventory_publication_dirty(&mut self, session: SessionKey) {
        self.inventory_publication_dirty.insert(session);
    }

    /// Records one session's accepted crafting-command publication intent.
    /// An accepted crafting move or take settles into the owner inventory
    /// record and the private grid, so this marks both lanes at once; only
    /// the crafting command provider calls it, after its whole-record patch
    /// staged.
    pub(crate) fn record_crafting_command_publication_dirty(&mut self, session: SessionKey) {
        self.record_inventory_publication_dirty(session);
        self.record_crafting_publication_dirty(session);
    }

    /// Marks a successfully opened grid without dirtying the inventory wire lane.
    pub(crate) fn record_crafting_publication_dirty(&mut self, session: SessionKey) {
        self.crafting_publication_dirty.insert(session);
    }
}
