use super::*;

impl AuthorityState {
    /// Atomically installs up to four immutable companion id/name pairs before the first tick;
    /// repeating the identical configuration is idempotent, any differing repeat is refused.
    pub fn configure_companion_chat(
        &mut self,
        definitions: &[(CompanionId, CompanionName)],
    ) -> Result<(), ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if self.companion.chat.ever_configured
            && self.companion.chat.same_configuration(definitions)
        {
            return Ok(());
        }
        let sealed = self.next_tick != 0
            || !self.companion.chat_queue.is_empty()
            || self.companion.chat.has_activity()
            || self.companion.chat.ever_configured;
        if sealed {
            return Err(ServerError::InvalidInput {
                field: "companion_chat_config",
            });
        }
        self.companion.chat.apply_configuration(definitions)
    }

    /// Clones the bounded queue view for one configured companion.
    pub fn companion_chat_queue(&self, id: CompanionId) -> Option<CompanionChatQueueView> {
        self.companion.chat.queue_view(id)
    }

    /// Slot generation for dialogue dispatch when no current task is held.
    pub fn companion_chat_generation(&self, id: CompanionId) -> Option<u64> {
        self.companion.chat.slot_generation(id)
    }

    /// Publishes one companion speech line as a broadcast chat fact.
    ///
    /// Expression-plane only: does not mutate tasks, FIFO, path, or world.
    /// The issuer names the chat envelope; the companion speaks the line.
    pub fn publish_companion_speech(
        &mut self,
        companion: CompanionId,
        line: &str,
        issuer: &CompanionChatIssuer,
    ) -> Result<(), ServerError> {
        let text = domain::SpeechText::try_from_canonical(line.to_owned()).map_err(|_| {
            ServerError::InvalidInput {
                field: "dialogue_line",
            }
        })?;
        let speaker = self
            .companion
            .chat
            .speaker(companion)
            .ok_or(ServerError::InvalidInput {
                field: "companion_speech",
            })?;
        self.companion.chat.push_decided(DecidedChatFact::broadcast(
            issuer.player_id,
            issuer.player_name.clone(),
            ChatBody::Speech {
                companion: speaker,
                text,
            },
        ))
    }

    /// Promotes a `Queued` task on an `Active` companion to `Planning` once, returning its ingress receipt.
    pub fn take_companion_chat_planning(
        &mut self,
        id: CompanionId,
    ) -> Result<Option<CompanionChatTask>, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        let live = self.residents.actors.iter().any(|actor| {
            actor.key == ActorKey::Companion(id) && actor.lifecycle == ActorLifecycle::Active
        });
        if !live {
            return Ok(None);
        }
        Ok(self.companion.chat.take_queued_for_planning(id))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_companion_chat_plan(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
    ) -> Result<bool, ServerError> {
        self.install_companion_chat_plan_inner(id, generation, plan, None)
    }

    /// Installs a validated plan and stamps its Running-entry deadline (`0` for follow-tail plans).
    pub fn install_companion_chat_plan_with_timeout(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
        timeout: super::super::super::companion_runner::TaskTimeoutMinutes,
    ) -> Result<bool, ServerError> {
        self.install_companion_chat_plan_inner(id, generation, plan, Some(timeout.get()))
    }

    pub(in super::super) fn install_companion_chat_plan_inner(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
        timeout_minutes: Option<u32>,
    ) -> Result<bool, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if !self.companion.chat.is_configured(id) {
            return Ok(false);
        }
        if self
            .companion
            .chat
            .peek_installable(id, generation)
            .is_none()
        {
            return Ok(false);
        }
        if !self.residents.actors.iter().any(|actor| {
            actor.key == ActorKey::Companion(id) && actor.lifecycle == ActorLifecycle::Active
        }) {
            return Ok(false);
        }
        if !matches!(
            self.residents.runtimes.get(&ActorKey::Companion(id)),
            Some(runtime) if matches!(runtime.aux, ActorAux::Companion { .. })
        ) {
            return Ok(false);
        }
        let checked = AgentPlan::try_new(plan.summary.clone(), plan.steps.clone())?;
        let start_tick = self.settled_read()?.world_time();
        self.reserve_chat_lifecycle_slot()?;
        let Some(installed) = self
            .companion
            .chat
            .commit_install(id, generation, checked.clone())
        else {
            return Ok(false);
        };
        let deadline_ticks = timeout_minutes.map(|minutes| {
            super::super::super::companion_runner::task_deadline_ticks(
                start_tick,
                minutes,
                super::super::super::companion_runner::plan_follow_tail(&checked.steps),
            )
        });
        let stored = Self::map_chat_plan_to_stored(
            &checked,
            &installed.command,
            start_tick,
            deadline_ticks.unwrap_or(0),
        );
        if deadline_ticks.is_some() {
            self.companion.runners.insert(
                id,
                TaskRunner::installed(generation, deadline_ticks.unwrap_or(0)),
            );
        }
        if let Some(runtime) = self.residents.runtimes.get_mut(&ActorKey::Companion(id))
            && let ActorAux::Companion {
                generation: current,
                task: running,
                ..
            } = &mut runtime.aux
        {
            *current = generation;
            *running = stored;
        }
        let companion = self
            .companion
            .chat
            .speaker(id)
            .expect("configured companion has a speaker");
        self.companion
            .chat
            .push_decided(DecidedChatFact::broadcast(
                installed.issuer.player_id,
                installed.issuer.player_name,
                ChatBody::Task {
                    companion,
                    command: installed.command,
                    state: TaskState::Started,
                },
            ))?;
        self.companion.chat.reserve_external_lifecycle()?;
        Ok(true)
    }
}
