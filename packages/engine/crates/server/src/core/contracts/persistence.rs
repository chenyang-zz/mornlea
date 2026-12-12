use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveMode {
    Urgent,
    All,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveUrgency {
    Unload,
    Autosave,
    Shutdown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaveBudget {
    pub chunks: usize,
    pub estimated_bytes: usize,
}

impl Default for SaveBudget {
    fn default() -> Self {
        Self {
            chunks: DEFAULT_SAVE_CHUNKS,
            estimated_bytes: DEFAULT_SAVE_BYTES,
        }
    }
}

// Save payloads are the frozen storage value union; each lane is bounded by
// its own StoreLimits ceiling rather than by boxing the enum.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum SaveValue {
    Chunk(ChunkSave),
    ChunkView(super::super::world::ChunkSaveView),
    Player(PlayerSave),
    Companions(CompanionSave),
    Hostiles(HostileMobs),
    Passives(PassiveMobs),
    Metadata(Metadata),
}

#[derive(Clone, Debug, PartialEq)]
pub struct OwnedSnapshot {
    pub key: SaveKey,
    pub revision: u64,
    pub estimated_bytes: usize,
    pub urgency: SaveUrgency,
    pub value: SaveValue,
}

impl OwnedSnapshot {
    pub fn try_new(
        key: SaveKey,
        revision: u64,
        estimated_bytes: usize,
        urgency: SaveUrgency,
        value: SaveValue,
    ) -> Result<Self, ServerError> {
        if matches!(key, SaveKey::Metadata) && revision == 0 {
            return Err(ServerError::InvalidInput {
                field: "metadata_sequence",
            });
        }
        if let SaveValue::ChunkView(view) = &value
            && (key != SaveKey::Chunk(view.key())
                || revision != view.revision()
                || view.generation() == 0)
        {
            return Err(ServerError::InvalidInput {
                field: "save_value",
            });
        }
        if !key_matches(&key, &value) {
            return Err(ServerError::InvalidInput {
                field: "save_value",
            });
        }
        Ok(Self {
            key,
            revision,
            estimated_bytes,
            urgency,
            value,
        })
    }
}

fn key_matches(key: &SaveKey, value: &SaveValue) -> bool {
    matches!(
        (key, value),
        (SaveKey::Chunk(_), SaveValue::Chunk(_))
            | (SaveKey::Chunk(_), SaveValue::ChunkView(_))
            | (SaveKey::Player(_), SaveValue::Player(_))
            | (SaveKey::Companions, SaveValue::Companions(_))
            | (SaveKey::Hostiles, SaveValue::Hostiles(_))
            | (SaveKey::Passives, SaveValue::Passives(_))
            | (SaveKey::Metadata, SaveValue::Metadata(_))
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveRequest {
    pub snapshots: Vec<OwnedSnapshot>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubmitSaveError {
    pub error: ServerError,
    pub request: SaveRequest,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveCompletion {
    pub ticket: SaveTicket,
    pub snapshots: Vec<OwnedSnapshot>,
    pub submitted: Vec<(SaveKey, u64)>,
    pub committed: Vec<(SaveKey, u64)>,
    pub error: Option<ServerError>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SavePoll {
    Pending,
    Completed(SaveCompletion),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AckReport {
    pub acked: usize,
    pub released: usize,
    pub retry: Vec<OwnedSnapshot>,
    pub errors: Vec<ServerError>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SaveStats {
    pub dirty: usize,
    pub in_flight: usize,
    pub estimated_unsaved_bytes: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveScheduleReport {
    pub urgent: usize,
    pub autosave: usize,
    pub retry: usize,
    pub stats: SaveStats,
    pub backpressured: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FlushReport {
    pub durable: usize,
    pub failed: usize,
    pub outstanding: usize,
}

pub trait SaveAuthority {
    fn select(&mut self, mode: SaveMode, budget: SaveBudget) -> Vec<OwnedSnapshot>;
    fn return_dirty(&mut self, snapshot: OwnedSnapshot);
    fn apply_completion(&mut self, completion: SaveCompletion) -> AckReport;
    fn save_stats(&self) -> SaveStats;
    fn metadata_snapshot(&self) -> OwnedSnapshot;
    /// Captures the current fixed metadata target. Stable doubles may reuse
    /// their cached snapshot; live producers override this checked boundary.
    fn try_metadata_snapshot(&mut self) -> Result<OwnedSnapshot, ServerError> {
        Ok(self.metadata_snapshot())
    }
}

pub trait StoreHandle {
    fn submit(&mut self, request: SaveRequest) -> Result<SaveTicket, SubmitSaveError>;
    fn poll(&mut self, ticket: SaveTicket) -> SavePoll;
    fn poll_tick(
        &mut self,
        tick: u64,
        budget: SaveBudget,
        authority: &mut dyn SaveAuthority,
    ) -> Result<SaveScheduleReport, ServerError>;
    fn cancel_pending(&mut self) -> Result<Vec<OwnedSnapshot>, ServerError>;
    fn flush(
        &mut self,
        deadline: Deadline,
        authority: &mut dyn SaveAuthority,
        clock: &dyn Clock,
    ) -> Result<FlushReport, ServerError>;
    fn sync(&mut self, deadline: Deadline) -> Result<(), ServerError>;
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError>;
}

pub trait DiskBackend {
    fn write(&mut self, ticket: SaveTicket, request: SaveRequest) -> SaveCompletion;
    fn load(&mut self, key: SaveKey) -> Result<LoadedValue, ServerError>;
    fn sync(&mut self) -> Result<(), ServerError>;
    fn close(&mut self) -> Result<(), ServerError>;
}

/// Decoded storage facts retain migration/recovery information until the
/// authority decides when a normalized value can be saved.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum LoadedValue {
    Chunk(RecoveredChunk),
    Player(PlayerSave),
    Companions(StoredCompanions),
    Hostiles(HostileMobs),
    Passives(PassiveMobs),
    Metadata(Metadata),
}

/// A later failure must not erase revisions that are already durable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskWriteOutcome {
    pub committed: Vec<(SaveKey, u64)>,
    pub error: Option<ServerError>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredChunk {
    pub chunk: Chunk,
    pub revision: u64,
    pub persisted_revision: u64,
    pub needs_rewrite: bool,
    pub recovered: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IoFaultPoint {
    PayloadWrite,
    PayloadSync,
    BankWrite,
    BankSync,
    TempWrite,
    TempSync,
    Rename,
    DirectorySync,
}
