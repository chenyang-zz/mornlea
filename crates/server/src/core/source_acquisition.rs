use super::acquisition::LiveChunkPhase;
pub use super::acquisition::SourceChunkKind;
use super::chunk_driver::{ChunkDriver, ChunkPollReport};
use super::contracts::{
    ActorKey, ActorLifecycle, ChunkKey, Deadline, DiskBackend, MAX_PLAYERS, Resource, ServerError,
    SessionKey, TickBudget, TickPublication,
};
use super::generation_worker::GenerationPool;
use super::pending_restore::PendingRestore;
use super::publication_project::{position_chunk, wanted_square};
use super::source_companion_restore::SourceCompanionBook;
use super::source_player_restore::SourcePlayerBook;
use super::state::{AuthorityReadView, AuthorityState, TickContext};
use crate::store::scheduler::AutosaveScheduler;
use domain::{ChunkPos, CompanionId, Dimension};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod owners;
use owners::{owner_distance, select_by_priority};
mod goals;

mod encoded;
pub use encoded::{SourceAcquisitionPending, SourceAcquisitionPoll};

/// One successful actual provider start, never a merely selected job.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceChunkStart {
    pub key: ChunkKey,
    pub kind: SourceChunkKind,
}

pub struct SourceAcquisitionTick {
    pub publication: TickPublication,
    pub poll: ChunkPollReport,
    pub started: Vec<SourceChunkStart>,
    pub queued: usize,
    pub first_error: Option<ServerError>,
}

#[derive(Default)]
pub struct SourceAcquisition {
    driver: ChunkDriver,
    goals: SourceGoals,
}

impl SourceAcquisition {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn pending_loads(&self) -> usize {
        self.driver.pending_loads()
    }
    pub fn pending_generations(&self) -> usize {
        self.driver.pending_generations()
    }
    pub fn pending_candidates(&self) -> usize {
        self.goals.pending.len()
    }
    pub(crate) fn poll_admitted_until_idle<B: DiskBackend>(
        &mut self,
        state: &mut AuthorityState,
        store: &mut AutosaveScheduler<B>,
        generations: &mut GenerationPool,
    ) -> Result<bool, ServerError> {
        self.driver.stop_new();
        store.drive_workers();
        generations.drive();
        let report = self.driver.poll(state, store, generations);
        if let Some(error) = self.driver.last_error().or(report.first_error) {
            return Err(error);
        }
        Ok(report.retained == 0)
    }

    /// One nonblocking automatic pass: validation precedes every provider,
    /// the inline/frozen store admission query refuses before any drive, a
    /// permanent driver fault refuses the caller, each borrowed provider
    /// drives once, the driver polls once and the real source tick runs.
    /// Backpressure retains the whole FIFO; otherwise strict front admission
    /// attempts at most sixteen actual provider starts.
    pub fn advance<B: DiskBackend>(
        &mut self,
        state: &mut AuthorityState,
        store: &mut AutosaveScheduler<B>,
        generations: &mut GenerationPool,
        budget: TickBudget,
        deadline: Deadline,
    ) -> Result<SourceAcquisitionTick, ServerError> {
        state.check_source_tick(budget)?;
        store.source_chunk_slots()?;
        if let Some(error) = self.driver.last_error() {
            return Err(error);
        }
        store.drive_workers();
        generations.drive();
        let poll = self.driver.poll(state, store, generations);
        let publication = state.advance_source_tick(budget, &mut self.goals)?;
        admit_source_starts(SourceStartRequest {
            driver: &mut self.driver,
            goals: &mut self.goals,
            state,
            store,
            generations,
            publication,
            poll,
            deadline,
        })
    }
}

struct SourceStartRequest<'a, B: DiskBackend> {
    driver: &'a mut ChunkDriver,
    goals: &'a mut SourceGoals,
    state: &'a mut AuthorityState,
    store: &'a mut AutosaveScheduler<B>,
    generations: &'a mut GenerationPool,
    publication: TickPublication,
    poll: ChunkPollReport,
    deadline: Deadline,
}

fn admit_source_starts<B: DiskBackend>(
    request: SourceStartRequest<'_, B>,
) -> Result<SourceAcquisitionTick, ServerError> {
    let SourceStartRequest {
        driver,
        goals,
        state,
        store,
        generations,
        publication,
        poll,
        deadline,
    } = request;
    let mut started = Vec::new();
    let mut first_start_error = None;
    if !store.backpressured() {
        for _ in 0..MAX_ADMISSION_ATTEMPTS {
            let Some(&key) = goals.pending.front() else {
                break;
            };
            if !goals.wanted.contains(&key) {
                goals.pop_front();
                continue;
            }
            let kind = match state.live_chunk_facts(key).map(|facts| facts.phase) {
                None | Some(LiveChunkPhase::Failed) => SourceChunkKind::Load,
                Some(LiveChunkPhase::NeedsGeneration) => SourceChunkKind::Generate,
                Some(_) => {
                    goals.pop_front();
                    continue;
                }
            };
            match kind {
                SourceChunkKind::Load => {
                    if driver.pending_loads() >= MAX_DRIVER_LANES
                        || store.source_chunk_slots()? == 0
                    {
                        break;
                    }
                }
                SourceChunkKind::Generate => {
                    if driver.pending_generations() >= MAX_DRIVER_LANES
                        || generations.owned_jobs() >= MAX_DRIVER_LANES
                    {
                        break;
                    }
                }
            }
            let result = match kind {
                SourceChunkKind::Load => driver.start_load(state, store, key, deadline),
                SourceChunkKind::Generate => driver.start_generation(state, generations, key),
            };
            match result {
                Ok(_) => {
                    goals.pop_front();
                    started.push(SourceChunkStart { key, kind });
                }
                Err(error) => {
                    let capacity = matches!(error, ServerError::Capacity { .. });
                    if first_start_error.is_none() {
                        first_start_error = Some(error);
                    }
                    if capacity {
                        break;
                    }
                    goals.pop_front();
                    if goals.companion_owned(&key) {
                        goals.force = true;
                    }
                }
            }
            if driver.last_error().is_some() {
                break;
            }
        }
    }
    Ok(SourceAcquisitionTick {
        publication,
        poll,
        started,
        queued: goals.pending.len(),
        first_error: poll.first_error.or(first_start_error),
    })
}

const MAX_ADMISSION_ATTEMPTS: usize = 16;

const MAX_DRIVER_LANES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum OwnerKey {
    Player(SessionKey),
    Companion(CompanionId),
    Observer,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SourceOwner {
    key: OwnerKey,
    active: bool,
    dimension: Dimension,
    center: ChunkPos,
    radius: u8,
    pending: BTreeMap<ChunkKey, i64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct SourceInputs {
    owners: Vec<SourceOwner>,
}

const MAX_SOURCE_PLAYERS: usize = MAX_PLAYERS as usize;
const MAX_SOURCE_COMPANIONS: usize = 4;
const MAX_SOURCE_OWNERS: usize = MAX_SOURCE_PLAYERS + MAX_SOURCE_COMPANIONS;

const MAX_SOURCE_KEYS: usize = super::acquisition::MAX_WANTS;

const MAX_COMPANION_FACTS: usize = 36;

const MAX_FRESH_MISSING: usize = 8;

pub(crate) fn effective_radius(declared: u8, server_bound: u8) -> u8 {
    if declared == 0 {
        server_bound
    } else {
        declared.saturating_add(1).min(server_bound)
    }
}

pub(crate) struct SourceGoals {
    last_inputs: Option<SourceInputs>,
    wanted: BTreeSet<ChunkKey>,
    pending: VecDeque<ChunkKey>,
    queued: BTreeSet<ChunkKey>,
    force: bool,
    prior_companion_facts: BTreeMap<ChunkKey, (LiveChunkPhase, u64)>,
    fresh_missing: Vec<ChunkKey>,
}

impl Default for SourceGoals {
    fn default() -> Self {
        Self {
            last_inputs: None,
            wanted: BTreeSet::new(),
            pending: VecDeque::new(),
            queued: BTreeSet::new(),
            force: true,
            prior_companion_facts: BTreeMap::new(),
            fresh_missing: Vec::new(),
        }
    }
}

#[cfg(test)]
pub(crate) mod goals_tests;
