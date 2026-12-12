//! Bounded live acquisition identities; resident bodies belong to the authority.
//!
//! Only reservations allocate records. Separate source aliases retain started
//! ownership until Acquire consumes a whole completion, even after forgetting.
//! Unloading preserves resident facts for a later durable/reclamation owner;
//! this book never performs I/O, prepares bodies or records request history.
use super::{
    contracts::{
        ChunkKey, ChunkRequestId, OwnedSnapshot, Resource, SaveKey, SaveMode, SaveStats,
        SaveUrgency, SaveValue, ServerError,
    },
    world::PreparedChunk,
};
use std::collections::{BTreeMap, BTreeSet};

mod reservations;
mod saves;

pub(crate) const MAX_WANTS: usize = 36_660;
pub(crate) const MAX_WANTS_WITH_OBSERVER: usize = MAX_WANTS + 67 * 67;
pub(crate) const MAX_MANAGED: usize = MAX_WANTS_WITH_OBSERVER + MAX_STAGED;
const MAX_ATTEMPTS: usize = 8;
const MAX_STAGED: usize = 16;

/// Which real provider kind one successful start used.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SourceChunkKind {
    Load,
    Generate,
}

/// Gameplay availability requires Ready; Unloading retains a body privately.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiveChunkPhase {
    Loading,
    NeedsGeneration,
    Generating,
    Failed,
    Ready,
    Unloading,
}
/// Current identity and source durability facts, independent of save scheduling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveChunkFacts {
    pub generation: u64,
    pub revision: u64,
    pub persisted_revision: u64,
    pub needs_rewrite: bool,
    pub recovered: bool,
    pub wanted: bool,
    pub phase: LiveChunkPhase,
}

/// Opaque unbound load attempt; every use rechecks the current book record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkLoadReservation {
    key: ChunkKey,
    generation: u64,
}
impl ChunkLoadReservation {
    pub fn key(self) -> ChunkKey {
        self.key
    }
    pub fn generation(self) -> u64 {
        self.generation
    }
}
/// Opaque unbound CPU attempt reusing the generation of its missing disk load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkGenerationReservation {
    key: ChunkKey,
    generation: u64,
}
impl ChunkGenerationReservation {
    pub fn key(self) -> ChunkKey {
        self.key
    }
    pub fn generation(self) -> u64 {
        self.generation
    }
}

// A capped lane transfers the whole prepared owner, never a cloned body.
#[allow(clippy::large_enum_variant)]
pub enum AcquiredChunkEvent {
    Load {
        key: ChunkKey,
        generation: u64,
        request: ChunkRequestId,
        result: Result<Option<PreparedChunk>, ServerError>,
    },
    Generated {
        key: ChunkKey,
        generation: u64,
        request: ChunkRequestId,
        result: Result<PreparedChunk, ServerError>,
    },
}
impl AcquiredChunkEvent {
    fn identity(&self) -> (SourceChunkKind, ChunkKey, u64, ChunkRequestId) {
        match self {
            Self::Load {
                key,
                generation,
                request,
                ..
            } => (SourceChunkKind::Load, *key, *generation, *request),
            Self::Generated {
                key,
                generation,
                request,
                ..
            } => (SourceChunkKind::Generate, *key, *generation, *request),
        }
    }
    fn prepared_matches(&self) -> bool {
        let (_, key, generation, _) = self.identity();
        let prepared = match self {
            Self::Load {
                result: Ok(Some(v)),
                ..
            }
            | Self::Generated { result: Ok(v), .. } => Some(v),
            _ => None,
        };
        prepared.is_none_or(|v| v.key() == key && v.generation() == generation)
    }
}
/// A refusal returns the exact event owner; the expected alias stays charged.
pub struct RejectedAcquiredChunk {
    pub error: ServerError,
    pub event: AcquiredChunkEvent,
}
impl std::fmt::Debug for RejectedAcquiredChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RejectedAcquiredChunk")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}
struct Record {
    facts: LiveChunkFacts,
    request: Option<ChunkRequestId>,
    error: Option<ServerError>,
    estimate: Option<usize>,
}
#[derive(Default)]
struct ChunkRequests {
    reserved: usize,
    aliases: BTreeMap<ChunkRequestId, (ChunkKey, u64)>,
}

#[derive(Default)]
pub(crate) struct AcquisitionState {
    enabled: bool,
    wants: BTreeSet<ChunkKey>,
    records: BTreeMap<ChunkKey, Record>,
    loads: ChunkRequests,
    generations: ChunkRequests,
    staged: Vec<AcquiredChunkEvent>,
    last_generation: u64,
    // Current facts and retained captures have separate exact byte charges.
    dirty: BTreeSet<ChunkKey>,
    retireable: BTreeSet<ChunkKey>,
    eligible: BTreeSet<(bool, ChunkKey)>,
    flights: BTreeMap<ChunkKey, OwnedSnapshot>,
    dirty_bytes: u64,
    flight_bytes: u64,
    #[cfg(test)]
    save_work: std::cell::Cell<(usize, usize)>,
    #[cfg(test)]
    retirement_work: std::cell::Cell<(usize, usize)>,
}
fn invalid(field: &'static str) -> ServerError {
    ServerError::InvalidInput { field }
}
fn capacity(resource: Resource, observed: usize, limit: usize) -> Result<(), ServerError> {
    if observed > limit {
        Err(ServerError::Capacity {
            resource,
            limit,
            observed,
        })
    } else {
        Ok(())
    }
}
impl AcquisitionState {
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn enable(&mut self) {
        self.enabled = true;
    }

    pub(crate) fn facts(&self, key: ChunkKey) -> Option<LiveChunkFacts> {
        self.records.get(&key).map(|r| r.facts)
    }

    /// Whether staged completions wait for the Acquire row's drain.
    pub(crate) fn has_staged(&self) -> bool {
        !self.staged.is_empty()
    }

    /// Adjusts one settled record's completion-wanted bit while it is still
    /// Loading/Generating: the automatic source override changes only this
    /// bit ahead of the existing missing/failed/installed transition; every
    /// other record and the global want set stay untouched.
    pub(crate) fn completion_wanted(&mut self, key: ChunkKey, wanted: bool) {
        if let Some(r) = self.records.get_mut(&key)
            && matches!(
                r.facts.phase,
                LiveChunkPhase::Loading | LiveChunkPhase::Generating
            )
        {
            r.facts.wanted = wanted;
        }
    }

    pub(crate) fn error(&self, key: ChunkKey) -> Option<&ServerError> {
        self.records.get(&key)?.error.as_ref()
    }

    pub(crate) fn available(&self, key: ChunkKey) -> bool {
        !self.enabled
            || self
                .facts(key)
                .is_some_and(|f| f.phase == LiveChunkPhase::Ready)
    }

    pub(crate) fn replace_wants(&mut self, wants: BTreeSet<ChunkKey>) -> Result<(), ServerError> {
        self.replace_bounded_wants(wants, MAX_WANTS)
    }

    pub(super) fn replace_observer_wants(
        &mut self,
        wants: BTreeSet<ChunkKey>,
    ) -> Result<(), ServerError> {
        self.replace_bounded_wants(wants, MAX_WANTS_WITH_OBSERVER)
    }

    fn replace_bounded_wants(
        &mut self,
        wants: BTreeSet<ChunkKey>,
        limit: usize,
    ) -> Result<(), ServerError> {
        capacity(Resource::ChunkWants, wants.len(), limit)?;
        let keys: Vec<_> = self.records.keys().copied().collect();
        for key in keys {
            self.refresh(key, |r| {
                r.facts.wanted = wants.contains(&key);
                match (r.facts.phase, r.facts.wanted) {
                    (LiveChunkPhase::Ready, false) => r.facts.phase = LiveChunkPhase::Unloading,
                    (LiveChunkPhase::Unloading, true) => r.facts.phase = LiveChunkPhase::Ready,
                    _ => (),
                }
            });
            if self.records.get(&key).is_some_and(|r| {
                !r.facts.wanted
                    && matches!(
                        r.facts.phase,
                        LiveChunkPhase::Failed | LiveChunkPhase::NeedsGeneration
                    )
            }) {
                self.records.remove(&key);
            }
        }
        self.wants = wants;
        Ok(())
    }

    // Refusal preserves ownership of the exact prepared event for the caller.
    #[allow(clippy::result_large_err)]
    pub(crate) fn offer(&mut self, event: AcquiredChunkEvent) -> Result<(), RejectedAcquiredChunk> {
        let error = if self.staged.len() >= MAX_STAGED {
            Some(ServerError::Capacity {
                resource: Resource::ChunkResults,
                limit: MAX_STAGED,
                observed: self.staged.len() + 1,
            })
        } else if !self.expected(&event)
            || !event.prepared_matches()
            || self.staged.iter().any(|v| v.identity() == event.identity())
        {
            Some(invalid("chunk_completion_identity"))
        } else {
            None
        };
        if let Some(error) = error {
            return Err(RejectedAcquiredChunk { error, event });
        }
        self.staged.push(event);
        Ok(())
    }

    pub(crate) fn drain(&mut self) -> Vec<AcquiredChunkEvent> {
        let mut events = std::mem::take(&mut self.staged);
        events.sort_by_key(|e| {
            let (source, key, _, _) = e.identity();
            (source, key)
        });
        events
    }

    pub(crate) fn settle(&mut self, e: &AcquiredChunkEvent) -> bool {
        if !self.expected(e) {
            return false;
        }
        let (kind, key, _, request) = e.identity();
        let requests = self.requests_mut(kind);
        requests.aliases.remove(&request);
        requests.reserved -= 1;
        self.records
            .get_mut(&key)
            .expect("validated record")
            .request = None;
        true
    }

    pub(crate) fn missing(&mut self, key: ChunkKey) {
        if let Some(r) = self.records.get_mut(&key)
            && r.facts.wanted
        {
            r.facts.phase = LiveChunkPhase::NeedsGeneration;
            return;
        }
        self.records.remove(&key);
    }

    pub(crate) fn failed(&mut self, key: ChunkKey, error: ServerError) {
        if let Some(r) = self.records.get_mut(&key)
            && r.facts.wanted
        {
            r.facts.phase = LiveChunkPhase::Failed;
            r.error = Some(error);
            return;
        }
        self.records.remove(&key);
    }

    pub(crate) fn installed(
        &mut self,
        key: ChunkKey,
        revision: u64,
        persisted_revision: u64,
        needs_rewrite: bool,
        recovered: bool,
        estimate: Option<usize>,
    ) {
        self.refresh(key, |r| {
            r.facts.revision = revision;
            r.facts.persisted_revision = persisted_revision;
            r.facts.needs_rewrite = needs_rewrite;
            r.facts.recovered = recovered;
            r.estimate = estimate;
            r.facts.phase = if r.facts.wanted {
                LiveChunkPhase::Ready
            } else {
                LiveChunkPhase::Unloading
            };
        });
    }

    pub(crate) fn committed(
        &mut self,
        key: ChunkKey,
        generation: u64,
        revision: u64,
        estimate: Option<usize>,
    ) {
        self.refresh(key, |r| {
            debug_assert_eq!(r.facts.generation, generation);
            r.facts.revision = revision;
            r.estimate = estimate;
        });
    }

    fn contribution(r: &Record) -> Option<u64> {
        (matches!(
            r.facts.phase,
            LiveChunkPhase::Ready | LiveChunkPhase::Unloading
        ) && (r.facts.revision > r.facts.persisted_revision || r.facts.needs_rewrite))
            .then_some(
                r.estimate
                    .unwrap_or(crate::store::mailbox::CHUNK_MAX_RESERVATION) as u64,
            )
    }

    // Key-local refresh removes old contributions before changing current facts.
    fn refresh(&mut self, key: ChunkKey, update: impl FnOnce(&mut Record)) {
        self.retireable.remove(&key);
        let Some(r) = self.records.get_mut(&key) else {
            return;
        };
        if let Some(bytes) = Self::contribution(r) {
            self.dirty.remove(&key);
            self.eligible
                .remove(&(r.facts.phase == LiveChunkPhase::Ready, key));
            self.dirty_bytes -= bytes;
        }
        update(r);
        if let Some(bytes) = Self::contribution(r) {
            self.dirty.insert(key);
            self.dirty_bytes += bytes;
            if r.estimate.is_none() {
                // Preserve a specific refusal when its invalid estimate is retained.
                r.error.get_or_insert(ServerError::Internal {
                    invariant: "chunk payload estimate",
                });
            } else if !self.flights.contains_key(&key) {
                self.eligible
                    .insert((r.facts.phase == LiveChunkPhase::Ready, key));
            }
        }
        if Self::can_retire(r) && !self.flights.contains_key(&key) {
            self.retireable.insert(key);
        }
    }

    fn can_retire(r: &Record) -> bool {
        !r.facts.wanted
            && r.facts.phase == LiveChunkPhase::Unloading
            && r.request.is_none()
            && r.facts.revision <= r.facts.persisted_revision
            && !r.facts.needs_rewrite
    }

    /// The ordered index avoids visiting wanted or dirty resident bodies.
    pub(crate) fn next_retirement(&self) -> Option<(ChunkKey, u64)> {
        let key = *self.retireable.first()?;
        #[cfg(test)]
        self.retirement_work.set((
            self.retirement_work.get().0 + 1,
            self.retirement_work.get().1,
        ));
        Some((
            key,
            self.records
                .get(&key)
                .expect("indexed record")
                .facts
                .generation,
        ))
    }

    /// Authority holds the exclusive book borrow across whole-owner admission.
    pub(crate) fn retired(&mut self, key: ChunkKey, generation: u64) {
        debug_assert!(self.retireable.contains(&key));
        debug_assert!(
            self.records
                .get(&key)
                .is_some_and(|r| r.facts.generation == generation && Self::can_retire(r))
        );
        debug_assert!(!self.flights.contains_key(&key));
        self.retireable.remove(&key);
        self.records.remove(&key);
        #[cfg(test)]
        self.retirement_work.set((
            self.retirement_work.get().0,
            self.retirement_work.get().1 + 1,
        ));
    }
}

#[cfg(test)]
impl AcquisitionState {
    pub(crate) fn reset_retirement_work(&self) {
        self.retirement_work.set((0, 0));
    }
    pub(crate) fn retirement_work(&self) -> (usize, usize) {
        self.retirement_work.get()
    }
    pub(crate) fn records_test_generation(&mut self, key: ChunkKey, generation: u64) {
        self.records.get_mut(&key).unwrap().facts.generation = generation;
    }
    pub(crate) fn reset_save_work(&self) {
        self.save_work.set((0, 0));
    }
    pub(crate) fn save_work(&self) -> (usize, usize) {
        self.save_work.get()
    }
    pub(crate) fn ownership_counts(&self) -> (usize, usize, usize, usize, usize, usize) {
        (
            self.records.len(),
            self.loads.aliases.len(),
            self.generations.aliases.len(),
            self.staged.len(),
            self.loads.reserved,
            self.generations.reserved,
        )
    }
}

#[cfg(test)]
mod tests;
