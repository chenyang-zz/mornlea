//! Autosave scheduling layer over the durable store mailbox.
//!
//! [`AutosaveScheduler`] owns selection cadence, retry with backoff,
//! backpressure hysteresis, unload retention and the deadline-bounded final
//! flush. It composes with the accepted [`StoreMailbox`](super::mailbox::StoreMailbox):
//! the scheduler selects snapshots through the frozen [`SaveAuthority`] seams
//! and submits them, while the mailbox owns admission, tickets and the backend
//! commit. The scheduler never encodes records and never touches disk.
//!
//! Tick discipline mirrors the Go persistence scheduler in
//! `packages/server/server/persistence/world.go`. Each nonblocking
//! [`StoreHandle::poll_tick`] drains ready completions first, then dispatches
//! due retries, then urgent snapshots, then cadence-triggered autosave, and
//! finally the metadata schedule; autosave stays active until dirty and
//! in-flight both clear. Background saves execute on their owner as soon as
//! dispatched. Flush waits for actual results; sync and close share that same
//! serialized owner, and all three waits remain outside the tick.
//!
//! Ownership across the layers: the authority retains its dirty and in-flight
//! accounting while submitted copies travel through the mailbox. A failed
//! completion hands its originals back through [`AckReport::retry`], and the
//! scheduler holds them as backoff cohorts; the authority entry stays
//! in-flight meanwhile, so selection cannot submit a duplicate while the retry
//! waits. A refused fresh submission returns through
//! [`SaveAuthority::return_dirty`], matching the Go full-queue release. A
//! refused retry dispatch keeps its cohort untouched with no attempt advance.

use domain::PlayerId;
use std::collections::HashMap;

use crate::core::contracts::{
    AckReport, ChunkKey, ChunkLoadPoll, ChunkLoadPort, ChunkRequestId, Clock, Deadline,
    DiskBackend, FlushReport, LoadPoll, LoginTicket, OwnedSnapshot, SaveAuthority, SaveBudget,
    SaveCompletion, SaveKey, SaveMode, SavePoll, SaveRequest, SaveScheduleReport, SaveTicket,
    ServerError, ShutdownPhase, StoreHandle, SubmitSaveError,
};
use crate::core::shutdown::flush_phase;
use crate::core::state::AuthorityState;
use crate::store::mailbox::StoreMailbox;

/// Checked scheduler tuning. Defaults follow the Go server configuration:
/// autosave every six thousand ticks, retry base twenty ticks capped at twelve
/// hundred, and backpressure entering at five hundred twelve mebibytes of
/// estimated unsaved bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SchedulerConfig {
    autosave_interval: u64,
    retry_base_ticks: u64,
    retry_max_ticks: u64,
    unsaved_byte_ceiling: usize,
}

impl SchedulerConfig {
    /// Checks the tuning before the scheduler allocates any retry state. A
    /// zero cadence would fault the tick remainder, and an inverted retry range
    /// would never back off, so both reject up front.
    pub fn try_new(
        autosave_interval: u64,
        retry_base_ticks: u64,
        retry_max_ticks: u64,
        unsaved_byte_ceiling: usize,
    ) -> Result<Self, ServerError> {
        if autosave_interval == 0 {
            return Err(ServerError::InvalidInput {
                field: "autosave_interval",
            });
        }
        if retry_base_ticks == 0 || retry_max_ticks == 0 {
            return Err(ServerError::InvalidInput {
                field: "retry_base_ticks",
            });
        }
        if retry_max_ticks < retry_base_ticks {
            return Err(ServerError::InvalidInput {
                field: "retry_max_ticks",
            });
        }
        if unsaved_byte_ceiling < 1 {
            return Err(ServerError::InvalidInput {
                field: "unsaved_bytes",
            });
        }
        Ok(Self {
            autosave_interval,
            retry_base_ticks,
            retry_max_ticks,
            unsaved_byte_ceiling,
        })
    }
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            autosave_interval: 6000,
            retry_base_ticks: 20,
            retry_max_ticks: 1200,
            unsaved_byte_ceiling: 512 << 20,
        }
    }
}

/// Retry backoff in ticks: the base doubles per attempt with a cap-before-double
/// ceiling, mirroring the Go retry delay. The cap check precedes the doubling
/// so a large base can never overflow past the maximum.
pub fn retry_delay(base: u64, maximum: u64, attempt: u32) -> u64 {
    let mut delay = base;
    let mut step: u32 = 1;
    while step < attempt && delay < maximum {
        if delay > maximum / 2 {
            return maximum;
        }
        delay *= 2;
        step += 1;
    }
    delay.min(maximum)
}

/// Backpressure hysteresis over estimated unsaved bytes, mirroring the Go
/// boundary: enter at or above the ceiling, then stay until strictly below
/// ninety percent. The exit threshold rounds up, so a ceiling of one hundred
/// stays at ninety and exits at eighty-nine.
pub fn next_backpressure(current: bool, estimated_bytes: usize, ceiling: usize) -> bool {
    if !current {
        return estimated_bytes >= ceiling;
    }
    let threshold = ceiling - ceiling / 10;
    estimated_bytes >= threshold
}

/// One failed submission waiting for its backoff tick. Cohorts merge only with
/// an equal attempt count and an equal deadline, so unrelated failures never
/// share a dispatch.
#[derive(Clone, Debug, PartialEq)]
struct PendingRetry {
    id: u64,
    attempts: u32,
    next_tick: u64,
    snapshots: Vec<OwnedSnapshot>,
}

/// Fixed metadata schedule: the committed sequence, the pending flag, at most
/// one in-flight submission, and the failure count with its next retry tick.
/// The target always comes from [`SaveAuthority::try_metadata_snapshot`], never
/// from a wall clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct MetadataSchedule {
    committed: u64,
    pending: bool,
    in_flight: bool,
    attempts: u32,
    next_retry: u64,
}

/// How one tracked submission was dispatched, so its completion routes to the
/// retry cohorts or the metadata schedule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TrackedKind {
    Fresh,
    Retry { id: u64, attempt: u32 },
    Metadata { sequence: u64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TrackedSubmit {
    ticket: SaveTicket,
    kind: TrackedKind,
}

/// Scheduling layer over the durable store mailbox. See the module docs for
/// the tick order and the ownership split with the authority.
pub struct AutosaveScheduler<B: DiskBackend> {
    store: StoreMailbox<B>,
    config: SchedulerConfig,
    autosave_active: bool,
    backpressured: bool,
    next_retry_id: u64,
    pending: Vec<PendingRetry>,
    dispatched: HashMap<u64, PendingRetry>,
    tracked: Vec<TrackedSubmit>,
    metadata: MetadataSchedule,
    last_error: Option<ServerError>,
}

impl<B: DiskBackend> AutosaveScheduler<B> {
    /// Builds the scheduler over an accepted mailbox. The configuration check
    /// runs before any retry state allocates.
    pub fn try_new(config: SchedulerConfig, store: StoreMailbox<B>) -> Result<Self, ServerError> {
        let _ = SchedulerConfig::try_new(
            config.autosave_interval,
            config.retry_base_ticks,
            config.retry_max_ticks,
            config.unsaved_byte_ceiling,
        )?;
        Ok(Self {
            store,
            config,
            autosave_active: false,
            backpressured: false,
            next_retry_id: 0,
            pending: Vec::new(),
            dispatched: HashMap::new(),
            tracked: Vec::new(),
            metadata: MetadataSchedule::default(),
            last_error: None,
        })
    }

    /// Drives inline doubles synchronously; a background mailbox only hands off
    /// immutable work and collects available completion facts.
    pub fn drive_workers(&mut self) -> usize {
        self.store.drive_workers()
    }

    /// Whether the cadence-triggered autosave still has work to drain.
    pub fn autosave_active(&self) -> bool {
        self.autosave_active
    }

    /// Whether estimated unsaved bytes hold the backpressure latch.
    pub fn backpressured(&self) -> bool {
        self.backpressured
    }

    /// Chunk-load admission slots for the automatic source acquisition caller.
    pub(crate) fn source_chunk_slots(&self) -> Result<usize, ServerError> {
        self.store.source_chunk_slots()
    }

    /// Retry cohorts waiting for their backoff tick.
    pub fn pending_retry_jobs(&self) -> usize {
        self.pending.len()
    }

    /// Attempt count and deadline of each waiting cohort, in dispatch order.
    pub fn pending_retry_state(&self) -> Vec<(u32, u64)> {
        let mut order: Vec<&PendingRetry> = self.pending.iter().collect();
        order.sort_by_key(|cohort| (cohort.next_tick, cohort.id));
        order
            .into_iter()
            .map(|cohort| (cohort.attempts, cohort.next_tick))
            .collect()
    }

    /// Submissions the scheduler dispatched and has not drained yet.
    pub fn tracked_submits(&self) -> usize {
        self.tracked.len()
    }

    /// Most recent scheduling or completion failure, if any.
    pub fn last_error(&self) -> Option<ServerError> {
        self.last_error
    }

    /// Whether a metadata target waits for dispatch or retry.
    pub fn metadata_pending(&self) -> bool {
        self.metadata.pending
    }
}

mod completion;
mod flush;
mod phase_retries;
mod retries;

mod load_ports;
mod store_handle;
