use super::*;

impl<'a> TickContext<'a> {
    /// Establish the sole refusal owner before dispatch starts. Reinitializing
    /// would discard accepted identities, so it is an internal failure.
    pub(crate) fn begin_command_rejections(
        &mut self,
        command_limit: usize,
    ) -> Result<(), ServerError> {
        if self.command_rejections.is_some() {
            return Err(ServerError::Internal {
                invariant: "command rejection owner",
            });
        }
        self.command_rejections = Some(CommandRejections::try_new(
            command_limit,
            self.authority.limits.max_players(),
        )?);
        Ok(())
    }

    /// Initialized dispatch owns the admitted control basis until all providers
    /// finish. Raw fixtures and public restaging do not establish that prefix.
    pub(crate) fn owns_command_prefix(&self) -> bool {
        self.command_rejections.is_some()
    }

    /// Source goals reconcile after motion: each Active session owns the square
    /// around its current feet, and the eye differs only in height. That square
    /// always includes the origin column; previous publication interest is not
    /// a subscription basis. Legacy raw fixtures have no source subscription.
    pub(crate) fn source_placement_view_ready(
        &self,
        session: SessionKey,
    ) -> Result<Option<bool>, ServerError> {
        if self.authority.source_player_radius.is_none() {
            return Ok(None);
        }
        let invalid = ServerError::Internal {
            invariant: "placement source view",
        };
        self.authority
            .source_session_radius(session)
            .ok_or(invalid)?;
        let view = self.read();
        let actor = ActorKey::Player(session);
        if view
            .actor(actor)
            .is_none_or(|record| record.lifecycle != ActorLifecycle::Active)
        {
            return Err(invalid);
        }
        let runtime = view.runtime(actor).ok_or(invalid)?;
        Ok(Some(runtime.has_view))
    }

    /// Actual tick providers require the initialized bounded owner. The raw
    /// harness branch preserves direct phase compatibility without pretending
    /// that those calls execute the production publication pipeline.
    pub(crate) fn record_command_rejection(
        &mut self,
        envelope: &CommandEnvelope,
        reason: RejectReason,
        stage: RejectionStage,
    ) -> Result<(), ServerError> {
        match self.command_rejections.as_mut() {
            Some(log) => log.record_command(envelope, reason, stage),
            None if self.resident_loan.is_none() => Ok(()),
            None => Err(ServerError::Internal {
                invariant: "command rejection owner",
            }),
        }
    }

    /// A held completion uses retained source input identity, independent of command quota.
    pub(crate) fn record_held_mining_rejection(
        &mut self,
        session: SessionKey,
        reason: RejectReason,
    ) -> Result<(), ServerError> {
        let error = ServerError::Internal {
            invariant: "held mining rejection owner",
        };
        let sequence = self
            .authority
            .sessions
            .get(&session)
            .filter(|record| record.phase == SessionPhase::Active)
            .ok_or(error)?
            .last_input_sequence;
        self.command_rejections
            .as_mut()
            .ok_or(error)?
            .record_held_input(session, sequence, reason)
    }

    /// Consume the tick-local identity log once before successes and records.
    pub(crate) fn take_command_rejections(&mut self) -> Result<Vec<RoutedEvent>, ServerError> {
        match self.command_rejections.take() {
            Some(log) => Ok(log.into_events()),
            None if self.resident_loan.is_none() => Ok(Vec::new()),
            None => Err(ServerError::Internal {
                invariant: "command rejection owner",
            }),
        }
    }

    /// Pending input clears only source held intents and mining/bow progress.
    /// Old movement, look, sprinting, eating progress and acknowledgment remain
    /// owned by their existing paths until later activation or reset.
    pub(crate) fn reject_source_pending_input(
        &mut self,
        envelope: &CommandEnvelope,
    ) -> Result<(), ServerError> {
        if !matches!(envelope.command(), domain::Command::PlayerInput(_)) {
            return Ok(());
        }
        let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
            invariant: "source player registration",
        })?;
        let actor = ActorKey::Player(session);
        let mut runtime = self
            .read()
            .runtime(actor)
            .cloned()
            .ok_or(ServerError::Internal {
                invariant: "source player registration",
            })?;
        runtime.controls = runtime.controls.map(|control| {
            domain::PlayerControl::new(domain::PlayerControlParts {
                movement: control.movement(),
                look: control.look(),
                actions: domain::HeldActions {
                    primary: false,
                    eating: false,
                    sprinting: control.actions().sprinting,
                    sneaking: false,
                },
            })
        });
        runtime.bow = None;
        self.stage(RuleEffect::Compound(vec![
            RuleEffect::Runtime(runtime),
            RuleEffect::Mining {
                actor,
                progress: None,
            },
        ]))
        .map_err(|_| ServerError::Internal {
            invariant: "pending player input staging",
        })
    }

    /// Pending source actors admit only the source's unconditional exceptions.
    pub(crate) fn source_player_command_ready(
        &self,
        envelope: &CommandEnvelope,
    ) -> Result<bool, ServerError> {
        if self.authority.source_player_radius.is_none() {
            return Ok(true);
        }
        if matches!(
            envelope.command(),
            domain::Command::CloseContainer | domain::Command::Resync(_)
        ) || matches!(
            envelope.command(),
            domain::Command::MenuClick(click)
                if matches!(click.target(), domain::MenuTarget::Container(_))
        ) {
            return Ok(true);
        }
        let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
            invariant: "source player registration",
        })?;
        let actor = self
            .read()
            .actor(ActorKey::Player(session))
            .ok_or(ServerError::Internal {
                invariant: "source player registration",
            })?;
        Ok(actor.lifecycle == ActorLifecycle::Active)
    }

    /// Input acknowledgment precedes semantic validation and survives idle ticks.
    pub(crate) fn record_player_input(&mut self, envelope: &CommandEnvelope) {
        if !matches!(envelope.command(), domain::Command::PlayerInput(_)) {
            return;
        }
        let Some(session) = SessionKey::from_raw(envelope.session()) else {
            return;
        };
        if !self
            .player_slots
            .get(&session)
            .and_then(|slot| self.actors.get(*slot))
            .is_some_and(|actor| {
                actor.key == ActorKey::Player(session) && actor.lifecycle == ActorLifecycle::Active
            })
        {
            return;
        }
        if let Some(record) = self.authority.sessions.get_mut(&session)
            && record.phase == SessionPhase::Active
        {
            record.last_input_sequence = envelope.sequence();
        }
    }

    /// Stages one login seed into the overlay. Latest-wins on a repeated key
    /// preserves the no-duplicate-actor invariant even against a carried
    /// record; the scan itself only emits sessions without one.
    pub fn stage_login(&mut self, seeded: SeededPlayer) {
        let SeededPlayer { actor, inventory } = seeded;
        let slot = match self
            .actors
            .iter()
            .position(|staged| staged.key == actor.key)
        {
            Some(index) => {
                self.actors[index] = actor.clone();
                index
            }
            None => {
                let index = self.actors.len();
                self.actors.push(actor.clone());
                index
            }
        };
        self.index_player_actor(actor.key, slot);
        self.pre_step.insert(actor.key, actor.motion);
        self.inventories.insert(actor.key, inventory);
    }

    /// Existing actor writes retain ordinals; only owned active sessions enter.
    pub(super) fn index_player_actor(&mut self, key: ActorKey, slot: usize) {
        if let ActorKey::Player(session) = key
            && self
                .authority
                .sessions
                .get(&session)
                .is_some_and(|record| record.phase == SessionPhase::Active)
        {
            self.player_slots.insert(session, slot);
        }
    }
}
