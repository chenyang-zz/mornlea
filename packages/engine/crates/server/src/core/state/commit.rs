use super::*;

impl<'a> TickContext<'a> {
    pub fn read(&self) -> AuthorityReadView<'_> {
        AuthorityReadView {
            acquisition: self
                .authority
                .acquisition
                .enabled()
                .then_some(&self.authority.acquisition),
            tick: self.authority.next_tick,
            world: self.world,
            commands: &[],
            companions: &self.companions,
            interactions: &self.interactions,
            inventories: &self.inventories,
            blocks: &self.blocks,
            ready: &self.ready,
            actors: &self.actors,
            runtimes: &self.runtimes,
            mining: &self.mining,
            pre_step: &self.pre_step,
            environment: self.environment.as_ref(),
            containers: &self.containers,
            container_chunks: &self.container_chunks,
            viewers: &self.viewers,
            drops: &self.drops,
            projectiles: &self.projectiles,
            damage_intents: &self.damage_intents,
            metadata: &self.authority.metadata,
            observation_trace: None,
        }
    }

    /// Returns the complete net set for the reducer's full replacement commit.
    pub fn viewer_leases(&self) -> BTreeMap<SessionKey, ViewLease> {
        self.viewers.clone()
    }

    /// Clones and finalizes a detached replay or harness observation.
    /// Production uses `commit_carried` to return ownership without a census.
    pub fn resident_snapshot(&self) -> ResidentTickState {
        let mut ready = self.ready.clone();
        let mut drops = self.drops.clone();
        let mut container_chunks = self.container_chunks.clone();
        // Commit revision metadata once without expanding compact storage.
        // Reset markers on the carried copies so a no-op next tick stays clean.
        for (key, chunk) in &mut ready {
            chunk.finish_tick(
                drops.get(key).is_some_and(|state| state.dirty)
                    || container_chunks.get(key).is_some_and(|state| state.dirty),
            );
            if let Some(state) = drops.get_mut(key) {
                state.dirty = false;
            }
            if let Some(state) = container_chunks.get_mut(key) {
                state.finish_tick(chunk.revision);
            }
        }
        ResidentTickState {
            actors: self.actors.clone(),
            player_slots: self.player_slots.clone(),
            runtimes: self.runtimes.clone(),
            inventories: self.inventories.clone(),
            mining: self.mining.clone(),
            projectiles: self.projectiles.clone(),
            environment: self.environment.clone(),
            sleep_record: Some(self.sleep_record.clone()),
            sleeping: self.sleeping.clone(),
            blocks: self.blocks.clone(),
            ready,
            drops,
            containers: self.containers.clone(),
            container_chunks,
            dirty_chunks: BTreeSet::new(),
            support_queue: self.support_queue.clone(),
        }
    }

    /// Finalizes only accepted dirty keys before returning the exclusive loan.
    /// Explicit commit preserves the reducer's successful Some sleep record.
    pub(crate) fn commit_carried(&mut self) {
        if self.resident_loan.is_none() {
            return;
        }
        for key in &self.dirty_chunks {
            let Some(chunk) = self.ready.get_mut(key) else {
                continue;
            };
            chunk.finish_tick(
                self.drops.get(key).is_some_and(|state| state.dirty)
                    || self
                        .container_chunks
                        .get(key)
                        .is_some_and(|state| state.dirty),
            );
            if let Some(state) = self.drops.get_mut(key) {
                state.dirty = false;
            }
            if let Some(state) = self.container_chunks.get_mut(key) {
                state.finish_tick(chunk.revision);
            }
        }
        for key in &self.dirty_chunks {
            if let Some(chunk) = self.ready.get(key) {
                self.authority.acquisition.committed(
                    *key,
                    chunk.generation,
                    chunk.revision,
                    chunk.payload_estimate(),
                );
            }
        }
        self.dirty_chunks.clear();
        self.return_carried(true);
    }

    /// Ownership recovery performs no finalization or provider work. Accepted
    /// writes and dirty identity survive abandonment for a later successful tick.
    fn return_carried(&mut self, committed: bool) {
        let Some(original_sleep) = self.resident_loan.take() else {
            return;
        };
        let sleep_record = if committed || original_sleep || self.sleep_record_touched {
            Some(std::mem::replace(
                &mut self.sleep_record,
                SleepState {
                    beds: Vec::new(),
                    day_phase_offset: 0,
                    pending_offset: None,
                },
            ))
        } else {
            None
        };
        self.authority.residents = ResidentTickState {
            actors: std::mem::take(&mut self.actors),
            player_slots: std::mem::take(&mut self.player_slots),
            runtimes: std::mem::take(&mut self.runtimes),
            inventories: std::mem::take(&mut self.inventories),
            mining: std::mem::take(&mut self.mining),
            projectiles: std::mem::take(&mut self.projectiles),
            environment: std::mem::take(&mut self.environment),
            sleeping: std::mem::take(&mut self.sleeping),
            blocks: std::mem::take(&mut self.blocks),
            ready: std::mem::take(&mut self.ready),
            drops: std::mem::take(&mut self.drops),
            containers: std::mem::take(&mut self.containers),
            container_chunks: std::mem::take(&mut self.container_chunks),
            dirty_chunks: std::mem::take(&mut self.dirty_chunks),
            support_queue: std::mem::take(&mut self.support_queue),
            sleep_record,
        };
    }
}

impl Drop for TickContext<'_> {
    fn drop(&mut self) {
        self.return_carried(false);
        // The resident borrow ends here, on commit, abandonment or unwind.
        self.authority.tick_running = false;
    }
}
