//! Autosave scheduling layer over [`StoreMailbox`](super::mailbox::StoreMailbox).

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

/// Checked autosave, retry backoff, and backpressure configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SchedulerConfig {
    autosave_interval: u64,
    retry_base_ticks: u64,
    retry_max_ticks: u64,
    unsaved_byte_ceiling: usize,
}

impl SchedulerConfig {
    /// Validates tuning: cadence must be nonzero and retry base must not exceed maximum.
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

/// Exponential retry backoff in ticks, capped before doubling to prevent overflow.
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

/// Backpressure hysteresis over estimated unsaved bytes: enters at or above
/// `ceiling` and exits strictly below 90% (rounded up).
pub fn next_backpressure(current: bool, estimated_bytes: usize, ceiling: usize) -> bool {
    if !current {
        return estimated_bytes >= ceiling;
    }
    let threshold = ceiling - ceiling / 10;
    estimated_bytes >= threshold
}

#[derive(Clone, Debug, PartialEq)]
struct PendingRetry {
    id: u64,
    attempts: u32,
    next_tick: u64,
    snapshots: Vec<OwnedSnapshot>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct MetadataSchedule {
    committed: u64,
    pending: bool,
    in_flight: bool,
    attempts: u32,
    next_retry: u64,
}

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

/// Autosave, retry, backpressure, and flush scheduler over [`StoreMailbox`].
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

    pub fn autosave_active(&self) -> bool {
        self.autosave_active
    }

    pub fn backpressured(&self) -> bool {
        self.backpressured
    }

    pub(crate) fn source_chunk_slots(&self) -> Result<usize, ServerError> {
        self.store.source_chunk_slots()
    }

    pub fn pending_retry_jobs(&self) -> usize {
        self.pending.len()
    }

    pub fn pending_retry_state(&self) -> Vec<(u32, u64)> {
        let mut order: Vec<&PendingRetry> = self.pending.iter().collect();
        order.sort_by_key(|cohort| (cohort.next_tick, cohort.id));
        order
            .into_iter()
            .map(|cohort| (cohort.attempts, cohort.next_tick))
            .collect()
    }

    pub fn tracked_submits(&self) -> usize {
        self.tracked.len()
    }

    pub fn last_error(&self) -> Option<ServerError> {
        self.last_error
    }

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
