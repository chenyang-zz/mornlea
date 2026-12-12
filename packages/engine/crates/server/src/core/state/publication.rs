//! Checked publication receipts and frame append outcomes.
use super::*;

#[path = "publication/outbox.rs"]
mod outbox;

pub(super) enum AppendOutcome {
    Queued,
    Closed,
    Saturated,
}

/// A fixed-capacity, non-empty prefix copied from already checked wire values.
/// The count is narrow by construction: every protocol batch ceiling fits u8.
#[derive(Clone, Copy)]
pub(super) struct CheckedPrefix<T: Copy, const N: usize> {
    values: [T; N],
    count: u8,
}

impl<T: Copy, const N: usize> CheckedPrefix<T, N> {
    fn from_iter(mut values: impl Iterator<Item = T>) -> Option<Self> {
        if N == 0 || N > u8::MAX as usize {
            return None;
        }
        let first = values.next()?;
        let mut prefix = Self {
            values: [first; N],
            count: 1,
        };
        for value in values {
            let slot = prefix.values.get_mut(usize::from(prefix.count))?;
            *slot = value;
            prefix.count = prefix.count.checked_add(1)?;
        }
        Some(prefix)
    }

    pub(super) fn into_prefix(self) -> impl Iterator<Item = T> {
        self.values.into_iter().take(usize::from(self.count))
    }
}

/// Checked mirror metadata stays paired with its immutable encoded frame.
/// Other publication mirrors retain their separate migration ownership.
#[derive(Clone, Copy)]
pub(super) enum QueuedPublicationMirror {
    ItemDropUpserts(CheckedPrefix<domain::ItemDrop, { protocol::MAX_ITEM_DROP_BATCH as usize }>),
    ItemDropRemoves(CheckedPrefix<domain::DropId, { protocol::MAX_ITEM_DROP_BATCH as usize }>),
    ProjectileSpawn(
        CheckedPrefix<domain::ProjectileId, { protocol::MAX_PROJECTILE_RECORDS as usize }>,
    ),
    ProjectileDespawn(
        CheckedPrefix<domain::ProjectileId, { protocol::MAX_PROJECTILE_RECORDS as usize }>,
    ),
    PassiveSpawn(CheckedPrefix<PassiveId, { protocol::MAX_PASSIVE_SPAWN_RECORDS as usize }>),
    PassiveDespawn(CheckedPrefix<PassiveId, { protocol::MAX_PASSIVE_RECORDS as usize }>),
    HostileSpawn(CheckedPrefix<HostileId, { protocol::HOSTILE_SPAWN_MAX_RECORDS as usize }>),
    HostileDespawn(CheckedPrefix<HostileId, { protocol::MAX_HOSTILE_RECORDS as usize }>),
    CompanionSpawn(CompanionId),
    CompanionDespawn(CompanionId),
    RemoteSpawn {
        player: PlayerId,
        incarnation: SessionKey,
    },
    RemoteDespawn(PlayerId),
    ChunkSnapshot {
        key: ChunkKey,
        revision: u64,
    },
    ChunkDelta {
        key: ChunkKey,
        base_revision: u64,
        new_revision: u64,
    },
    Inventory(domain::InventoryState),
    Crafting(domain::CraftingState),
}

impl QueuedPublicationMirror {
    pub(super) fn from_event(event: &domain::Event, state: &AuthorityState) -> Option<Self> {
        match event {
            // Conversion and encoding certify the complete wire batch; copy its
            // values without borrowing physical slots or authority counters.
            domain::Event::ItemDropUpserts(value) => Some(Self::ItemDropUpserts(
                CheckedPrefix::from_iter(value.drops().iter().copied())?,
            )),
            domain::Event::ItemDropRemoves(value) => Some(Self::ItemDropRemoves(
                CheckedPrefix::from_iter(value.ids().iter().copied())?,
            )),
            // Encoding already certifies the narrower wire cap. Copy the complete
            // checked prefix without body allocation or source-liveness policy.
            domain::Event::HostileSpawn(value) => Some(Self::HostileSpawn(
                CheckedPrefix::from_iter(value.spawns().iter().map(|record| record.id()))?,
            )),
            domain::Event::HostileDespawn(value) => Some(Self::HostileDespawn(
                CheckedPrefix::from_iter(value.ids().iter().copied())?,
            )),
            // Conversion and encoding already certify the complete projectile wire cap;
            // observer membership never revalidates its source owner or flight policy.
            domain::Event::ProjectileSpawn(value) => Some(Self::ProjectileSpawn(
                CheckedPrefix::from_iter(value.spawns().iter().map(|record| record.id()))?,
            )),
            domain::Event::ProjectileDespawn(value) => Some(Self::ProjectileDespawn(
                CheckedPrefix::from_iter(value.ids().iter().copied())?,
            )),
            // Passive despawn reasons belong to the immutable wire record, while
            // membership needs only its complete checked ID prefix after encoding.
            domain::Event::PassiveSpawn(value) => Some(Self::PassiveSpawn(
                CheckedPrefix::from_iter(value.spawns().iter().map(|record| record.id()))?,
            )),
            domain::Event::PassiveDespawn(value) => Some(Self::PassiveDespawn(
                CheckedPrefix::from_iter(value.despawns().iter().map(|record| record.id()))?,
            )),
            // Companion wire identity is its own checked UUID namespace; source
            // registration and reset consumption remain separate authority owners.
            domain::Event::CompanionSpawn(value) => Some(Self::CompanionSpawn(value.id())),
            domain::Event::CompanionDespawn(value) => Some(Self::CompanionDespawn(value.id())),
            domain::Event::RemotePlayerSpawn(value) => {
                // Wire UUIDs omit the authority incarnation. Resolve only bounded
                // current keys, never retained history or a fabricated session key.
                let player = value.player_id();
                let incarnation = state.current_sessions.iter().copied().find(|key| {
                    state.sessions.get(key).is_some_and(|record| {
                        record.phase == SessionPhase::Active && record.player_id == player
                    })
                })?;
                Some(Self::RemoteSpawn {
                    player,
                    incarnation,
                })
            }
            domain::Event::RemotePlayerDespawn(value) => {
                Some(Self::RemoteDespawn(value.player_id()))
            }
            domain::Event::ChunkSnapshot(value) => Some(Self::ChunkSnapshot {
                key: ChunkKey {
                    dimension: value.dimension(),
                    pos: value.chunk(),
                },
                revision: value.revision(),
            }),
            domain::Event::BlockChanges(value) => Some(Self::ChunkDelta {
                key: ChunkKey {
                    dimension: value.dimension(),
                    pos: value.chunk(),
                },
                base_revision: value.base_revision(),
                new_revision: value.new_revision(),
            }),
            domain::Event::InventoryState(value) => Some(Self::Inventory(*value)),
            domain::Event::CraftingState(value) => Some(Self::Crafting(*value)),
            _ => None,
        }
    }
}

pub(super) enum PendingFrame {
    Refuse {
        session: SessionKey,
    },
    One {
        session: SessionKey,
        frame: PreparedFrame,
        mirror: Option<Box<QueuedPublicationMirror>>,
    },
    Broadcast {
        frame: PreparedFrame,
    },
}

#[cfg(test)]
#[path = "publication/checked_prefix_tests.rs"]
mod checked_prefix_tests;

impl AuthorityState {
    pub fn publish(&mut self, publication: TickPublication) -> Result<(), ServerError> {
        self.publish_source(publication, 0, Vec::new())
    }

    /// Preflights the complete batch before admission and returns its semantic owner.
    /// Prepared snapshot bodies are neither cloned nor encoded on this caller.
    pub fn publish_prepared(
        &mut self,
        batch: super::super::publication::PreparedSourcePublication,
    ) -> Result<TickPublication, ServerError> {
        self.publish_prepared_source(batch, 0, Vec::new())
    }

    /// Scalar refusals share whole-publication preflight and the exact source family boundary.
    pub(crate) fn publish_source(
        &mut self,
        publication: TickPublication,
        before: usize,
        refusals: Vec<SessionKey>,
    ) -> Result<(), ServerError> {
        self.publish_prepared_source(
            super::super::publication::PreparedSourcePublication::new(publication),
            before,
            refusals,
        )
        .map(|_| ())
    }

    /// Source refusal markers retain their existing whole-preflight and retirement order.
    pub(crate) fn publish_prepared_source(
        &mut self,
        batch: super::super::publication::PreparedSourcePublication,
        before: usize,
        refusals: Vec<SessionKey>,
    ) -> Result<TickPublication, ServerError> {
        let (publication, snapshots, mut markers) = batch.into_parts();
        let mut snapshots = snapshots.into_iter().peekable();
        let refusal_limit =
            super::super::publication::MAX_SOURCE_REFUSALS + self.trusted_observer_count();
        if before > publication.events.len()
            || refusals.len() > refusal_limit
            || refusals.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(ServerError::InvalidInput {
                field: "source_publication",
            });
        }
        markers.extend(refusals.into_iter().map(|session| (before, session)));
        let mut owners = BTreeSet::new();
        if markers.len() > refusal_limit
            || markers.iter().any(|(position, session)| {
                *position > publication.events.len() || !owners.insert(*session)
            })
        {
            return Err(ServerError::InvalidInput {
                field: "source_publication",
            });
        }
        for (_, session) in &markers {
            if !self.sessions.contains_key(session) {
                return Err(ServerError::StaleSession { session: *session });
            }
        }
        // Stable positions merge the legacy early boundary with later source failures.
        markers.sort_by_key(|(position, _)| *position);
        let mut markers = markers.into_iter().peekable();
        let mut codec =
            ProtocolCodec::new().map_err(|_| ServerError::InvalidInput { field: "packet" })?;
        let mut pending = Vec::new();
        for (index, event) in publication.events.iter().enumerate() {
            while markers
                .peek()
                .is_some_and(|(position, _)| *position == index)
            {
                let (_, session) = markers.next().expect("matched source refusal");
                pending.push(PendingFrame::Refuse { session });
            }
            let frame = if snapshots
                .peek()
                .is_some_and(|(position, _)| *position == index)
            {
                // Opaque builder construction pairs this immutable event with
                // its original CPU frame; do not clone or encode the body here.
                snapshots.next().expect("matched prepared snapshot").1
            } else {
                let packet = ServerPacket::try_from(event.event().clone())
                    .map_err(|_| ServerError::InvalidInput { field: "packet" })?;
                PreparedFrame::encode(&mut codec, &packet)?
            };
            match event.recipient() {
                EventRecipient::Session(raw) => {
                    let session = SessionKey::from_raw(raw)
                        .ok_or(ServerError::InvalidInput { field: "packet" })?;
                    if !self.sessions.contains_key(&session) {
                        return Err(ServerError::StaleSession { session });
                    }
                    pending.push(PendingFrame::One {
                        session,
                        frame,
                        mirror: QueuedPublicationMirror::from_event(event.event(), self)
                            .map(Box::new),
                    });
                }
                EventRecipient::Broadcast => pending.push(PendingFrame::Broadcast { frame }),
            }
        }
        // The terminal position precedes controls and preserves all queued event prefixes.
        pending.extend(markers.map(|(_, session)| PendingFrame::Refuse { session }));
        for reply in &publication.control {
            if !self.sessions.contains_key(&reply.session) {
                return Err(ServerError::StaleSession {
                    session: reply.session,
                });
            }
            let frame = PreparedFrame::encode(&mut codec, &reply.packet)?;
            pending.push(PendingFrame::One {
                session: reply.session,
                frame,
                mirror: None,
            });
        }
        let mut slow = Vec::new();
        for item in pending {
            match item {
                PendingFrame::Refuse { session } => {
                    // Saturation retains its existing deferred retirement owner.
                    // Successful source refusal closes only this recipient, preserving its prefix.
                    if self.session_active(session) && !slow.contains(&session) {
                        self.retire(session, CloseReason::InvalidPlay)?;
                    }
                }
                PendingFrame::One {
                    session,
                    frame,
                    mirror,
                } => match self.append_frame(session, frame) {
                    AppendOutcome::Queued => {
                        if let Some(mirror) = mirror {
                            self.accept_publication_mirror(session, *mirror);
                        }
                    }
                    AppendOutcome::Saturated => slow.push(session),
                    AppendOutcome::Closed => {}
                },
                PendingFrame::Broadcast { frame } => {
                    // Broadcast carries player chat only; trusted observers join
                    // only if the publication table routes chat to them.
                    let mut sessions: Vec<SessionKey> =
                        self.current_sessions.iter().copied().collect();
                    if trusted_observer_receives(PublicationCategory::Chat) {
                        sessions.extend(self.trusted_observers.keys().copied());
                    }
                    for session in sessions {
                        #[cfg(test)]
                        CURRENT_PUBLICATION_VISITS.with(|visits| visits.set(visits.get() + 1));
                        if matches!(
                            self.append_frame(session, frame.clone()),
                            AppendOutcome::Saturated
                        ) {
                            slow.push(session);
                        }
                    }
                }
            }
        }
        // A saturated receiver is retired only after the append loop so one
        // session flips at most once per publication. Retirement frees the
        // player slot exactly like a peer-gone close; the overflowing frame
        // was dropped by the append and no Disconnect frame is appended.
        for session in slow {
            if self.is_trusted_observer(session) {
                // Go closePublicationSessionLocked detaches only the observer.
                let _ = self.detach_trusted_observer_unchecked(session);
            } else {
                let _ = self.retire(session, CloseReason::SlowReceiver);
            }
        }
        Ok(publication)
    }

    /// Distinguishes a real append from existing closure and newly saturated closure.
    /// Only saturation transfers slow-receiver retirement to the caller.
    fn append_frame(&mut self, session: SessionKey, frame: PreparedFrame) -> AppendOutcome {
        let Some(record) = self.sessions.get_mut(&session) else {
            return AppendOutcome::Closed;
        };
        if record.outbox_closed {
            return AppendOutcome::Closed;
        }
        if record.outbox.len() >= self.limits.session_outbox() {
            record.outbox_closed = true;
            return AppendOutcome::Saturated;
        }
        record.outbox.push_back(frame);
        AppendOutcome::Queued
    }

    /// The checked record belongs to the exact frame that the FIFO just accepted.
    /// Projection and byte preparation alone never certify a client observation.
    fn accept_publication_mirror(&mut self, session: SessionKey, mirror: QueuedPublicationMirror) {
        if !self.session_active(session) {
            return;
        }
        let Some(view) = self.session_views.get_mut(&session) else {
            return;
        };
        match mirror {
            QueuedPublicationMirror::ItemDropUpserts(batch) => {
                for value in batch.into_prefix() {
                    view.visible_drops.insert(value.id(), value);
                }
            }
            QueuedPublicationMirror::ItemDropRemoves(batch) => {
                for id in batch.into_prefix() {
                    view.visible_drops.remove(&id);
                }
            }
            QueuedPublicationMirror::ProjectileSpawn(batch) => {
                for id in batch.into_prefix() {
                    view.visible_projectiles.insert(id);
                }
            }
            QueuedPublicationMirror::ProjectileDespawn(batch) => {
                for id in batch.into_prefix() {
                    view.visible_projectiles.remove(&id);
                }
            }
            QueuedPublicationMirror::PassiveSpawn(batch) => {
                for id in batch.into_prefix() {
                    view.visible_passives.insert(id);
                }
            }
            QueuedPublicationMirror::PassiveDespawn(batch) => {
                for id in batch.into_prefix() {
                    view.visible_passives.remove(&id);
                }
            }
            QueuedPublicationMirror::HostileSpawn(batch) => {
                for id in batch.into_prefix() {
                    view.visible_hostiles.insert(id);
                }
            }
            QueuedPublicationMirror::HostileDespawn(batch) => {
                for id in batch.into_prefix() {
                    view.visible_hostiles.remove(&id);
                }
            }
            QueuedPublicationMirror::CompanionSpawn(id) => {
                view.visible_companions.insert(id);
            }
            QueuedPublicationMirror::CompanionDespawn(id) => {
                view.visible_companions.remove(&id);
            }
            QueuedPublicationMirror::RemoteSpawn {
                player,
                incarnation,
            } => {
                // The scalar identity belongs to the admitted frame, even if another
                // recipient's retirement removed its source after preflight.
                view.visible_remotes.insert(player, incarnation);
            }
            QueuedPublicationMirror::RemoteDespawn(player) => {
                view.visible_remotes.remove(&player);
            }
            QueuedPublicationMirror::ChunkSnapshot { key, revision } => {
                let entry = view.chunks.entry(key).or_default();
                entry.snapshot_sent = true;
                entry.last_revision = revision;
                entry.resync_queued = false;
            }
            QueuedPublicationMirror::ChunkDelta {
                key,
                base_revision,
                new_revision,
            } => {
                // A delta cannot create history or roll an admitted mirror backward.
                if let Some(entry) = view.chunks.get_mut(&key)
                    && entry.snapshot_sent
                    && entry.last_revision == base_revision
                {
                    entry.last_revision = new_revision;
                }
            }
            QueuedPublicationMirror::Inventory(inventory) => view.last_inventory = Some(inventory),
            QueuedPublicationMirror::Crafting(crafting) => {
                let slots = std::array::from_fn(|index| {
                    let stack = crafting.slots()[index];
                    storage::ItemStack {
                        item: stack.item(),
                        count: stack.count(),
                        durability: stack.durability(),
                    }
                });
                view.last_crafting = Some((slots, crafting.size()));
            }
        }
    }
}
