use super::*;

impl SourceGoals {
    pub(super) fn enqueue(&mut self, key: ChunkKey) {
        if self.pending.len() >= super::super::acquisition::MAX_WANTS_WITH_OBSERVER {
            return;
        }
        if self.queued.insert(key) {
            self.pending.push_back(key);
        }
    }

    pub(super) fn remove_at(&mut self, index: usize) {
        if let Some(key) = self.pending.remove(index) {
            self.queued.remove(&key);
        }
    }

    pub(super) fn retain_wanted(&mut self) {
        self.queued.retain(|key| self.wanted.contains(key));
        self.pending.retain(|key| self.wanted.contains(key));
    }

    pub(super) fn companion_owned(&self, key: &ChunkKey) -> bool {
        self.last_inputs.as_ref().is_some_and(|inputs| {
            inputs.owners.iter().any(|owner| {
                matches!(owner.key, OwnerKey::Companion(_)) && owner_distance(owner, key).is_some()
            })
        })
    }

    pub(crate) fn before_acquire(
        &mut self,
        context: &mut TickContext<'_>,
        players: &SourcePlayerBook,
        companions: &SourceCompanionBook,
    ) -> Result<(), ServerError> {
        self.prior_companion_facts.clear();
        if !context.source_staged_present() {
            return Ok(());
        }
        let inputs = context.source_inputs(players, companions)?;
        let union = inputs.wanted()?;
        for key in inputs.companion_keys()? {
            if self.prior_companion_facts.len() >= MAX_COMPANION_FACTS {
                break;
            }
            if let Some(facts) = context.source_chunk_facts(key) {
                self.prior_companion_facts
                    .insert(key, (facts.phase, facts.generation));
            }
        }
        context.set_source_completion_wants(union);
        Ok(())
    }

    pub(crate) fn after_acquire(
        &mut self,
        context: &mut TickContext<'_>,
    ) -> Result<(), ServerError> {
        for key in context.take_source_generation_keys() {
            if self.fresh_missing.len() < MAX_FRESH_MISSING && !self.fresh_missing.contains(&key) {
                self.fresh_missing.push(key);
            }
        }
        let prior = std::mem::take(&mut self.prior_companion_facts);
        for (key, (phase, generation)) in prior {
            if let Some(facts) = context.source_chunk_facts(key)
                && facts.phase == LiveChunkPhase::Failed
                && (phase != LiveChunkPhase::Failed || facts.generation != generation)
            {
                self.force = true;
            }
        }
        Ok(())
    }

    pub(crate) fn reconcile(
        &mut self,
        context: &mut TickContext<'_>,
        players: &SourcePlayerBook,
        companions: &SourceCompanionBook,
    ) -> Result<SourceInputs, ServerError> {
        let inputs = context.source_inputs(players, companions)?;
        let mut dirty = self.force || self.last_inputs.as_ref() != Some(&inputs);
        if !dirty {
            dirty = inputs
                .owners
                .iter()
                .filter(|owner| !owner.active)
                .any(|owner| {
                    let scan = match owner.key {
                        OwnerKey::Player(session) => {
                            players.entries.get(&session).map(|entry| &entry.restore)
                        }
                        OwnerKey::Companion(id) => companions.entries.get(&id),
                        OwnerKey::Observer => None,
                    };
                    scan.and_then(|scan| scan.spawn_wait_key())
                        .is_some_and(|key| {
                            context
                                .source_chunk_facts(key)
                                .is_none_or(|facts| facts.phase == LiveChunkPhase::Failed)
                        })
                });
        }
        if dirty {
            let next_union = inputs.wanted()?;
            let selected: BTreeSet<ChunkKey> = next_union
                .iter()
                .copied()
                .filter(|key| {
                    !self.wanted.contains(key)
                        || context
                            .source_chunk_facts(*key)
                            .is_some_and(|facts| facts.phase == LiveChunkPhase::Failed)
                })
                .collect();
            context.replace_source_chunk_wants(next_union.clone())?;
            self.wanted = next_union;
            self.retain_wanted();
            for key in select_by_priority(&inputs, &selected) {
                if self.pending.len() >= super::super::acquisition::MAX_WANTS_WITH_OBSERVER {
                    break;
                }
                if self.queued.contains(&key) {
                    continue;
                }
                match context.source_chunk_facts(key).map(|facts| facts.phase) {
                    None | Some(LiveChunkPhase::Failed) => self.enqueue(key),
                    _ => (),
                }
            }
            self.last_inputs = Some(inputs.clone());
            self.force = false;
        }
        for key in std::mem::take(&mut self.fresh_missing) {
            if self.pending.len() >= super::super::acquisition::MAX_WANTS_WITH_OBSERVER {
                break;
            }
            if self.queued.contains(&key) || !self.wanted.contains(&key) {
                continue;
            }
            if context
                .source_chunk_facts(key)
                .is_some_and(|facts| facts.phase == LiveChunkPhase::NeedsGeneration)
            {
                self.enqueue(key);
            }
        }
        Ok(inputs)
    }

    pub(crate) fn finish_tick(&mut self, state: &AuthorityState) -> Result<(), ServerError> {
        let inputs = state.source_inputs_settled()?;
        self.carry_force(&inputs);
        self.prune_unstarted(&inputs);
        Ok(())
    }

    pub(super) fn carry_force(&mut self, inputs: &SourceInputs) {
        if self.last_inputs.as_ref() != Some(inputs) {
            self.force = true;
        }
    }

    pub(super) fn prune_unstarted(&mut self, inputs: &SourceInputs) {
        let owners = &inputs.owners;
        self.queued.retain(|key| {
            owners
                .iter()
                .any(|owner| owner_distance(owner, key).is_some())
        });
        self.pending.retain(|key| self.queued.contains(key));
    }
}
