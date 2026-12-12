use super::*;

impl SourceGoals {
    /// FIFO admission retains each key once and never resorts older jobs.
    pub(super) fn enqueue(&mut self, key: ChunkKey) {
        if self.pending.len() >= super::super::acquisition::MAX_WANTS_WITH_OBSERVER {
            return;
        }
        if self.queued.insert(key) {
            self.pending.push_back(key);
        }
    }

    /// Removes the front FIFO candidate and its dedup entry.
    pub(super) fn pop_front(&mut self) {
        if let Some(key) = self.pending.pop_front() {
            self.queued.remove(&key);
        }
    }

    /// Drops queued keys the current whole want union no longer names;
    /// started jobs are owned by the driver and never cancelled here.
    pub(super) fn retain_wanted(&mut self) {
        self.queued.retain(|key| self.wanted.contains(key));
        self.pending.retain(|key| self.wanted.contains(key));
    }

    /// Whether one companion owner still wants the given key, for carrying
    /// force after a companion-related typed admission failure.
    pub(super) fn companion_owned(&self, key: &ChunkKey) -> bool {
        self.last_inputs.as_ref().is_some_and(|inputs| {
            inputs.owners.iter().any(|owner| {
                matches!(owner.key, OwnerKey::Companion(_)) && owner_distance(owner, key).is_some()
            })
        })
    }

    /// Before the Acquire row and only when staged completions exist: derive
    /// the current union into the tick-local completion override and capture
    /// the pre-Acquire phase/generation of current companion wanted keys.
    /// Never replaces the whole want set here; that would unload unrelated
    /// Ready chunks before physics runs.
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

    /// After the Acquire row: drain the tick's freshly missing keys without
    /// dirtying subscriptions, and mark force only when a current companion
    /// key newly failed relative to the pre-Acquire facts. An old Failed key
    /// never re-dirties every quiet tick.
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

    /// The sole whole-want reconcile, after CompanionMotion and before the
    /// hostile plan. Reconciles only on force, changed inputs, new companion
    /// ingress failure, or a pending registered scan whose spawn wait column
    /// is absent or Failed; an unchanged saved-restore candidate failure is
    /// quiet. Fresh missing keys queue generation candidates after the
    /// conditional load batch without dirtying anything.
    pub(crate) fn reconcile(
        &mut self,
        context: &mut TickContext<'_>,
        players: &SourcePlayerBook,
        companions: &SourceCompanionBook,
    ) -> Result<SourceInputs, ServerError> {
        let inputs = context.source_inputs(players, companions)?;
        let mut dirty = self.force || self.last_inputs.as_ref() != Some(&inputs);
        if !dirty {
            // Only current pending registered owners drive the spawn retry:
            // a retained scan for an absent, dead, respawning or completed
            // actor never dirties a quiet tick. Point lookups into the
            // reducer's local books, never a historical book-wide scan.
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
            // Only this tick's newly emitted batch sorts by priority; older
            // queued jobs keep their accepted FIFO order.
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
                    // Only absent or Failed records admit a new load;
                    // Loading/Generating/Ready/Unloading records stay owned.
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
            // Missing alone never dirties the pass or retries an unrelated
            // Failed player load: only a still-wanted NeedsGeneration record
            // queues its generation candidate here.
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

    /// After the full reducer and publication: capture the final small
    /// inputs and carry force into the next tick when late actor
    /// death/reset/reactivation changed them after the reconcile snapshot.
    /// The final union only prunes unstarted candidates; the reconcile
    /// captured `wanted` stays so the next tick still compares new keys.
    pub(crate) fn finish_tick(&mut self, state: &AuthorityState) -> Result<(), ServerError> {
        let inputs = state.source_inputs_settled()?;
        self.carry_force(&inputs);
        self.prune_unstarted(&inputs);
        Ok(())
    }

    /// Flags one force reconcile when the final inputs differ from the
    /// post-Actor reconcile snapshot; no second reconcile runs this tick.
    pub(super) fn carry_force(&mut self, inputs: &SourceInputs) {
        if self.last_inputs.as_ref() != Some(inputs) {
            self.force = true;
        }
    }

    /// Prunes unstarted candidates by scalar owner membership only: each
    /// queued key stays when some final owner still wants it through the
    /// exact pending/dimension/square membership rule. A quiet pass never
    /// rebuilds the full view square or whole-want union, and the
    /// reconcile-captured `wanted` stays for the next new-want comparison.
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
