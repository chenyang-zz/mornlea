use super::*;

/// Accepted constructor ceilings: 8 / 4096 / 512 / 64 / 64 / 1048576.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServerLimits {
    max_players: u8,
    queued_commands: usize,
    session_outbox: usize,
    ready_chunk_results: usize,
    snapshot_chunks: usize,
    snapshot_bytes: usize,
    view_radius: usize,
}

/// The default server view bound matching the frozen Go `DefaultConfig`.
const DEFAULT_VIEW_RADIUS: usize = 33;

impl ServerLimits {
    pub fn try_new(
        max_players: u8,
        queued_commands: usize,
        session_outbox: usize,
        ready_chunk_results: usize,
        snapshot_chunks: usize,
        snapshot_bytes: usize,
    ) -> Result<Self, ServerError> {
        if !(1..=MAX_PLAYERS).contains(&max_players) {
            return Err(capacity(
                Resource::Players,
                MAX_PLAYERS as usize,
                max_players as usize,
            ));
        }
        check_ceiling(Resource::Commands, queued_commands, MAX_QUEUED_COMMANDS)?;
        check_ceiling(Resource::Outbox, session_outbox, MAX_SESSION_OUTBOX)?;
        check_ceiling(
            Resource::ChunkResults,
            ready_chunk_results,
            MAX_READY_CHUNK_RESULTS,
        )?;
        check_ceiling(Resource::Snapshots, snapshot_chunks, MAX_SNAPSHOT_CHUNKS)?;
        check_ceiling(Resource::SaveBytes, snapshot_bytes, MAX_SNAPSHOT_BYTES)?;
        Ok(Self {
            max_players,
            queued_commands,
            session_outbox,
            ready_chunk_results,
            snapshot_chunks,
            snapshot_bytes,
            view_radius: DEFAULT_VIEW_RADIUS,
        })
    }

    /// Overrides the server view bound for subscription clamping.
    ///
    /// The bound is immutable once the authority is constructed. A zero bound
    /// publishes only the observer's center column.
    pub fn with_view_radius(mut self, radius: usize) -> Self {
        self.view_radius = radius;
        self
    }

    /// Returns the server view bound used to clamp per-session wanted.
    pub fn view_radius(self) -> usize {
        self.view_radius
    }

    pub fn max_players(self) -> u8 {
        self.max_players
    }
    pub fn queued_commands(self) -> usize {
        self.queued_commands
    }
    pub fn session_outbox(self) -> usize {
        self.session_outbox
    }
    pub fn ready_chunk_results(self) -> usize {
        self.ready_chunk_results
    }
    pub fn snapshot_chunks(self) -> usize {
        self.snapshot_chunks
    }
    pub fn snapshot_bytes(self) -> usize {
        self.snapshot_bytes
    }
}

/// Per-lane snapshot ceilings: workers 2, players 16, companions 3, hostiles 3,
/// passives 3, metadata 1, chunks 8, encoded bytes 4194304.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoreLimits {
    workers: usize,
    player_snapshots: usize,
    companion_snapshots: usize,
    hostile_snapshots: usize,
    passive_snapshots: usize,
    metadata_snapshots: usize,
    max_owned_chunks: usize,
    max_owned_encoded_bytes: usize,
}

impl StoreLimits {
    // The eight lane ceilings are the frozen S1 store contract record; grouping
    // them would hide which ceiling each constructor position names.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        workers: usize,
        player_snapshots: usize,
        companion_snapshots: usize,
        hostile_snapshots: usize,
        passive_snapshots: usize,
        metadata_snapshots: usize,
        max_owned_chunks: usize,
        max_owned_encoded_bytes: usize,
    ) -> Result<Self, ServerError> {
        check_ceiling(Resource::Snapshots, workers, MAX_STORE_WORKERS)?;
        check_ceiling(Resource::Snapshots, player_snapshots, MAX_PLAYER_SNAPSHOTS)?;
        check_ceiling(
            Resource::Snapshots,
            companion_snapshots,
            MAX_COMPANION_SNAPSHOTS,
        )?;
        check_ceiling(
            Resource::Snapshots,
            hostile_snapshots,
            MAX_HOSTILE_SNAPSHOTS,
        )?;
        check_ceiling(
            Resource::Snapshots,
            passive_snapshots,
            MAX_PASSIVE_SNAPSHOTS,
        )?;
        check_ceiling(
            Resource::Snapshots,
            metadata_snapshots,
            MAX_METADATA_SNAPSHOTS,
        )?;
        check_ceiling(Resource::SaveChunks, max_owned_chunks, MAX_OWNED_CHUNKS)?;
        check_ceiling(
            Resource::SaveBytes,
            max_owned_encoded_bytes,
            MAX_OWNED_ENCODED_BYTES,
        )?;
        Ok(Self {
            workers,
            player_snapshots,
            companion_snapshots,
            hostile_snapshots,
            passive_snapshots,
            metadata_snapshots,
            max_owned_chunks,
            max_owned_encoded_bytes,
        })
    }

    pub fn workers(self) -> usize {
        self.workers
    }
    pub fn player_snapshots(self) -> usize {
        self.player_snapshots
    }
    pub fn companion_snapshots(self) -> usize {
        self.companion_snapshots
    }
    pub fn hostile_snapshots(self) -> usize {
        self.hostile_snapshots
    }
    pub fn passive_snapshots(self) -> usize {
        self.passive_snapshots
    }
    pub fn metadata_snapshots(self) -> usize {
        self.metadata_snapshots
    }
    pub fn max_owned_chunks(self) -> usize {
        self.max_owned_chunks
    }
    pub fn max_owned_encoded_bytes(self) -> usize {
        self.max_owned_encoded_bytes
    }

    pub fn lane_cap(self, key: &SaveKey) -> usize {
        match key {
            SaveKey::Player(_) => self.player_snapshots,
            SaveKey::Companions => self.companion_snapshots,
            SaveKey::Hostiles => self.hostile_snapshots,
            SaveKey::Passives => self.passive_snapshots,
            SaveKey::Metadata => self.metadata_snapshots,
            SaveKey::Chunk(_) => self.max_owned_chunks,
        }
    }

    /// Returns the occupancy after admitting every snapshot, or the original
    /// occupancy's error without changing counts. A non-chunk lane does not
    /// consume `max_owned_chunks`.
    pub fn try_admit(
        self,
        occupancy: &SaveOccupancy,
        request: &SaveRequest,
    ) -> Result<SaveOccupancy, ServerError> {
        self.admit_lengths(
            occupancy,
            request,
            request
                .snapshots
                .iter()
                .map(|snapshot| snapshot.estimated_bytes),
        )
    }

    /// Uses codec reservations without cloning snapshot bodies or changing caller estimates.
    pub(crate) fn try_admit_reserved(
        self,
        occupancy: &SaveOccupancy,
        request: &SaveRequest,
        reservations: &[usize],
    ) -> Result<SaveOccupancy, ServerError> {
        if request.snapshots.len() != reservations.len() {
            return Err(ServerError::Internal {
                invariant: "store reservation length",
            });
        }
        self.admit_lengths(occupancy, request, reservations.iter().copied())
    }

    fn admit_lengths(
        self,
        occupancy: &SaveOccupancy,
        request: &SaveRequest,
        lengths: impl Iterator<Item = usize>,
    ) -> Result<SaveOccupancy, ServerError> {
        if occupancy.jobs >= MAX_SAVE_JOBS {
            return Err(capacity(
                Resource::Snapshots,
                MAX_SAVE_JOBS,
                occupancy.jobs + 1,
            ));
        }
        let mut next = occupancy.clone();
        next.jobs += 1;
        for (snapshot, length) in request.snapshots.iter().zip(lengths) {
            let cap = self.lane_cap(&snapshot.key);
            let slot = next.lane_mut(&snapshot.key);
            let observed = slot.saturating_add(1);
            if observed > cap {
                let resource = if matches!(snapshot.key, SaveKey::Chunk(_)) {
                    Resource::SaveChunks
                } else {
                    Resource::Snapshots
                };
                return Err(capacity(resource, cap, observed));
            }
            *slot = observed;
            next.encoded_bytes =
                next.encoded_bytes
                    .checked_add(length)
                    .ok_or(ServerError::InvalidInput {
                        field: "estimated_bytes",
                    })?;
            if next.encoded_bytes > self.max_owned_encoded_bytes {
                return Err(capacity(
                    Resource::SaveBytes,
                    self.max_owned_encoded_bytes,
                    next.encoded_bytes,
                ));
            }
        }
        Ok(next)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SaveOccupancy {
    pub jobs: usize,
    pub players: usize,
    pub companions: usize,
    pub hostiles: usize,
    pub passives: usize,
    pub metadata: usize,
    pub chunks: usize,
    pub encoded_bytes: usize,
}

impl SaveOccupancy {
    fn lane_mut(&mut self, key: &SaveKey) -> &mut usize {
        match key {
            SaveKey::Player(_) => &mut self.players,
            SaveKey::Companions => &mut self.companions,
            SaveKey::Hostiles => &mut self.hostiles,
            SaveKey::Passives => &mut self.passives,
            SaveKey::Metadata => &mut self.metadata,
            SaveKey::Chunk(_) => &mut self.chunks,
        }
    }

    pub fn chunks(&self) -> usize {
        self.chunks
    }
}

pub(super) fn check_ceiling(
    resource: Resource,
    observed: usize,
    limit: usize,
) -> Result<(), ServerError> {
    if observed > limit {
        Err(capacity(resource, limit, observed))
    } else {
        Ok(())
    }
}

fn capacity(resource: Resource, limit: usize, observed: usize) -> ServerError {
    ServerError::Capacity {
        resource,
        limit,
        observed,
    }
}
