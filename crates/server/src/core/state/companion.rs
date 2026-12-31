use super::super::companion_chat::{
    Addressed, CompanionChatBook, CompanionChatIssuer, CompanionChatQueueView, CompanionChatTask,
    DecidedChatFact, MAX_DECIDED_FACTS, MAX_EXTERNAL_LIFECYCLE, is_stop_command,
    parse_chat_address,
};
use super::super::companion_runner::{
    CompanionPathOutcome, CompanionPathRequest, CompanionRunnerOutput, FollowObservation,
    InteractionObservation, MiningObservation, RunnerEffect, RunnerSubmission, RunnerTick,
    TaskRunner,
};
use super::*;

#[path = "companion/chat.rs"]
mod chat;
#[path = "companion/lifecycle.rs"]
mod lifecycle;
#[path = "companion/planning.rs"]
mod planning;
#[path = "companion/runner.rs"]
mod runner;
#[path = "companion/slash_commands.rs"]
mod slash_commands;

pub(super) const CHAT_QUEUE_CAP: usize = 256;

pub(super) struct StagedChat {
    pub(super) session: SessionKey,
    pub(super) player_id: PlayerId,
    pub(super) display_name: DisplayName,
    pub(super) text: CommandText,
}

pub(super) struct QueuedCompanion {
    envelope: CompanionActionEnvelope,
}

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
            envelope: candidate,
        });
        Ok(CompanionReceipt::new(self.next_tick, next))
    }

    /// Submits one task runner pass's actions through `submit_companion` with core-minted provenance.
    /// Per-action refusals are reported and skipped; a non-Running authority refuses the whole call unchanged.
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
                Err(error @ ServerError::InvalidState { .. }) => return Err(error),
                Err(error) => submission.refused.push((companion, error)),
            }
        }
        Ok(submission)
    }

    pub(super) fn runner_envelope(
        &mut self,
        companion: CompanionId,
        generation: u64,
        action: CompanionAction,
    ) -> Result<CompanionActionEnvelope, ServerError> {
        pub(super) fn runner_uuid(kind: u8, value: u64) -> [u8; 16] {
            let mut bytes = [0u8; 16];
            bytes[0] = kind;
            bytes[6] = 0x40;
            bytes[8..16].copy_from_slice(&value.to_be_bytes());
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            bytes
        }
        self.companion.runner_action_serial = self.companion.runner_action_serial.saturating_add(1);
        CompanionActionEnvelope::try_new(CompanionActionEnvelopeParts {
            companion_id: companion,
            source_tick: self.next_tick,
            request_id: AgentRequestId::try_from_bytes(runner_uuid(
                0x52,
                self.companion.runner_action_serial,
            ))?,
            run_id: RunId::try_from_bytes(runner_uuid(0x72, generation))?,
            snapshot_id: SnapshotId::try_from_bytes(runner_uuid(0x73, generation))?,
            generation,
            attempt: 1,
            snapshot_digest: [0; 32],
            action,
        })
    }
}
impl AuthorityState {
    pub(crate) fn take_session_views(&mut self) -> BTreeMap<SessionKey, SessionView> {
        std::mem::take(&mut self.session_views)
    }

    pub(crate) fn restore_session_views(&mut self, views: BTreeMap<SessionKey, SessionView>) {
        self.session_views = views;
    }

    pub(crate) fn queue_cooldown_clears(
        &mut self,
        session: SessionKey,
        groups: Vec<domain::CooldownGroup>,
    ) {
        for group in groups {
            self.pending_cooldown_clears.push((session, group));
        }
    }

    pub(crate) fn take_pending_cooldown_clears(
        &mut self,
    ) -> Vec<(SessionKey, domain::CooldownGroup)> {
        std::mem::take(&mut self.pending_cooldown_clears)
    }

    pub(crate) fn resident_actors(&self) -> &[ActorRecord] {
        &self.residents.actors
    }

    pub(crate) fn resident_inventories(&self) -> &BTreeMap<ActorKey, InventoryRecord> {
        &self.residents.inventories
    }

    pub(crate) fn resident_runtimes(&self) -> &BTreeMap<ActorKey, ActorRuntime> {
        &self.residents.runtimes
    }

    pub(crate) fn resident_projectiles(&self) -> &[ProjectileRecord] {
        &self.residents.projectiles
    }

    pub fn resident_falling_blocks(&self) -> &[FallingBlockRecord] {
        &self.residents.falling_blocks
    }

    pub fn resident_primed_tnts(&self) -> &[PrimedTntRecord] {
        &self.residents.primed_tnts
    }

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
                let eye_height = crate::core::actor_motion::actor_eye_height(
                    &read,
                    ActorKey::Player(session),
                    tunables.eye_height(),
                );
                let dx = (cell.x() as f32 + 0.5) - position[0];
                let dy = (cell.y() as f32 + 0.5) - (position[1] + eye_height);
                let dz = (cell.z() as f32 + 0.5) - position[2];
                ((dx * dx + dy * dy + dz * dz).sqrt() <= tunables.interaction_reach()).then_some(())
            })()
            .is_some();
            if !valid {
                invalid.insert(session, reference);
            }
        }
        for &session in invalid.keys() {
            self.views.remove(&session);
            let actor = ActorKey::Player(session);
            if let Some(runtime) = self.residents.runtimes.get_mut(&actor) {
                runtime.drag = None;
            }
            let leftover = if let Some(inv) = self.residents.inventories.get_mut(&actor)
                && inv.carried.item != domain::items::ITEM_NONE
                && inv.carried.count > 0
            {
                let (slots, leftover) = crate::rules::menu::transfer::insert_into_inventory(
                    inv.slots.clone(),
                    inv.carried.clone(),
                );
                inv.slots = slots;
                let has_leftover = leftover.item != domain::items::ITEM_NONE && leftover.count > 0;
                inv.carried = leftover.clone();
                has_leftover.then_some(leftover)
            } else {
                None
            };
            if let Some(stack) = leftover
                && self.try_drop_carried_overflow(session, stack)
                && let Some(inv) = self.residents.inventories.get_mut(&actor)
            {
                inv.carried = storage::ItemStack::default();
            }
        }
        invalid
    }

    fn try_drop_carried_overflow(
        &mut self,
        session: SessionKey,
        stack: storage::ItemStack,
    ) -> bool {
        let actor_key = ActorKey::Player(session);
        let Some(actor) =
            self.residents.actors.iter().find(|record| {
                record.key == actor_key && record.lifecycle == ActorLifecycle::Active
            })
        else {
            return false;
        };
        let Ok((chunk_key, _)) = drop_store::location(actor.dimension, actor.motion.position())
        else {
            return false;
        };
        if !self
            .residents
            .ready
            .get(&chunk_key)
            .is_some_and(|chunk| chunk.revision < u64::MAX)
        {
            return false;
        }
        let pickup_delay = self.residents.environment.as_ref().map_or(
            RuleTunables::source_defaults().player_drop_pickup_delay_ticks(),
            |env| env.tunables.player_drop_pickup_delay_ticks(),
        );
        let Ok(batch) = DropBatch::try_new(
            DropSource::Panel {
                session,
                sequence: self.next_tick,
            },
            actor.dimension,
            actor.motion.position(),
            vec![stack],
            pickup_delay,
        ) else {
            return false;
        };
        let mut next_drops = self
            .residents
            .drops
            .get(&chunk_key)
            .cloned()
            .unwrap_or_else(|| {
                DropState::new(
                    chunk_key,
                    std::array::from_fn(|_| storage::DropSlot::default()),
                )
            });
        if next_drops.insert(chunk_key, &batch).is_err() {
            return false;
        }
        let dirty = next_drops.dirty;
        next_drops.dirty = false;
        self.residents.drops.insert(chunk_key, next_drops);
        let chunk = self
            .residents
            .ready
            .get_mut(&chunk_key)
            .expect("validated ready chunk");
        chunk.finish_tick(dirty);
        self.acquisition.committed(
            chunk_key,
            chunk.generation,
            chunk.revision,
            chunk.payload_estimate(),
        );
        true
    }

    pub(crate) fn committed_lease(&self, session: SessionKey) -> Option<ViewLease> {
        self.views.get(&session).copied()
    }

    pub(crate) fn ready_chunk_current_revision(&self, key: ChunkKey) -> Option<u64> {
        self.residents.ready.get(&key).map(|chunk| chunk.revision)
    }

    #[cfg(test)]
    pub(crate) fn chunk_snapshot_event(&self, key: ChunkKey) -> Option<domain::ChunkSnapshot> {
        self.chunk_snapshot_publication(key)
            .ok()
            .flatten()
            .map(|(snapshot, _)| snapshot)
    }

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
