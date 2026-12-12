//! Companion action intake, task orchestration, and tick-boundary staging.
use super::super::companion_chat::{
    Addressed, CompanionChatBook, CompanionChatIssuer, CompanionChatQueueView, CompanionChatTask,
    DecidedChatFact, MAX_DECIDED_FACTS, MAX_EXTERNAL_LIFECYCLE, STOP_COMMAND, parse_chat_address,
};
use super::super::companion_runner::{
    CompanionPathOutcome, CompanionPathRequest, CompanionRunnerOutput, FollowObservation,
    InteractionObservation, MiningObservation, RunnerEffect, RunnerSubmission, RunnerTick,
    TaskRunner,
};
use super::*;

pub(super) const CHAT_QUEUE_CAP: usize = 256;

pub(super) struct StagedChat {
    pub(super) session: SessionKey,
    pub(super) player_id: PlayerId,
    pub(super) display_name: DisplayName,
    pub(super) text: CommandText,
}

pub(super) struct QueuedCompanion {
    #[allow(dead_code)]
    arrival_index: u64,
    envelope: CompanionActionEnvelope,
}

/// Mutable companion task, chat, and ingress state owned as one subsystem.
pub(super) struct CompanionState {
    pub(super) action_inbox: Vec<QueuedCompanion>,
    pub(super) arrivals: BTreeMap<domain::CompanionId, u64>,
    pub(super) runner_action_serial: u64,
    pub(super) chat_queue: VecDeque<StagedChat>,
    pub(super) next_chat_event_id: u64,
    pub(super) chat: CompanionChatBook,
    pub(super) runners: BTreeMap<CompanionId, TaskRunner>,
}

impl Default for CompanionState {
    fn default() -> Self {
        Self {
            action_inbox: Vec::new(),
            arrivals: BTreeMap::new(),
            runner_action_serial: 0,
            chat_queue: VecDeque::new(),
            next_chat_event_id: 1,
            chat: CompanionChatBook::new(),
            runners: BTreeMap::new(),
        }
    }
}

impl AuthorityState {
    pub fn submit_companion(
        &mut self,
        candidate: CompanionActionEnvelope,
    ) -> Result<CompanionReceipt, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        // Configured companions fence late actions against the serial
        // current-task generation: only an action naming the running
        // generation is admitted, so a delayed envelope from a stopped or
        // finished task cannot execute. Unconfigured trusted fixtures keep
        // the previous behavior.
        if self.companion.chat.is_configured(candidate.companion_id)
            && !self
                .companion
                .chat
                .is_running_generation(candidate.companion_id, candidate.generation)
        {
            return Err(ServerError::InvalidInput {
                field: "companion_generation",
            });
        }
        let duplicate = self.companion.action_inbox.iter().any(|queued| {
            queued.envelope.request_id == candidate.request_id
                && queued.envelope.generation == candidate.generation
                && queued.envelope.attempt == candidate.attempt
        });
        if duplicate {
            return Err(ServerError::InvalidInput {
                field: "companion_action",
            });
        }
        let queued = self
            .companion
            .action_inbox
            .iter()
            .filter(|queued| queued.envelope.companion_id == candidate.companion_id)
            .count();
        if queued >= COMPANION_INBOX {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: COMPANION_INBOX,
                observed: queued + 1,
            });
        }
        let next = self
            .companion
            .arrivals
            .get(&candidate.companion_id)
            .copied()
            .unwrap_or(0);
        if next == u64::MAX {
            return Err(ServerError::Capacity {
                resource: Resource::Arrivals,
                limit: usize::MAX,
                observed: usize::MAX,
            });
        }
        self.companion
            .arrivals
            .insert(candidate.companion_id, next.saturating_add(1));
        self.companion.action_inbox.push(QueuedCompanion {
            arrival_index: next,
            envelope: candidate,
        });
        Ok(CompanionReceipt::new(self.next_tick, next))
    }

    /// Submits the actions one task runner pass emitted, in pass order.
    ///
    /// Core owns the envelope: the generation is the companion's running
    /// task generation, the tick is the next executable tick, and the
    /// provenance identities are minted from a core serial (they name the
    /// runner, never an Agent request), so the same pass always produces
    /// the same envelopes. Every envelope goes through the checked
    /// constructor and [`Self::submit_companion`], the same generation
    /// fence, duplicate check and per-companion inbox bound as any other
    /// companion action; there is no side path into the tick. A per-action
    /// refusal is reported and skipped, the way the Go engine inbox drops
    /// an action it cannot take; an authority that is not Running refuses
    /// the whole call unchanged before anything is queued.
    pub fn submit_runner_actions(
        &mut self,
        actions: Vec<(CompanionId, CompanionAction)>,
    ) -> Result<RunnerSubmission, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        let mut submission = RunnerSubmission::default();
        for (companion, action) in actions {
            let generation = self
                .companion
                .chat
                .current_task(companion)
                .map_or(0, |current| current.generation);
            let envelope = self.runner_envelope(companion, generation, action);
            match envelope.and_then(|envelope| self.submit_companion(envelope)) {
                Ok(_) => submission.admitted.push(companion),
                // Defensive: the phase check above already refused a
                // non-Running authority and nothing in this loop changes
                // the phase, so `submit_companion` cannot report it here.
                // Should that ever change, the whole call still refuses
                // rather than reporting a phase refusal per action.
                Err(error @ ServerError::InvalidState { .. }) => return Err(error),
                Err(error) => submission.refused.push((companion, error)),
            }
        }
        Ok(submission)
    }

    /// Builds one runner action envelope with core-minted provenance.
    pub(super) fn runner_envelope(
        &mut self,
        companion: CompanionId,
        generation: u64,
        action: CompanionAction,
    ) -> Result<CompanionActionEnvelope, ServerError> {
        // Version-4 shaped bytes: a fixed kind tag in the first byte, the
        // version and variant bits in place, and the value in the tail.
        pub(super) fn runner_uuid(kind: u8, value: u64) -> [u8; 16] {
            let mut bytes = [0u8; 16];
            bytes[0] = kind;
            bytes[6] = 0x40;
            bytes[8..16].copy_from_slice(&value.to_be_bytes());
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            bytes
        }
        self.companion.runner_action_serial = self.companion.runner_action_serial.saturating_add(1);
        CompanionActionEnvelope::try_new(
            companion,
            self.next_tick,
            AgentRequestId::try_from_bytes(runner_uuid(0x52, self.companion.runner_action_serial))?,
            RunId::try_from_bytes(runner_uuid(0x72, generation))?,
            SnapshotId::try_from_bytes(runner_uuid(0x73, generation))?,
            generation,
            1,
            [0; 32],
            action,
        )
    }
}
impl AuthorityState {
    pub(crate) fn session_active(&self, session: SessionKey) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|record| record.phase == SessionPhase::Active)
    }

    /// Allocates the next strictly increasing chat event id, publishing
    /// nothing further once the id space is exhausted.
    pub(crate) fn allocate_chat_event_id(&mut self) -> Option<u64> {
        let id = self.companion.next_chat_event_id;
        let next = id.checked_add(1)?;
        self.companion.next_chat_event_id = next;
        Some(id)
    }

    /// Clones the bounded configured companion name map (at most four).
    pub(crate) fn configured_chat_names(&self) -> BTreeMap<CompanionId, CompanionName> {
        self.companion.chat.configured.clone()
    }

    /// Drains the decided chat facts for one publication pass.
    pub(crate) fn take_decided_chat_facts(&mut self) -> Vec<DecidedChatFact> {
        self.companion.chat.take_decided()
    }

    /// Processes staged chat into decided facts before provider dispatch.
    ///
    /// Runs at the tick boundary before the mailbox/companion drain: retired
    /// senders stage no event, addressing parses against the immutable
    /// configured names only, exact trimmed stop bypasses the FIFO cap while
    /// normal text reserves a real pending entry before any Accepted fact,
    /// and one pending head per idle companion promotes afterwards. The
    /// fact/id budget is preflighted before any drain or task mutation, so a
    /// refusal retains every staged input and task.
    pub(crate) fn prepare_companion_chat(&mut self) -> Result<(), ServerError> {
        let staged = self.companion.chat_queue.len();
        let decided = self.companion.chat.decided.len();
        let total = decided.checked_add(staged).ok_or(ServerError::Capacity {
            resource: Resource::Commands,
            limit: MAX_DECIDED_FACTS,
            observed: usize::MAX,
        })?;
        if total > MAX_DECIDED_FACTS {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_DECIDED_FACTS,
                observed: total,
            });
        }
        let usable = u64::MAX.saturating_sub(self.companion.next_chat_event_id);
        if (total as u64) > usable {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: usize::MAX,
                observed: usize::MAX,
            });
        }
        let tick = self.next_tick;
        let names = self.companion.chat.by_name.clone();
        let staged_entries: Vec<StagedChat> = self.companion.chat_queue.drain(..).collect();
        for entry in staged_entries {
            if !self.session_active(entry.session) {
                continue;
            }
            match parse_chat_address(entry.text.as_str(), &names) {
                Addressed::Invalid => {
                    self.companion
                        .chat
                        .push_decided(DecidedChatFact::sender_only(
                            entry.player_id,
                            entry.display_name,
                            entry.session,
                            ChatBody::InvalidFormat,
                        ))?;
                }
                Addressed::Unknown { name } => {
                    self.companion
                        .chat
                        .push_decided(DecidedChatFact::sender_only(
                            entry.player_id,
                            entry.display_name,
                            entry.session,
                            ChatBody::UnknownCompanion { name },
                        ))?;
                }
                Addressed::Matched { id, name, command } => {
                    if command.as_str() == STOP_COMMAND {
                        self.apply_chat_stop(id, name, command, &entry)?;
                    } else if !self.companion.chat.pending_has_capacity(id) {
                        let companion = CompanionSpeaker::new(id, name);
                        self.companion
                            .chat
                            .push_decided(DecidedChatFact::sender_only(
                                entry.player_id,
                                entry.display_name,
                                entry.session,
                                ChatBody::QueueFull { companion, command },
                            ))?;
                    } else {
                        let issuer = self.capture_chat_issuer(&entry)?;
                        let admitted =
                            self.companion
                                .chat
                                .try_admit(id, command.clone(), issuer, tick)?;
                        let companion = CompanionSpeaker::new(id, name);
                        if admitted {
                            self.companion
                                .chat
                                .push_decided(DecidedChatFact::broadcast(
                                    entry.player_id,
                                    entry.display_name,
                                    ChatBody::Accepted { companion, command },
                                ))?;
                        } else {
                            self.companion
                                .chat
                                .push_decided(DecidedChatFact::sender_only(
                                    entry.player_id,
                                    entry.display_name,
                                    entry.session,
                                    ChatBody::QueueFull { companion, command },
                                ))?;
                        }
                    }
                }
            }
        }
        self.companion.chat.promote_heads()
    }

    /// Applies one exact trimmed stop instruction for a configured companion.
    ///
    /// A stoppable current task emits the original issuer and original
    /// command as a broadcast stopped fact and clears this companion's
    /// runtime and queued action envelopes; any other state emits a
    /// sender-only not-following rejection with every queue and current
    /// fact preserved and no accepted stop queued.
    pub(super) fn apply_chat_stop(
        &mut self,
        id: CompanionId,
        name: CompanionName,
        command: CommandText,
        entry: &StagedChat,
    ) -> Result<(), ServerError> {
        if let Some(task) = self.companion.chat.stop_current(id) {
            let companion = CompanionSpeaker::new(id, name);
            self.clear_stopped_companion_runtime(id);
            self.companion
                .chat
                .push_decided(DecidedChatFact::broadcast(
                    task.issuer.player_id,
                    task.issuer.player_name,
                    ChatBody::Task {
                        companion,
                        command: task.command,
                        state: TaskState::Stopped,
                    },
                ))?;
        } else {
            let companion = CompanionSpeaker::new(id, name);
            self.companion
                .chat
                .push_decided(DecidedChatFact::sender_only(
                    entry.player_id,
                    entry.display_name.clone(),
                    entry.session,
                    ChatBody::NotFollowing { companion, command },
                ))?;
        }
        Ok(())
    }

    /// Clears one companion's stop-scoped runtime and queued action envelopes.
    ///
    /// Only this companion's held controls, path, mining target, mining
    /// progress, running task state, and already queued action envelopes are
    /// cleared; the pending chat FIFO and every other companion are kept.
    pub(super) fn clear_stopped_companion_runtime(&mut self, id: CompanionId) {
        // Runner state belongs to the cleared task: every path that
        // clears or replaces a companion's current task (stop here, the
        // terminal finish through the same helper) drops it, so a later
        // task never inherits a stale generation, step index, deadline,
        // or outstanding path request.
        self.companion.runners.remove(&id);
        let key = ActorKey::Companion(id);
        if let Some(runtime) = self.residents.runtimes.get_mut(&key) {
            runtime.controls = None;
            runtime.path = None;
            if let ActorAux::Companion {
                mining_target,
                task,
                ..
            } = &mut runtime.aux
            {
                *mining_target = None;
                task.state = COMPANION_TASK_STOPPED;
            }
        }
        self.residents.mining.remove(&key);
        self.companion
            .action_inbox
            .retain(|queued| queued.envelope.companion_id != id);
    }

    /// Captures the issuer facts for one accepted chat instruction.
    ///
    /// The session identity comes from the staged entry while the pose and
    /// look come from the committed live player actor, falling back to
    /// `[0, 1, 0]` with a zero look when absent. The look hit walks the
    /// native ray kernel from the eye origin over the interaction reach and
    /// reports the first context-free solid cell inside the Ready fixed 3x3
    /// around the foot chunk in the issuer's own dimension; missing cells,
    /// cells outside the square, out-of-height cells, and a missing
    /// environment all yield no hit. Captured facts are never reread later.
    pub(super) fn capture_chat_issuer(
        &self,
        entry: &StagedChat,
    ) -> Result<CompanionChatIssuer, ServerError> {
        let view = self.settled_read()?;
        let (position, look, dimension) = view
            .actor(ActorKey::Player(entry.session))
            .filter(|actor| actor.lifecycle == ActorLifecycle::Active)
            .map(|actor| (actor.motion.position(), actor.look, actor.dimension))
            .unwrap_or_else(|| {
                (
                    FiniteVec3::try_new([0.0, 1.0, 0.0]).expect("fallback pose is finite"),
                    LookAngles::try_new(0.0, 0.0).expect("fallback look is finite"),
                    Dimension::OVERWORLD,
                )
            });
        let look_hit = Self::capture_look_hit(&view, position, look, dimension);
        Ok(CompanionChatIssuer {
            session: Some(entry.session),
            player_id: entry.player_id,
            player_name: entry.display_name.clone(),
            position,
            look,
            look_hit,
        })
    }

    /// Walks the native ray kernel for one issuer look hit, if any.
    pub(super) fn capture_look_hit(
        view: &AuthorityReadView<'_>,
        position: FiniteVec3,
        look: LookAngles,
        dimension: Dimension,
    ) -> Option<BlockPos> {
        let environment = view.environment()?;
        let eye_height = environment.tunables.eye_height();
        let reach = environment.tunables.interaction_reach();
        if !eye_height.is_finite() || !reach.is_finite() || reach <= 0.0 {
            return None;
        }
        let base = position.get();
        let foot_cx = (base[0] / 16.0).floor() as i32;
        let foot_cz = (base[2] / 16.0).floor() as i32;
        let origin = [base[0], base[1] + eye_height, base[2]];
        if origin.iter().any(|component| !component.is_finite()) {
            return None;
        }
        let normalized = normalized_direction(look_direction(look.yaw(), look.pitch()))?;
        let mut cursor = RayCursor::try_new(Ray {
            origin,
            direction: normalized,
            maximum: reach,
        })
        .ok()?;
        loop {
            let batch = NativeRaycast.next_batch(&mut cursor).ok()?;
            for record in batch.records() {
                let cell = BlockPos::new(record.cell[0], record.cell[1], record.cell[2]);
                // Outside the fixed 3x3, out of height, or unready cells are
                // non-targets: the walk continues past them.
                if !(-64..320).contains(&cell.y()) {
                    continue;
                }
                if ((cell.x() >> 4) - foot_cx).abs() > 1 || ((cell.z() >> 4) - foot_cz).abs() > 1 {
                    continue;
                }
                let key = ChunkKey {
                    dimension,
                    pos: ChunkPos::new(cell.x() >> 4, cell.z() >> 4),
                };
                if !view.ready_chunk(key) {
                    continue;
                }
                let Some(block) = view.block(dimension, cell) else {
                    continue;
                };
                if Self::chat_cell_solid(block) {
                    return Some(cell);
                }
            }
            if batch.is_done() {
                return None;
            }
        }
    }

    /// Context-free solid predicate for the chat issuer capture.
    ///
    /// A cell targets when its id is nonzero, not fluid, and either outside
    /// the door range or an even (solid-leaf) form; the upper door form
    /// always targets with no lower-cell query. This capture predicate is
    /// intentionally narrower than the world-aware interaction classifier.
    pub(super) fn chat_cell_solid(block: u16) -> bool {
        if block == 0 || (27..=34).contains(&block) {
            return false;
        }
        !(62..=69).contains(&block) || block.is_multiple_of(2)
    }

    /// Installs the immutable configured companion chat address book.
    ///
    /// At most four id/name pairs, validated atomically: duplicates or an
    /// over-count refuses everything. Configuration is allowed only before
    /// the first tick with no staged chat or task activity; an explicit
    /// empty configuration freezes the same way. Repeating the identical
    /// configuration is idempotent, while any later differing configuration
    /// is refused. It may run after login before the first tick.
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

    /// Takes the current queued task into planning, returning it exactly once.
    ///
    /// Only a current `Queued` task with a live `Active` companion actor
    /// promotes to `Planning`. The returned receipt keeps the original
    /// generation, command, captured issuer, and source tick for the
    /// caller's planning snapshot and dispatch; no network or model work
    /// happens here.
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

    /// Installs an already validated agent plan onto a planning chat task.
    ///
    /// Requires a configured companion with a current `Planning` task of the
    /// same generation, a live `Active` companion actor, and an existing
    /// companion runtime; stale or duplicate installs return `false` without
    /// mutation. The public plan is revalidated through `AgentPlan::try_new`
    /// before any mutation, and the input must already be PlanHost validated:
    /// provenance and reachability validation stay the caller's obligation.
    /// On success the task runs with the checked plan, the runtime records
    /// the generation and the mapped stored task (the provider-owned attempt
    /// is left unchanged), and the original captured issuer and command emit
    /// a broadcast started fact. No model, deadline, or task-runner policy is
    /// invented here and the storage wire format is unchanged.
    ///
    /// Test fixture seam only: it installs no task runner and stamps no
    /// deadline, so a task installed here never moves or expires. Production
    /// installs go through [`Self::install_companion_chat_plan_with_timeout`]
    /// with the startup-frozen timeout. It compiles only for this crate's
    /// unit tests and for integration tests through the `test-support`
    /// feature, never into a production build.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_companion_chat_plan(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
    ) -> Result<bool, ServerError> {
        self.install_companion_chat_plan_inner(id, generation, plan, None)
    }

    /// Installs a validated plan and stamps the task deadline at Running
    /// entry from the timeout frozen at startup: the entry world time
    /// plus the minutes converted at 1200 ticks per minute, with a
    /// follow-tail plan keeping the zero exemption. This is the only
    /// install the runtime assembly drives; the runner state starts here.
    pub fn install_companion_chat_plan_with_timeout(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
        timeout: super::super::companion_runner::TaskTimeoutMinutes,
    ) -> Result<bool, ServerError> {
        self.install_companion_chat_plan_inner(id, generation, plan, Some(timeout.get()))
    }

    pub(super) fn install_companion_chat_plan_inner(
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
        // The start tick reads the settled world clock the expiry check
        // reads, so stamping and expiry can never disagree. It is read
        // before any reservation or commit, so a failed read leaves the
        // task, the chat record and the lifecycle quota untouched.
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
            super::super::companion_runner::task_deadline_ticks(
                start_tick,
                minutes,
                super::super::companion_runner::plan_follow_tail(&checked.steps),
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

    /// Advances every running companion task by one runner pass at a
    /// tick boundary: delivered path outcomes are applied first, then
    /// expiry, then step movement or interaction, in the Go tick order.
    /// Movement, mining and placement actions and path searches are
    /// returned as effects; the runtime runs the searches and hands their
    /// outcomes back no earlier than the next pass, so a search never
    /// moves a companion in the tick that issued it. Terminal effects finish through the existing
    /// finish path, which clears only the current task slot.
    pub fn advance_companion_runners(
        &mut self,
        delivered: Vec<CompanionPathOutcome>,
    ) -> Result<CompanionRunnerOutput, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        // Snapshot phase: every settled read happens while the view is
        // alive, including the tick-boundary path grids, so the apply
        // phase below never borrows the view and state at once.
        struct RunnerSnapshot {
            id: CompanionId,
            current: CompanionChatTask,
            steps: Vec<PlanStep>,
            position: [f32; 3],
            follow: FollowObservation,
            current_revisions: Vec<(domain::ChunkPos, u64)>,
            grid: Option<engine::native::contracts::pathfind::PathGrid>,
            stored: (usize, u64),
            interaction: InteractionObservation,
        }
        let snapshots: Vec<RunnerSnapshot> = {
            let view = self.settled_read()?;
            let mut ids: Vec<CompanionId> = view
                .actors()
                .iter()
                .filter_map(|actor| match actor.key {
                    ActorKey::Companion(id) if actor.lifecycle == ActorLifecycle::Active => {
                        Some(id)
                    }
                    _ => None,
                })
                .collect();
            ids.sort_by_key(|id| id.bytes());
            ids.dedup();
            let mut snapshots = Vec::new();
            for id in ids {
                let Some(current) = self.companion.chat.current_task(id).cloned() else {
                    continue;
                };
                if current.phase != super::super::companion_chat::CompanionChatPhase::Running {
                    continue;
                }
                let Some(actor) = view.actor(ActorKey::Companion(id)).cloned() else {
                    continue;
                };
                let position = actor.motion.position().get();
                let stored_task = self
                    .residents
                    .runtimes
                    .get(&ActorKey::Companion(id))
                    .and_then(|runtime| match &runtime.aux {
                        ActorAux::Companion { task, .. } => Some(task.clone()),
                        _ => None,
                    });
                let steps: Vec<PlanStep> = match &current.plan {
                    Some(plan) => plan.steps.clone(),
                    None => stored_task
                        .as_ref()
                        .map(Self::stored_plan_steps)
                        .unwrap_or_default(),
                };
                if steps.is_empty() {
                    continue;
                }
                let stored = stored_task
                    .as_ref()
                    .map(|task| {
                        (
                            usize::try_from(task.step_index.max(0)).unwrap_or(0),
                            task.deadline_ticks,
                        )
                    })
                    .unwrap_or((0, 0));
                let step_index = self
                    .companion
                    .runners
                    .get(&id)
                    .map_or(stored.0, TaskRunner::step_index);
                let follow = match steps.get(step_index) {
                    Some(PlanStep::Follow { player_id }) => {
                        let target = view.online_players().find_map(|player| {
                            let ActorKey::Player(session) = player.key else {
                                return None;
                            };
                            let record = self.sessions.get(&session)?;
                            (record.player_id == *player_id)
                                .then(|| (player.motion.position().get(), player.dimension))
                        });
                        match target {
                            Some((target_position, dimension)) if dimension == actor.dimension => {
                                FollowObservation::Online {
                                    position: target_position,
                                }
                            }
                            Some(_) => FollowObservation::Away { offline: false },
                            None => FollowObservation::Away { offline: true },
                        }
                    }
                    _ => FollowObservation::NotFollow,
                };
                let needs_grid = self
                    .companion
                    .runners
                    .get(&id)
                    .is_none_or(|runner| !runner.path_outstanding() && !runner.has_path());
                // Current revisions of the 3x3 chunk window around the
                // companion, for carried-path revalidation; a chunk
                // that is not Ready is simply absent and fails closed.
                let center_chunk = domain::ChunkPos::new(
                    (position[0].floor() as i32).div_euclid(16),
                    (position[2].floor() as i32).div_euclid(16),
                );
                let mut current_revisions = Vec::with_capacity(9);
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let chunk =
                            domain::ChunkPos::new(center_chunk.x() + dx, center_chunk.z() + dz);
                        let key = ChunkKey {
                            dimension: actor.dimension,
                            pos: chunk,
                        };
                        if let Some(revision) = view.ready_chunk_revision(key) {
                            current_revisions.push((chunk, revision));
                        }
                    }
                }
                let interaction = match steps.get(step_index) {
                    Some(step @ (PlanStep::Mine { .. } | PlanStep::Place { .. })) => {
                        Self::interaction_observation(
                            &view,
                            id,
                            actor.dimension,
                            center_chunk,
                            step,
                        )
                    }
                    _ => InteractionObservation::default(),
                };
                let grid = if needs_grid {
                    super::super::companion_runner::build_path_grid(
                        &view,
                        actor.dimension,
                        super::super::companion_runner::standing_cell(position),
                    )
                } else {
                    None
                };
                snapshots.push(RunnerSnapshot {
                    id,
                    current,
                    steps,
                    position,
                    follow,
                    current_revisions,
                    grid,
                    stored,
                    interaction,
                });
            }
            snapshots
        };
        let world_time = self.settled_read()?.world_time();
        let tick = self.next_tick;
        // Apply phase: pure runner transitions, then the effects.
        let mut output = CompanionRunnerOutput::default();
        for mut snapshot in snapshots {
            let id = snapshot.id;
            let mut grid = snapshot.grid.take();
            let generation = snapshot.current.generation;
            self.companion.runners.entry(id).or_insert_with(|| {
                TaskRunner::restored(generation, snapshot.stored.0, snapshot.stored.1)
            });
            let mut finished = false;
            for outcome in delivered.iter().filter(|outcome| outcome.companion == id) {
                let effects = self
                    .companion
                    .runners
                    .get_mut(&id)
                    .expect("runner present")
                    .on_path_outcome(tick, outcome.generation, outcome.outcome.clone());
                for effect in effects {
                    if let RunnerEffect::Finish(state) = effect {
                        self.finish_companion_chat_task(id, generation, state)?;
                        finished = true;
                    }
                }
                if finished {
                    break;
                }
            }
            if finished {
                continue;
            }
            let effects = self
                .companion
                .runners
                .get_mut(&id)
                .expect("runner present")
                .on_tick(
                    &snapshot.steps,
                    &RunnerTick {
                        tick,
                        world_time,
                        position: snapshot.position,
                        follow: snapshot.follow,
                        current_revisions: snapshot.current_revisions,
                        interaction: snapshot.interaction,
                    },
                );
            for effect in effects {
                match effect {
                    RunnerEffect::RequestPath { goal, .. } => match grid.take() {
                        Some(grid) => output.path_requests.push(CompanionPathRequest {
                            companion: id,
                            generation,
                            start: super::super::companion_runner::standing_cell(snapshot.position),
                            goal,
                            grid,
                        }),
                        None => {
                            if let Some(runner) = self.companion.runners.get_mut(&id) {
                                runner.defer_outstanding();
                            }
                        }
                    },
                    RunnerEffect::Move(action) | RunnerEffect::Interact(action) => {
                        output.actions.push((id, action));
                    }
                    RunnerEffect::StepProgress { step_index } => {
                        if let Some(runtime) =
                            self.residents.runtimes.get_mut(&ActorKey::Companion(id))
                            && let ActorAux::Companion { task, .. } = &mut runtime.aux
                        {
                            task.step_index = i32::try_from(step_index).unwrap_or(i32::MAX);
                        }
                        let companion = self
                            .companion
                            .chat
                            .speaker(id)
                            .expect("configured companion has a speaker");
                        self.companion
                            .chat
                            .push_decided(DecidedChatFact::broadcast(
                                snapshot.current.issuer.player_id,
                                snapshot.current.issuer.player_name.clone(),
                                ChatBody::Task {
                                    companion,
                                    command: snapshot.current.command.clone(),
                                    state: TaskState::Progress,
                                },
                            ))?;
                    }
                    RunnerEffect::Finish(state) => {
                        self.finish_companion_chat_task(id, generation, state)?;
                        break;
                    }
                }
            }
        }
        Ok(output)
    }

    /// Settled observations for a companion's current mine or place step.
    ///
    /// Every read is bounded: the approach goal inspects at most 36 cells
    /// of the companion's 3x3 chunk window, and the remaining fields read
    /// the target cell, the mining progress and the inventory once. Cells
    /// above or below the world read as air, as the Go chunk view does;
    /// cells in a chunk outside the window or not Ready are unreadable.
    pub(super) fn interaction_observation(
        view: &AuthorityReadView<'_>,
        id: CompanionId,
        dimension: Dimension,
        center_chunk: domain::ChunkPos,
        step: &PlanStep,
    ) -> InteractionObservation {
        let (target, place_block) = match *step {
            PlanStep::Mine { x, y, z } => (BlockPos::new(x, y, z), None),
            PlanStep::Place { x, y, z, block } => (
                BlockPos::new(x, y, z),
                Some(super::super::companion_runner::plan_block_id(block)),
            ),
            PlanStep::GoTo { .. } | PlanStep::Follow { .. } => {
                return InteractionObservation::default();
            }
        };
        let key = ActorKey::Companion(id);
        let window_block = |cell: BlockPos| -> Option<u16> {
            if !(-64..320).contains(&cell.y()) {
                return Some(0);
            }
            let chunk = domain::ChunkPos::new(cell.x().div_euclid(16), cell.z().div_euclid(16));
            if (chunk.x() - center_chunk.x()).abs() > 1 || (chunk.z() - center_chunk.z()).abs() > 1
            {
                return None;
            }
            view.ready_chunk_revision(ChunkKey {
                dimension,
                pos: chunk,
            })?;
            view.observation(dimension, cell)
                .map(|observed| observed.block)
        };
        let approach_goal = super::super::companion_runner::interaction_goal(target, window_block);
        let target_block = view
            .observation(dimension, target)
            .map(|observed| observed.block);
        let mining = view
            .mining(key)
            .filter(|progress| progress.dimension == dimension)
            .map(|progress| MiningObservation {
                target: progress.target,
                elapsed: progress.elapsed,
                required: progress.required,
            });
        // Capacity is judged only on saturated progress on this target, by
        // the same resolver the mining provider settles with: its capacity
        // refusal is the exact condition that keeps the block in place. The
        // saturation check also keeps the resolver off every other tick; an
        // unbreakable block resolves to a protected-block refusal, never to
        // a capacity one.
        let capacity_exceeded = mining.is_some_and(|progress| {
            progress.target == target
                && progress.elapsed == progress.required
                && matches!(
                    super::super::mutation::resolve_companion_mine(id, target, view),
                    Err(RuleReject::Wire(RejectReason::HotbarFull))
                )
        });
        let holds_item = place_block
            .and_then(super::super::mutation::block_drop)
            .zip(view.inventory(key))
            .is_some_and(|(item, inventory)| {
                inventory
                    .slots
                    .iter()
                    .any(|slot| slot.item == item && slot.count > 0)
            });
        let tunables = view.environment().map(|environment| environment.tunables);
        InteractionObservation {
            approach_goal,
            target_block,
            mining,
            capacity_exceeded,
            holds_item,
            eye_height: tunables.map_or(0.0, |tunables| tunables.eye_height()),
            reach: tunables.map_or(0.0, |tunables| tunables.interaction_reach()),
        }
    }

    /// Converts a stored running task's steps back to checked plan
    /// steps for the runner, in their original order and positions, so
    /// the stored step index keeps naming the same step for any step
    /// mix, mine and place steps included; unknown kinds are skipped
    /// rather than invented.
    pub(super) fn stored_plan_steps(task: &StoredCompanionTask) -> Vec<PlanStep> {
        task.plan_steps
            .iter()
            .filter_map(|step| match *step {
                StoredPlanStep::GoTo(target) => Some(PlanStep::GoTo {
                    x: target.x(),
                    y: target.y(),
                    z: target.z(),
                }),
                StoredPlanStep::Mine(target) => Some(PlanStep::Mine {
                    x: target.x(),
                    y: target.y(),
                    z: target.z(),
                }),
                StoredPlanStep::Place { target, block } => Some(PlanStep::Place {
                    x: target.x(),
                    y: target.y(),
                    z: target.z(),
                    block: Self::plan_block_from_stored_id(block)?,
                }),
                StoredPlanStep::Follow(player_id) => Some(PlanStep::Follow {
                    player_id: PlayerId::try_from_bytes(player_id.to_bytes()).ok()?,
                }),
            })
            .collect()
    }

    /// Reverse of the place-block table: the stored block id back to
    /// the checked plan block. Ids outside the table have no plan
    /// form, matching the forward table's closed registry.
    pub(super) fn plan_block_from_stored_id(block: u16) -> Option<PlanBlock> {
        Some(match block {
            21 => PlanBlock::Brick,
            11 => PlanBlock::Chest,
            24 => PlanBlock::Clay,
            13 => PlanBlock::Cobblestone,
            3 => PlanBlock::Dirt,
            9 => PlanBlock::Furnace,
            20 => PlanBlock::Glass,
            4 => PlanBlock::Grass,
            16 => PlanBlock::Gravel,
            10 => PlanBlock::IronBlock,
            19 => PlanBlock::Leaves,
            12 => PlanBlock::LightBlock,
            26 => PlanBlock::MossyCobblestone,
            17 => PlanBlock::OakLog,
            18 => PlanBlock::OakPlanks,
            23 => PlanBlock::RoofTile,
            15 => PlanBlock::Sand,
            14 => PlanBlock::SmoothStone,
            25 => PlanBlock::SnowBlock,
            2 => PlanBlock::Stone,
            6 => PlanBlock::StoneBrick,
            22 => PlanBlock::WhiteWool,
            45 => PlanBlock::Workbench,
            _ => return None,
        })
    }

    /// Finishes a chat task with a terminal lifecycle state.
    ///
    /// Only completed and timed-out finish a `Running` task while failed
    /// finishes a `Planning` or `Running` task; any other state is refused
    /// before mutation and stale generations return `false`. The original
    /// captured issuer and command emit the terminal broadcast even when the
    /// issuer has since retired. Success clears the current task, this
    /// companion's held controls, path, mining target and progress, running
    /// task state, and already queued action envelopes, while the pending
    /// FIFO is preserved for the next tick's promotion. No deadline policy
    /// or model outcome is fabricated here.
    pub fn finish_companion_chat_task(
        &mut self,
        id: CompanionId,
        generation: u64,
        state: TaskState,
    ) -> Result<bool, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        match state {
            TaskState::Completed | TaskState::TimedOut | TaskState::Failed(_) => {}
            TaskState::Started | TaskState::Progress | TaskState::Stopped => {
                return Err(ServerError::InvalidInput {
                    field: "companion_chat_state",
                });
            }
        }
        if !self.companion.chat.is_configured(id) {
            return Ok(false);
        }
        if self
            .companion
            .chat
            .peek_finishable(id, generation, state)
            .is_none()
        {
            return Ok(false);
        }
        // Unlike install, the terminal hook needs no live companion actor or
        // runtime: a matching phase and generation terminates the current
        // task, emits the original issuer fact, and clears whatever runtime
        // is still present on a best-effort basis.
        self.reserve_chat_lifecycle_slot()?;
        let Some(finished) = self.companion.chat.commit_finish(id, generation, state) else {
            return Ok(false);
        };
        self.companion.runners.remove(&id);
        self.clear_finished_companion_runtime(id, state);
        let companion = self
            .companion
            .chat
            .speaker(id)
            .expect("configured companion has a speaker");
        self.companion
            .chat
            .push_decided(DecidedChatFact::broadcast(
                finished.issuer.player_id,
                finished.issuer.player_name,
                ChatBody::Task {
                    companion,
                    command: finished.command,
                    state,
                },
            ))?;
        self.companion.chat.reserve_external_lifecycle()?;
        Ok(true)
    }

    /// Reserves one external lifecycle fact slot before any task mutation.
    ///
    /// Checks the four-fact quota, the decided buffer ceiling for the already
    /// staged chat plus the new fact, and the event-id headroom for the same
    /// bound. Stale or invalid callers never reach this reservation, so they
    /// consume no quota.
    pub(super) fn reserve_chat_lifecycle_slot(&self) -> Result<(), ServerError> {
        if self.companion.chat.external_lifecycle_used() >= MAX_EXTERNAL_LIFECYCLE {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_EXTERNAL_LIFECYCLE,
                observed: self.companion.chat.external_lifecycle_used() + 1,
            });
        }
        let staged = self.companion.chat_queue.len();
        let decided = self.companion.chat.decided.len();
        let total = decided
            .checked_add(staged)
            .and_then(|pending| pending.checked_add(1))
            .ok_or(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_DECIDED_FACTS,
                observed: usize::MAX,
            })?;
        if total > MAX_DECIDED_FACTS {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_DECIDED_FACTS,
                observed: total,
            });
        }
        let usable = u64::MAX.saturating_sub(self.companion.next_chat_event_id);
        if (total as u64) > usable {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: usize::MAX,
                observed: usize::MAX,
            });
        }
        Ok(())
    }

    /// Maps a checked agent plan into the stored companion task shape.
    ///
    /// Go-to, mine, place, and terminal-follow steps become stored kinds
    /// 1..4 through the shared place-block table. The caller stamps the
    /// deadline: the install seam without timeout minutes keeps zero,
    /// the runner seam passes the Running-entry deadline.
    pub(super) fn map_chat_plan_to_stored(
        plan: &AgentPlan,
        command: &CommandText,
        start_tick: u64,
        deadline_ticks: u64,
    ) -> StoredCompanionTask {
        let steps = plan
            .steps
            .iter()
            .map(|step| match step {
                PlanStep::GoTo { x, y, z } => StoredPlanStep::GoTo(BlockPos::new(*x, *y, *z)),
                PlanStep::Mine { x, y, z } => StoredPlanStep::Mine(BlockPos::new(*x, *y, *z)),
                PlanStep::Place { x, y, z, block } => StoredPlanStep::Place {
                    target: BlockPos::new(*x, *y, *z),
                    block: super::super::companion_runner::plan_block_id(*block),
                },
                PlanStep::Follow { player_id } => {
                    StoredPlanStep::Follow(StoredPlayerId::from_bytes(player_id.bytes()))
                }
            })
            .collect();
        StoredCompanionTask {
            command: command.as_str().to_owned(),
            plan_steps: steps,
            step_index: 0,
            state: COMPANION_TASK_RUNNING,
            start_tick,
            deadline_ticks,
            fail_reason: 0,
        }
    }

    /// Clears one companion's terminal-scoped runtime and queued envelopes.
    ///
    /// Reuses the stop-scoped clearing, then records the exact terminal
    /// stored task state and failure reason: completed and timed-out keep a
    /// zero reason while each closed failure maps to its stored reason.
    pub(super) fn clear_finished_companion_runtime(&mut self, id: CompanionId, state: TaskState) {
        self.clear_stopped_companion_runtime(id);
        let (stored_state, fail_reason) = match state {
            TaskState::Completed => (COMPANION_TASK_COMPLETED, COMPANION_TASK_FAIL_NONE),
            TaskState::TimedOut => (COMPANION_TASK_TIMED_OUT, COMPANION_TASK_FAIL_NONE),
            TaskState::Failed(TaskFailure::PlannerUnavailable) => (
                COMPANION_TASK_FAILED,
                COMPANION_TASK_FAIL_PLANNER_UNAVAILABLE,
            ),
            TaskState::Failed(TaskFailure::InvalidPlan) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_INVALID_PLAN)
            }
            TaskState::Failed(TaskFailure::PathUnreachable) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_PATH_UNREACHABLE)
            }
            TaskState::Failed(TaskFailure::WorldChanged) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_WORLD_CHANGED)
            }
            TaskState::Failed(TaskFailure::InventoryFull) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_INVENTORY_FULL)
            }
            TaskState::Started | TaskState::Progress | TaskState::Stopped => {
                unreachable!("terminal state validated above")
            }
        };
        if let Some(runtime) = self.residents.runtimes.get_mut(&ActorKey::Companion(id))
            && let ActorAux::Companion { task, .. } = &mut runtime.aux
        {
            task.state = stored_state;
            task.fail_reason = fail_reason;
        }
    }

    /// Takes the per-session publication views for one projection pass.
    pub(crate) fn take_session_views(&mut self) -> BTreeMap<SessionKey, SessionView> {
        std::mem::take(&mut self.session_views)
    }

    /// Returns the projection-updated publication views.
    pub(crate) fn restore_session_views(&mut self, views: BTreeMap<SessionKey, SessionView>) {
        self.session_views = views;
    }

    /// Committed resident actor records in physical slot order.
    pub(crate) fn resident_actors(&self) -> &[ActorRecord] {
        &self.residents.actors
    }

    /// Committed resident inventory records.
    pub(crate) fn resident_inventories(&self) -> &BTreeMap<ActorKey, InventoryRecord> {
        &self.residents.inventories
    }

    /// Borrows committed runtime flags before tick-result capture consumes reset.
    /// The projection loan ends before either source reset owner can mutate them.
    pub(crate) fn resident_runtimes(&self) -> &BTreeMap<ActorKey, ActorRuntime> {
        &self.residents.runtimes
    }

    /// Committed resident projectile records.
    pub(crate) fn resident_projectiles(&self) -> &[ProjectileRecord] {
        &self.residents.projectiles
    }

    /// The live container record a reference names, Ready-chunk state before
    /// any sparse fixture owner.
    pub(crate) fn resident_container(&self, reference: ContainerRef) -> Option<ContainerRecord> {
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: reference.chunk(),
        };
        if let Some(state) = self.residents.container_chunks.get(&key) {
            return state.record(key, reference);
        }
        self.residents.containers.get(&reference).cloned()
    }

    /// Validate the bounded current views after all resident settlement.
    /// Only invalidation produces a close fact; explicit close and replacement
    /// already removed their lease and must not acquire an inferred notice.
    pub(crate) fn invalidate_container_views(&mut self) -> BTreeMap<SessionKey, ContainerRef> {
        let read = self.settled_read().expect("healthy publication authority");
        let mut invalid = BTreeMap::new();
        for (&session, &lease) in &self.views {
            let reference = lease.reference();
            let valid = (|| {
                let actor = read.actor(ActorKey::Player(session))?;
                if actor.lifecycle != ActorLifecycle::Active
                    || actor.dimension != Dimension::OVERWORLD
                {
                    return None;
                }
                let key = ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: reference.chunk(),
                };
                if !read.ready_chunk(key) {
                    return None;
                }
                let cell = self
                    .residents
                    .container_chunks
                    .get(&key)?
                    .position(key, reference)?;
                let tunables = read.environment()?.tunables;
                let position = actor.motion.position().get();
                let dx = (cell.x() as f32 + 0.5) - position[0];
                let dy = (cell.y() as f32 + 0.5) - (position[1] + tunables.eye_height());
                let dz = (cell.z() as f32 + 0.5) - position[2];
                // Preserve source float32 vector length and inclusive reach.
                ((dx * dx + dy * dy + dz * dz).sqrt() <= tunables.interaction_reach()).then_some(())
            })()
            .is_some();
            if !valid {
                invalid.insert(session, reference);
            }
        }
        for session in invalid.keys() {
            self.views.remove(session);
        }
        invalid
    }

    /// The committed viewer lease one session holds, if any.
    pub(crate) fn committed_lease(&self, session: SessionKey) -> Option<ViewLease> {
        self.views.get(&session).copied()
    }

    /// The committed revision of a Ready chunk column, if it is resident.
    pub(crate) fn ready_chunk_current_revision(&self, key: ChunkKey) -> Option<u64> {
        self.residents.ready.get(&key).map(|chunk| chunk.revision)
    }

    /// The transient grazing observation of one passive actor.
    pub(crate) fn resident_grazing(&self, id: domain::PassiveId) -> bool {
        self.residents
            .runtimes
            .get(&ActorKey::Passive(id))
            .is_some_and(|runtime| {
                matches!(
                    &runtime.aux,
                    ActorAux::Passive {
                        graze_at: Some(_),
                        ..
                    }
                )
            })
    }

    /// Builds the wire-shaped chunk snapshot event of one Ready column from
    /// the authoritative body. The sections equal the committed blocks; a
    /// column that cannot cross the checked network boundary yields no event
    /// so a publication never fails at encode time.
    #[cfg(test)]
    pub(crate) fn chunk_snapshot_event(&self, key: ChunkKey) -> Option<domain::ChunkSnapshot> {
        self.chunk_snapshot_publication(key)
            .ok()
            .flatten()
            .map(|(snapshot, _)| snapshot)
    }

    /// Keeps unavailable terrain distinct from a checked network refusal.
    /// The source selector owns recipient-local closure after a malformed Ready capture.
    pub(crate) fn chunk_snapshot_publication(
        &self,
        key: ChunkKey,
    ) -> Result<Option<(domain::ChunkSnapshot, usize)>, ServerError> {
        let Some(chunk) = self.residents.ready.get(&key) else {
            return Ok(None);
        };
        let view = chunk.capture(
            self.residents.drops.get(&key),
            self.residents.container_chunks.get(&key),
        );
        view.network_snapshot().map(Some)
    }
}
impl AuthorityState {
    pub fn drain_companions(&mut self, max: usize) -> Vec<CompanionActionEnvelope> {
        let count = max.min(self.companion.action_inbox.len());
        self.companion
            .action_inbox
            .drain(..count)
            .map(|queued| queued.envelope)
            .collect()
    }
}
