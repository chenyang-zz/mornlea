use super::*;

pub(crate) type SourcePlayerSnow = (Dimension, [f32; 3], [f32; 3]);

impl<'a> TickContext<'a> {
    pub(crate) fn capture_source_player_snow(
        &self,
        session: SessionKey,
    ) -> Result<Option<SourcePlayerSnow>, ServerError> {
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Ok(None);
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_snow",
        };
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            return Ok(None);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        if runtime.reset {
            return Ok(None);
        }
        let Some(pre_step) = self.pre_step.get(&key) else {
            return Ok(None);
        };
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        Ok(Some((dimension, pre_step.position().get(), position)))
    }

    pub(crate) fn checkpoint_source_player_safe(
        &mut self,
        session: SessionKey,
    ) -> Result<(), ServerError> {
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Ok(());
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_safe",
        };
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            return Ok(());
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        if runtime.reset {
            return Ok(());
        }
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        if !super::super::actor_placement::safe_location(&self.read(), dimension, position)? {
            return Ok(());
        }
        let ActorBody::Player(body) = &mut self.actors[slot].body else {
            return Err(invalid);
        };
        body.safe = Some(storage::PlayerLocation {
            dimension: i32::from(dimension.get()),
            position,
        });
        Ok(())
    }

    pub(crate) fn source_player_death_deferred(&self, session: SessionKey) -> bool {
        self.authority.source_player_radius.is_some() && self.source_player_session_active(session)
    }

    pub(crate) fn settle_source_player_death(
        &mut self,
        session: SessionKey,
        restore: &super::super::pending_restore::PendingRestore,
    ) -> Result<Option<super::super::source_player_death::SourceDeathReset>, ServerError> {
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_reset",
        };
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Err(invalid);
        }
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active || actor.survival.health() > 0 {
            return Ok(None);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key {
            return Err(invalid);
        }
        let ActorAux::Player { respawn, .. } = runtime.aux else {
            return Err(invalid);
        };
        restore.player_reset_anchor()?;
        let refusal = ServerError::Internal {
            invariant: "source player death",
        };
        let before = self.inventories.get(&key).cloned().ok_or(refusal)?;
        let pickup_delay = self
            .environment
            .as_ref()
            .ok_or(refusal)?
            .tunables
            .player_drop_pickup_delay_ticks();
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        if self.ready.len() > super::super::acquisition::MAX_MANAGED {
            return Err(ServerError::Capacity {
                resource: Resource::ResidentChunks,
                limit: super::super::acquisition::MAX_MANAGED,
                observed: self.ready.len(),
            });
        }
        let view = self.read();
        let prepared = super::super::source_player_death::prepare_inventory(
            &view,
            key,
            dimension,
            position,
            pickup_delay,
            before.clone(),
        )?;
        let bed = super::super::source_player_death::prepare_bed(&view, dimension, respawn)?;
        let survival = domain::SurvivalState::try_new(domain::SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: crate::rules::inventory::armor_points(&prepared.after.armor),
            attack_ticker: domain::combat::MAX_ATTACK_TICKER,
            freeze_ticks: 0,
        })
        .map_err(|_| refusal)?;
        let staging = ServerError::Internal {
            invariant: "source player death staging",
        };
        let patch = InventoryPatch::try_new(key, before, prepared.after).map_err(|_| staging)?;
        let mut effects = Vec::with_capacity(1 + prepared.drops.len());
        effects.push(RuleEffect::Inventory(patch));
        effects.extend(prepared.drops);
        self.stage(RuleEffect::Compound(effects))
            .map_err(|_| staging)?;

        self.actors[slot].survival = survival;
        let runtime = self.runtimes.get_mut(&key).ok_or(refusal)?;
        runtime.saturation = domain::survival::INITIAL_SATURATION;
        runtime.exhaustion = 0.0;
        runtime.food_timer = 0;
        runtime.peaceful_tick = 0;
        if let ActorAux::Player { respawn, .. } = &mut runtime.aux {
            *respawn = bed.respawn;
        }
        self.charges.retain(|(charged, _)| *charged != key);
        if let Err(error) = self.begin_source_player_reset(session, restore) {
            return Err(self.authority.fail_tick(error));
        }
        Ok(Some(super::super::source_player_death::SourceDeathReset {
            dimension,
            candidate: bed.candidate,
        }))
    }

    pub(crate) fn begin_source_player_reset(
        &mut self,
        session: SessionKey,
        restore: &super::super::pending_restore::PendingRestore,
    ) -> Result<(), ServerError> {
        if let Some(error) = &self.authority.tick_failure {
            return Err(*error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_reset",
        };
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Err(invalid);
        }
        let slot = self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get_mut(*slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        let runtime = self.runtimes.get_mut(&key).ok_or(invalid)?;
        let cleared = super::super::source_player_reset::begin_reset(actor, runtime, restore)?;

        self.mining.remove(&key);
        self.sleeping.remove(&session);
        self.suppressed_mining.remove(&key);
        crate::rules::cooldowns::emit_cleared(self, session, cleared)?;
        Ok(())
    }

    pub(crate) fn source_player_session_active(&self, session: SessionKey) -> bool {
        self.authority
            .sessions
            .get(&session)
            .is_some_and(|record| record.phase == SessionPhase::Active)
    }

    pub(crate) fn note_landing(&mut self, actor: ActorKey, fall_distance: f32) {
        self.landings.insert(actor, fall_distance);
    }

    pub(crate) fn landed_fall_distance(&self, actor: ActorKey) -> Option<f32> {
        self.landings.get(&actor).copied()
    }

    pub(crate) fn note_player_damaged(&mut self, session: SessionKey) {
        self.damaged_players.insert(session);
    }

    pub(crate) fn damaged_players(&self) -> impl Iterator<Item = SessionKey> + '_ {
        self.damaged_players.iter().copied()
    }
}
