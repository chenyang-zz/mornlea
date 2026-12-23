use super::*;

impl<'a> TickContext<'a> {
    pub fn stage(&mut self, effect: RuleEffect) -> Result<(), RuleReject> {
        let pending = self.rehearse(&effect)?;
        self.apply_effect(effect)?;
        self.dirty_chunks.extend(
            pending
                .drops
                .iter()
                .filter_map(|(key, state)| state.dirty.then_some(*key)),
        );
        self.dirty_chunks.extend(
            pending
                .containers
                .iter()
                .filter_map(|(key, state)| state.dirty.then_some(*key)),
        );
        self.drops.extend(pending.drops);
        self.container_chunks.extend(pending.containers);
        Ok(())
    }

    pub fn projectile_len(&self) -> usize {
        self.projectiles.len()
    }

    pub fn emit(&mut self, event: domain::RoutedEvent) -> Result<(), ServerError> {
        self.events.push(event);
        Ok(())
    }

    pub fn events(&self) -> &[domain::RoutedEvent] {
        &self.events
    }

    pub(crate) fn drain_events(&mut self) -> impl Iterator<Item = RoutedEvent> {
        self.events.drain(..)
    }

    /// Copies the staged overlay into a fixture state for the replay helper.
    /// The hash input is these logical fields, not the process layout.
    pub fn snapshot_state(&self, fallback_world: WorldState) -> FixtureState {
        let chunks: Vec<_> = self
            .ready
            .values()
            .map(|chunk| {
                chunk.snapshot(
                    self.blocks
                        .values()
                        .filter(|observed| observed.key == chunk.key),
                    self.drops.get(&chunk.key),
                    self.container_chunks.get(&chunk.key),
                )
            })
            .collect();
        let revisions: BTreeMap<_, _> = chunks
            .iter()
            .map(|(key, _, revision, _)| (*key, *revision))
            .collect();
        FixtureState {
            runtime: self.runtimes.values().cloned().collect(),
            actors: self.actors.clone(),
            chunks,
            inventories: self
                .inventories
                .iter()
                .map(|(key, inventory)| (*key, *inventory))
                .collect(),
            containers: self
                .container_chunks
                .iter()
                .filter(|(key, _)| key.dimension == Dimension::OVERWORLD)
                .flat_map(|(key, owner)| {
                    owner
                        .references(*key)
                        .into_iter()
                        .filter_map(|reference| owner.record(*key, reference))
                        .map(|mut record| {
                            // Replay aliases name the materialized chunk, not the old tick basis.
                            record.revision = revisions[key];
                            record
                        })
                })
                .chain(
                    self.containers
                        .values()
                        .filter(|record| {
                            !self.ready.contains_key(&ChunkKey {
                                dimension: Dimension::OVERWORLD,
                                pos: record.reference.chunk(),
                            })
                        })
                        .cloned(),
                )
                .collect(),
            work: WorkState::default(),
            sleep: SleepState {
                beds: Vec::new(),
                day_phase_offset: 0,
                pending_offset: None,
            },
            projectiles: self.projectiles.clone(),
            drops: self
                .drops
                .values()
                .flat_map(|state| state.records().iter().cloned())
                .collect(),
            world: self.world.unwrap_or(fallback_world),
        }
    }

    pub fn transaction(&mut self) -> MutationTxn<'_, 'a> {
        MutationTxn { context: self }
    }

    pub fn defer(&mut self, command: CommandEnvelope, phase: RulePhase) -> Result<(), ServerError> {
        self.deferred.defer(command, phase)
    }

    pub fn deferred(&self, phase: RulePhase) -> Vec<CommandEnvelope> {
        self.deferred.for_phase(phase)
    }

    pub fn latest_deferred(
        &self,
        phase: RulePhase,
        session: SessionKey,
    ) -> Option<CommandEnvelope> {
        self.deferred.latest_for_session(phase, session.get())
    }

    pub fn latest_deferred_sequence(&self, phase: RulePhase, session: SessionKey) -> u64 {
        self.deferred
            .latest_sequence_for_session(phase, session.get())
    }

    /// Preflight receipt capacity before a transaction under the same exclusive context.
    pub fn check_charge_capacity(&self) -> Result<(), ServerError> {
        if self.charges.len() >= EFFECT_BUDGET {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: EFFECT_BUDGET,
                observed: self.charges.len() + 1,
            });
        }
        Ok(())
    }

    /// Preflight the bounded, tick-local successful-bucket receipt.
    pub fn check_mining_suppression(&self, actor: ActorKey) -> Result<(), ServerError> {
        if !matches!(actor, ActorKey::Player(_)) {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        // At most one suppression entry per online player.
        let limit = usize::from(MAX_PLAYERS);
        if !self.suppressed_mining.contains(&actor) && self.suppressed_mining.len() >= limit {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit,
                observed: limit + 1,
            });
        }
        Ok(())
    }

    /// Record successful bucket use after the checked transaction commits.
    pub fn suppress_mining(&mut self, actor: ActorKey) -> Result<(), ServerError> {
        self.check_mining_suppression(actor)?;
        self.suppressed_mining.insert(actor);
        Ok(())
    }

    /// Suppression is transient and never part of a saved actor record.
    pub fn mining_suppressed(&self, actor: ActorKey) -> bool {
        self.suppressed_mining.contains(&actor)
    }

    /// Notes one exhaustion charge receipt for an actor, to be settled by the
    /// survival pass or the late source-player scalar consumer. Writers own the firing rule (see
    /// the `ActionKind` contract); the log itself only bounds memory.
    pub fn note_charge(&mut self, actor: ActorKey, kind: ActionKind) -> Result<(), ServerError> {
        self.check_charge_capacity()?;
        self.charges.push((actor, kind));
        Ok(())
    }

    /// Drains every noted charge receipt. The consumer settles its own actor's
    /// receipts and re-notes the rest, so one drain never starves a later
    /// per-actor pass in the same tick.
    pub fn take_charges(&mut self) -> Vec<(ActorKey, ActionKind)> {
        std::mem::take(&mut self.charges)
    }

    pub(crate) fn take_path_scratch(
        &mut self,
    ) -> Option<engine::native::contracts::pathfind::PathScratch> {
        self.authority.path_scratch.take()
    }

    pub(crate) fn restore_path_scratch(
        &mut self,
        scratch: Option<engine::native::contracts::pathfind::PathScratch>,
    ) {
        self.authority.path_scratch = scratch;
    }

    #[allow(dead_code)]
    pub(crate) fn take_mob_light_scratch(
        &mut self,
    ) -> Option<crate::rules::mobs::light::MobLightScratch> {
        self.authority.mob_light_scratch.take()
    }

    #[allow(dead_code)]
    pub(crate) fn restore_mob_light_scratch(
        &mut self,
        scratch: Option<crate::rules::mobs::light::MobLightScratch>,
    ) {
        self.authority.mob_light_scratch = scratch;
    }
}
