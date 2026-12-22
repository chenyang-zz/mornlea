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

#[path = "companion/chat.rs"]
mod chat;
#[path = "companion/lifecycle.rs"]
mod lifecycle;
#[path = "companion/planning.rs"]
mod planning;
#[path = "companion/runner.rs"]
mod runner;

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
            let actor = ActorKey::Player(*session);
            if let Some(runtime) = self.residents.runtimes.get_mut(&actor) {
                runtime.drag = None;
            }
            if let Some(inv) = self.residents.inventories.get_mut(&actor)
                && inv.carried.item != domain::items::ITEM_NONE
                && inv.carried.count > 0
            {
                let (slots, leftover) =
                    crate::rules::menu::transfer::insert_into_inventory(inv.slots, inv.carried);
                inv.slots = slots;
                inv.carried = leftover;
            }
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
