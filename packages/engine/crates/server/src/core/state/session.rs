//! Session identity, admission, sequencing, and retirement ownership.
use super::companion_state::{CHAT_QUEUE_CAP, StagedChat};
use super::player_values::{canonical_player, checked_player_save};
use super::*;

impl AuthorityState {
    pub fn allocate(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
    ) -> Result<SessionKey, ServerError> {
        let _ = kind;
        if self.source_player_radius.is_some() {
            return Err(ServerError::InvalidInput {
                field: "background_login_required",
            });
        }
        self.reserve(login, SessionPhase::Active)
    }

    pub fn prepare(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
    ) -> Result<SessionKey, ServerError> {
        let _ = kind;
        self.reserve(login, SessionPhase::Prepared)
    }

    /// Online membership only changes between ticks. Install, activate and
    /// retire share this guard; a mid-tick call is a typed refusal that leaves
    /// state unchanged and never fences the server.
    pub(super) fn require_between_ticks(&self) -> Result<(), ServerError> {
        if self.tick_running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        Ok(())
    }

    pub fn install(
        &mut self,
        session: SessionKey,
        loaded: Option<PlayerSave>,
    ) -> Result<(), ServerError> {
        self.require_between_ticks()?;
        if self.player_persistence.is_some() {
            return self.install_player_cache(session, loaded);
        }
        let player_id = self
            .sessions
            .get(&session)
            .filter(|record| record.phase == SessionPhase::Prepared)
            .map(|record| record.player_id)
            .ok_or(ServerError::StaleSession { session })?;
        let display_name = self
            .sessions
            .get(&session)
            .map(|record| record.display_name.clone())
            .unwrap_or_default();
        let loaded_current = loaded.is_some();
        let save = match loaded {
            None => canonical_player(player_id, &display_name)?,
            Some(stored) => {
                if stored.player_id.to_bytes() != player_id.bytes() {
                    return Err(ServerError::InvalidInput { field: "player_id" });
                }
                checked_player_save(stored)?
            }
        };
        let record = self
            .sessions
            .get_mut(&session)
            .ok_or(ServerError::StaleSession { session })?;
        if record.phase != SessionPhase::Prepared {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        record.body = Some(save);
        record.loaded_current = loaded_current;
        Ok(())
    }

    pub fn activate(&mut self, session: SessionKey) -> Result<(), ServerError> {
        self.require_between_ticks()?;
        let record = self
            .sessions
            .get(&session)
            .ok_or(ServerError::StaleSession { session })?;
        if record.phase != SessionPhase::Prepared || record.body.is_none() {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if let Some(radius) = self.source_player_radius {
            if let Some(error) = self.tick_failure {
                return Err(error);
            }
            if self.phase != ServerPhase::Running {
                return Err(ServerError::InvalidState { phase: self.phase });
            }
            let dimension = domain::Dimension::new(
                u8::try_from(self.metadata.spawn_dimension).map_err(|_| ServerError::Internal {
                    invariant: "source player spawn metadata",
                })?,
            )
            .map_err(|_| ServerError::Internal {
                invariant: "source player spawn metadata",
            })?;
            let anchor =
                domain::ChunkPos::new(self.metadata.spawn_anchor.x, self.metadata.spawn_anchor.z);
            let prepared = super::super::source_player_restore::prepare(
                session,
                record.body.as_ref().unwrap(),
                record.loaded_current,
                dimension,
                anchor,
                radius,
                &self.settled_read()?,
            )?;
            let key = ActorKey::Player(session);
            if self.residents.actors.iter().any(|actor| actor.key == key)
                || self.residents.inventories.contains_key(&key)
                || self.residents.runtimes.contains_key(&key)
                || self.source_players.entries.contains_key(&session)
            {
                return Err(ServerError::Internal {
                    invariant: "source player registration",
                });
            }
            // The live book is sized by the structural player ceiling; a full
            // book is a typed player-plane refusal, not an internal fault.
            let live = self.source_players.entries.len();
            if live >= usize::from(MAX_PLAYERS) {
                return Err(ServerError::Capacity {
                    resource: Resource::Players,
                    limit: usize::from(MAX_PLAYERS),
                    observed: live + 1,
                });
            }
            self.confirm_player_cache(session)?;
            // All checked construction precedes the owner transfer and Active handoff.
            let slot = self.residents.actors.len();
            self.residents.actors.push(prepared.seeded.actor);
            self.residents
                .inventories
                .insert(key, prepared.seeded.inventory);
            self.residents.runtimes.insert(key, prepared.runtime);
            self.residents.player_slots.insert(session, slot);
            self.source_players.entries.insert(session, prepared.entry);
        }
        self.sessions.get_mut(&session).unwrap().phase = SessionPhase::Active;
        Ok(())
    }

    pub fn session(&self, key: SessionKey) -> Option<SessionFacts> {
        self.sessions.get(&key).map(|record| SessionFacts {
            player_id: record.player_id,
            phase: record.phase,
            last_applied_sequence: record.last_applied_sequence,
            next_arrival: record.next_arrival,
        })
    }

    /// Live session keys the runtime retires before the final shutdown tick.
    ///
    /// Order is ascending by key so teardown is deterministic. Retired
    /// sessions are already absent from this set.
    pub fn sessions_for_shutdown(&self) -> Vec<SessionKey> {
        self.current_sessions.iter().copied().collect()
    }

    /// Retires one session between ticks. A call while a tick holds the
    /// resident loan refuses with `InvalidState` and changes nothing: the
    /// loaned resident set would otherwise carry the retired actor back.
    /// Core retirement releases the player's actor; persistence only
    /// snapshots it first.
    pub fn retire(&mut self, key: SessionKey, _reason: CloseReason) -> Result<(), ServerError> {
        // Checked before the cache snapshot and not via `fail_tick`: during a
        // tick the slots are loaned out, and a cache read would fence the server.
        self.require_between_ticks()?;
        // A stale transport close is an ordinary refusal, before source capture can fail hard.
        if !self
            .sessions
            .get(&key)
            .is_some_and(|record| record.phase != SessionPhase::Retired)
        {
            return Err(ServerError::StaleSession { session: key });
        }
        // A corrupt slot index would make the release below remove the wrong
        // actor or none; verify it before anything mutates.
        let slot = match self.retired_player_slot(key) {
            Ok(slot) => slot,
            Err(error) => return Err(self.fail_tick(error)),
        };
        if let Err(error) = self.retire_player_cache(key) {
            return Err(self.fail_tick(error));
        }
        let record = self
            .sessions
            .get_mut(&key)
            .ok_or(ServerError::StaleSession { session: key })?;
        if record.phase == SessionPhase::Retired {
            return Err(ServerError::StaleSession { session: key });
        }
        record.phase = SessionPhase::Retired;
        record.outbox_closed = true;
        self.current_sessions.remove(&key);
        self.occupied = self.occupied.saturating_sub(1);
        // The publication view belongs to the live session only.
        self.session_views.remove(&key);
        // Sleep participation belongs to the live session. The player's actor
        // and per-player lanes are released below; durable respawn anchors
        // stay with the snapshot persistence took above.
        if let Some(sleep) = &mut self.residents.sleep_record {
            sleep.beds.retain(|(session, _, _)| *session != key);
        }
        self.residents.sleeping.remove(&key);
        self.release_player_resident(key, slot);
        self.source_players.entries.remove(&key);
        // Drop every command and staged chat still owned by this session.
        // No ack and no partial effect: later ticks must see a queue that
        // never carried them. Matches Go `session_ingress.go:379-381`
        // dropping a detached session's input before enqueue. This is
        // session lifecycle, not a shutdown special case in the phase
        // machine.
        let raw = key.get();
        self.commands.retain(|envelope| envelope.session() != raw);
        self.companion
            .chat_queue
            .retain(|staged| staged.session != key);
        Ok(())
    }

    /// Removes a retiring player's resident lanes in the same call, matching
    /// the Go engine's `UnregisterSession`, which deletes the session and its
    /// player before the next tick. The online roster read by every per-tick
    /// consumer therefore never carries a retired session. Removal is
    /// constant time and repairs the moved player's physical slot.
    /// `slot` comes from `retired_player_slot`, verified before any mutation.
    pub(super) fn release_player_resident(&mut self, session: SessionKey, slot: Option<usize>) {
        let key = ActorKey::Player(session);
        self.residents.player_slots.remove(&session);
        if let Some(slot) = slot {
            self.residents.actors.swap_remove(slot);
            if let Some(moved) = self.residents.actors.get(slot)
                && let ActorKey::Player(other) = moved.key
                && self.residents.player_slots.contains_key(&other)
            {
                self.residents.player_slots.insert(other, slot);
            }
        }
        self.residents.inventories.remove(&key);
        self.residents.runtimes.remove(&key);
        self.residents.mining.remove(&key);
        self.views.remove(&session);
    }

    /// Physical slot of the retiring player's actor. An indexed slot must
    /// name this session's actor; a mismatch is an `Internal` failure, never a
    /// skip. An unindexed session (Prepared, or a detached harness snapshot
    /// installed by `commit_residents`) is located by key in one bounded scan.
    pub(super) fn retired_player_slot(
        &self,
        session: SessionKey,
    ) -> Result<Option<usize>, ServerError> {
        let key = ActorKey::Player(session);
        match self.residents.player_slots.get(&session) {
            Some(&slot)
                if self
                    .residents
                    .actors
                    .get(slot)
                    .is_some_and(|actor| actor.key == key) =>
            {
                Ok(Some(slot))
            }
            Some(_) => Err(ServerError::Internal {
                invariant: "retired player slot",
            }),
            None => Ok(self
                .residents
                .actors
                .iter()
                .position(|actor| actor.key == key)),
        }
    }

    pub fn accept(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        let (phase, next_arrival) = {
            let record = self
                .sessions
                .get(&session)
                .ok_or(ServerError::StaleSession { session })?;
            if record.phase == SessionPhase::Retired {
                return Err(ServerError::StaleSession { session });
            }
            if record.phase != SessionPhase::Active {
                return Err(ServerError::InvalidInput {
                    field: "session_phase",
                });
            }
            (record.phase, record.next_arrival)
        };
        let _ = phase;
        match intent {
            // Chat keeps its existing wire receipt while the staged entry
            // waits for tick-boundary ingress processing, which owns the
            // addressing outcome and the sender-only rejects.
            PlayIntent::Chat(chat) => {
                self.stage_chat(session, chat.text().clone())?;
                Ok(SubmissionReceipt::ControlAccepted)
            }
            PlayIntent::KeepAliveReply { .. } => Ok(SubmissionReceipt::ControlAccepted),
            PlayIntent::Sequenced { sequence, command } => {
                // Intake order is seam-fixed: validate the whole payload before
                // queue or arrival capacity, so a combined violation reports
                // the payload boundary and never consumes capacity state.
                let envelope = CommandEnvelope::try_new(CommandEnvelopeParts {
                    tick: self.next_tick,
                    session: session.get(),
                    sequence,
                    arrival_index: next_arrival,
                    command,
                })
                .map_err(|_| ServerError::InvalidInput { field: "command" })?;
                if self.commands.len() >= self.limits.queued_commands() {
                    return Err(ServerError::Capacity {
                        resource: Resource::Commands,
                        limit: self.limits.queued_commands(),
                        observed: self.commands.len() + 1,
                    });
                }
                if next_arrival == u64::MAX {
                    return Err(ServerError::Capacity {
                        resource: Resource::Arrivals,
                        limit: usize::MAX,
                        observed: usize::MAX,
                    });
                }
                self.commands.push(envelope);
                if let Some(record) = self.sessions.get_mut(&session) {
                    record.next_arrival = next_arrival.saturating_add(1);
                }
                Ok(SubmissionReceipt::QueuedForTick {
                    tick: self.next_tick,
                    arrival_index: next_arrival,
                })
            }
        }
    }

    pub fn apply_sequence(&mut self, session: SessionKey, sequence: u64) -> bool {
        let Some(record) = self.sessions.get_mut(&session) else {
            return false;
        };
        if sequence <= record.last_applied_sequence {
            return false;
        }
        record.last_applied_sequence = sequence;
        true
    }

    /// Stages one chat instruction on the bounded intake FIFO.
    ///
    /// The 257th arrival between two ticks is refused with a transport
    /// capacity error before any mutation; no marker is staged and nothing
    /// is silently discarded. A chat staged before the sender's session is
    /// Active stays queued, bounded by the cap, and is drained on the first
    /// tick with an Active session or dropped with the session at retire.
    pub(super) fn stage_chat(
        &mut self,
        session: SessionKey,
        text: CommandText,
    ) -> Result<(), ServerError> {
        if self.companion.chat_queue.len() >= CHAT_QUEUE_CAP {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: CHAT_QUEUE_CAP,
                observed: self.companion.chat_queue.len() + 1,
            });
        }
        let Some(record) = self.sessions.get(&session) else {
            return Ok(());
        };
        let staged = StagedChat {
            session,
            player_id: record.player_id,
            display_name: DisplayName::try_from_canonical(record.display_name.clone()).map_err(
                |_| ServerError::InvalidInput {
                    field: "display_name",
                },
            )?,
            text,
        };
        self.companion.chat_queue.push_back(staged);
        Ok(())
    }
}

impl AuthorityState {
    fn reserve(
        &mut self,
        login: AdmittedLogin,
        phase: SessionPhase,
    ) -> Result<SessionKey, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if self.occupied >= usize::from(self.limits.max_players()) {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit: usize::from(self.limits.max_players()),
                observed: self.occupied + 1,
            });
        }
        if self.current_sessions.iter().any(|key| {
            #[cfg(test)]
            CURRENT_DUPLICATE_VISITS.with(|visits| visits.set(visits.get() + 1));
            self.sessions[key].player_id == login.player_id()
        }) {
            return Err(ServerError::InvalidInput { field: "player_id" });
        }
        if self.ids_exhausted {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit: usize::from(self.limits.max_players()),
                observed: self.occupied + 1,
            });
        }
        let raw = self.next_session;
        let key = SessionKey::from_raw(raw).ok_or(ServerError::Internal {
            invariant: "session id",
        })?;
        if raw == u64::MAX {
            self.ids_exhausted = true;
        } else {
            self.next_session = raw + 1;
        }
        self.sessions.insert(
            key,
            SessionRecord {
                player_id: login.player_id(),
                display_name: login.display_name().as_str().to_owned(),
                view_distance: login.view_distance(),
                phase,
                last_applied_sequence: 0,
                last_input_sequence: 0,
                next_arrival: 0,
                body: None,
                loaded_current: false,
                outbox: VecDeque::new(),
                outbox_closed: false,
            },
        );
        self.current_sessions.insert(key);
        self.occupied += 1;
        Ok(key)
    }
}
