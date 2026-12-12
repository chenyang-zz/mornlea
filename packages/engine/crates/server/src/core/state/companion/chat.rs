use super::*;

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
    pub(in super::super) fn apply_chat_stop(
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
    pub(in super::super) fn clear_stopped_companion_runtime(&mut self, id: CompanionId) {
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
    pub(in super::super) fn capture_chat_issuer(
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
    pub(in super::super) fn capture_look_hit(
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
    pub(in super::super) fn chat_cell_solid(block: u16) -> bool {
        if block == 0 || (27..=34).contains(&block) {
            return false;
        }
        !(62..=69).contains(&block) || block.is_multiple_of(2)
    }
}
