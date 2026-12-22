use super::*;

impl<'a> TickContext<'a> {
    /// Settles only late action scalars through the indexed source player owners.
    /// All qualification and arithmetic precede writes; foreign receipts retain order.
    pub(crate) fn settle_source_player_action_costs(
        &mut self,
        session: SessionKey,
    ) -> Result<PhaseReport, ServerError> {
        let mut report = PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        };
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
            return Ok(report);
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_action_costs",
        };
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active {
            return Ok(report);
        }
        // Reject a corrupt lane before scanning, including foreign-only work.
        if self.charges.len() > 4096 {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: 4096,
                observed: self.charges.len(),
            });
        }
        if !self.charges.iter().any(|(owner, _)| *owner == key) {
            return Ok(report);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        if runtime.reset {
            return Ok(report);
        }
        let mut food = crate::rules::player_survival::FoodData {
            food: actor.survival.hunger(),
            saturation: runtime.saturation,
            exhaustion: runtime.exhaustion,
            timer: runtime.food_timer,
        };
        for (_, kind) in self.charges.iter().filter(|(owner, _)| *owner == key) {
            food.add_exhaustion(crate::rules::player_survival::charge_amount(*kind));
            report.examined += 1;
        }
        let survival = domain::SurvivalState::try_new(domain::SurvivalStateParts {
            health: actor.survival.health(),
            hunger: food.food,
            oxygen: actor.survival.oxygen(),
            saturation_zero: food.saturation == 0.0,
            armor_points: actor.survival.armor_points(),
        })
        .map_err(|_| ServerError::Internal {
            invariant: "source player action cost survival",
        })?;
        // No fallible work remains: the checked indexed pair stays exclusively borrowed.
        let actor = &mut self.actors[slot];
        let ActorBody::Player(body) = &mut actor.body else {
            unreachable!("checked player body")
        };
        body.hunger = food.food;
        body.saturation = food.saturation;
        body.exhaustion = food.exhaustion;
        actor.survival = survival;
        let runtime = self.runtimes.get_mut(&key).expect("checked player runtime");
        runtime.saturation = food.saturation;
        runtime.exhaustion = food.exhaustion;
        self.charges.retain(|(owner, _)| *owner != key);
        report.applied = report.examined;
        Ok(report)
    }

    /// Recovers one indexed Active source player before native motion.
    /// Geometry retains bounded read-trace bookkeeping; restart belongs to the book owner.
    pub(crate) fn recover_source_player(
        &mut self,
        session: SessionKey,
        restore: &super::super::pending_restore::PendingRestore,
    ) -> Result<Option<Dimension>, ServerError> {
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
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        // Earlier legacy death may have settled this originally Active roster entry.
        if actor.lifecycle != ActorLifecycle::Active {
            return Ok(None);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        restore.player_reset_anchor()?;
        let dimension = actor.dimension;
        let original = actor.motion;
        let position = original.position().get();
        if position[1] < -80.0 {
            self.begin_source_player_reset(session, restore)?;
            return Ok(Some(dimension));
        }
        let space = super::super::actor_placement::body_space(&self.read(), dimension, position)?;
        if !space.ready {
            self.begin_source_player_reset(session, restore)?;
            return Ok(Some(dimension));
        }
        if space.free {
            return Ok(None);
        }
        for step in 1..=16 {
            // Every lift starts at the original pose, preserving source float arithmetic.
            let mut candidate = position;
            candidate[1] = position[1] + (step as f32) / 16.0;
            let space =
                super::super::actor_placement::body_space(&self.read(), dimension, candidate)?;
            if !space.ready {
                self.begin_source_player_reset(session, restore)?;
                return Ok(Some(dimension));
            }
            if space.free {
                let position =
                    domain::FiniteVec3::try_new(candidate).map_err(|_| ServerError::Internal {
                        invariant: "source player recovery",
                    })?;
                let pre_step = self.pre_step.get_mut(&key).ok_or(ServerError::Internal {
                    invariant: "source player recovery",
                })?;
                let lifted = MotionState::new(domain::MotionStateParts {
                    position,
                    velocity: original.velocity(),
                    on_ground: original.on_ground(),
                });
                // Rebase the existing owner so swimming never charges recovery displacement.
                self.actors[slot].motion = lifted;
                *pre_step = lifted;
                return Ok(None);
            }
        }
        self.begin_source_player_reset(session, restore)?;
        Ok(Some(dimension))
    }

    /// Borrows the original landing-edge certificate before later death can replace the pose.
    /// Qualification and geometry read no world owners and mutate no context state.
    pub(crate) fn capture_source_player_trample(
        &self,
        session: SessionKey,
    ) -> Result<Option<(Dimension, [domain::BlockPos; 4], usize)>, ServerError> {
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
            field: "source_player_trample",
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
        if pre_step.on_ground() {
            return Ok(None);
        }
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        let (cells, len) = super::super::actor_placement::trample_cells(position)?;
        Ok((len != 0).then_some((dimension, cells, len)))
    }
}
