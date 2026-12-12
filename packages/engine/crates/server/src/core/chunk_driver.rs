//! Bounded request correlation over borrowed store and native CPU owners.
//!
//! Authority reservations precede provider starts; staged aliases remain charged
//! until Acquire. This driver never selects source goals, cancels ambiguous
//! requests, prepares bodies or waits for workers. Its borrower owns explicit
//! provider driving and shutdown, including every native join before release.
use std::collections::BTreeMap;

use super::{
    acquisition::AcquiredChunkEvent,
    contracts::{
        ChunkKey, ChunkLoadPoll, ChunkLoadPort, ChunkRequestId, Deadline, GenerationPoll,
        GenerationPort, Resource, ServerError, ServerPhase,
    },
    state::AuthorityState,
};

const SOURCE_LIMIT: usize = 8;

/// One nonblocking pass, including independent offers settled before a refusal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChunkPollReport {
    pub polled: usize,
    pub offered: usize,
    pub pending: usize,
    pub retained: usize,
    pub first_error: Option<ServerError>,
}

enum Phase {
    Bound,
    // An ambiguous successful start has a request; an impossible abort refusal
    // has no request and retains the original port error for ownership diagnosis.
    Quarantined { start_error: Option<ServerError> },
}
struct Record {
    key: ChunkKey,
    generation: u64,
    request: Option<ChunkRequestId>,
    phase: Phase,
    // The event owns its original prepared payload. Refusals move it back here
    // without copying compact blocks or allocating another result envelope.
    event: Option<AcquiredChunkEvent>,
}

/// At most eight current records per source, with no request or key history.
/// Successful offers transfer ownership to authority without releasing its lane.
/// Dropping this value establishes neither cancellation nor provider quiescence.
#[derive(Default)]
pub struct ChunkDriver {
    loads: BTreeMap<ChunkKey, Record>,
    generations: BTreeMap<ChunkKey, Record>,
    stopped: bool,
    fault: Option<ServerError>,
}
impl ChunkDriver {
    pub fn new() -> Self {
        Self::default()
    }
    /// Counts all load ownership, including held bodies and unbound quarantine.
    pub fn pending_loads(&self) -> usize {
        self.loads.len()
    }
    /// Counts all CPU ownership, including held bodies and unbound quarantine.
    pub fn pending_generations(&self) -> usize {
        self.generations.len()
    }
    pub fn held_completions(&self) -> usize {
        self.loads
            .values()
            .chain(self.generations.values())
            .filter(|r| r.event.is_some())
            .count()
    }
    /// The first permanent correlation fault; transient refusals are report-local.
    pub fn last_error(&self) -> Option<ServerError> {
        self.fault
    }
    /// Stops new starts only. Bound work may still offer its final Closing batch.
    pub fn stop_new(&mut self) {
        self.stopped = true;
    }
    fn check_start(
        &self,
        records: &BTreeMap<ChunkKey, Record>,
        key: ChunkKey,
    ) -> Result<(), ServerError> {
        if self.stopped {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closing,
            });
        }
        if let Some(error) = self.fault {
            return Err(error);
        }
        if records.len() == SOURCE_LIMIT {
            return Err(ServerError::Capacity {
                resource: Resource::ChunkRequests,
                limit: SOURCE_LIMIT,
                observed: SOURCE_LIMIT + 1,
            });
        }
        if self.loads.contains_key(&key) || self.generations.contains_key(&key) {
            return Err(ServerError::InvalidInput {
                field: "chunk_driver_request",
            });
        }
        Ok(())
    }
    /// Reserves before starting the borrowed load port, retaining every accepted
    /// start before binding. No callback intervenes in this serial sequence.
    pub fn start_load(
        &mut self,
        authority: &mut AuthorityState,
        loads: &mut dyn ChunkLoadPort,
        key: ChunkKey,
        deadline: Deadline,
    ) -> Result<ChunkRequestId, ServerError> {
        self.check_start(&self.loads, key)?;
        let reservation = authority.reserve_chunk_load(key)?;
        let generation = reservation.generation();
        let request = match loads.start_chunk(key, generation, deadline) {
            Ok(request) => request,
            Err(error) => {
                if let Err(refusal) = authority.abort_chunk_load(reservation, error) {
                    self.loads.insert(
                        key,
                        Record {
                            key,
                            generation,
                            request: None,
                            phase: Phase::Quarantined {
                                start_error: Some(error),
                            },
                            event: None,
                        },
                    );
                    self.fault.get_or_insert(refusal);
                    return Err(refusal);
                }
                return Err(error);
            }
        };
        self.loads.insert(
            key,
            Record {
                key,
                generation,
                request: Some(request),
                phase: Phase::Quarantined { start_error: None },
                event: None,
            },
        );
        if let Err(error) = authority.bind_chunk_load(reservation, request) {
            // A duplicate alias may name another live request. Never cancel,
            // retry binding or poll this ambiguous start as a second target.
            self.fault.get_or_insert(error);
            return Err(error);
        }
        self.loads.get_mut(&key).expect("retained start").phase = Phase::Bound;
        Ok(request)
    }
    /// Starts the independent CPU owner only after authority permits generation.
    pub fn start_generation(
        &mut self,
        authority: &mut AuthorityState,
        generations: &mut dyn GenerationPort,
        key: ChunkKey,
    ) -> Result<ChunkRequestId, ServerError> {
        self.check_start(&self.generations, key)?;
        let reservation = authority.reserve_chunk_generation(key)?;
        let generation = reservation.generation();
        let request = match generations.start_generation(key, generation) {
            Ok(request) => request,
            Err(error) => {
                if let Err(refusal) = authority.abort_chunk_generation(reservation, error) {
                    self.generations.insert(
                        key,
                        Record {
                            key,
                            generation,
                            request: None,
                            phase: Phase::Quarantined {
                                start_error: Some(error),
                            },
                            event: None,
                        },
                    );
                    self.fault.get_or_insert(refusal);
                    return Err(refusal);
                }
                return Err(error);
            }
        };
        self.generations.insert(
            key,
            Record {
                key,
                generation,
                request: Some(request),
                phase: Phase::Quarantined { start_error: None },
                event: None,
            },
        );
        if let Err(error) = authority.bind_chunk_generation(reservation, request) {
            self.fault.get_or_insert(error);
            return Err(error);
        }
        self.generations
            .get_mut(&key)
            .expect("retained start")
            .phase = Phase::Bound;
        Ok(request)
    }
    /// Visits at most sixteen records in Load/Generated, then ChunkKey order.
    /// Each bound request polls once and each held event offers once per pass.
    pub fn poll(
        &mut self,
        authority: &mut AuthorityState,
        loads: &mut dyn ChunkLoadPort,
        generations: &mut dyn GenerationPort,
    ) -> ChunkPollReport {
        let mut report = ChunkPollReport::default();
        self.loads.retain(|_, record| {
            visit(
                record,
                authority,
                &mut report,
                &mut self.fault,
                |key, generation, request| match loads.poll_chunk(request) {
                    ChunkLoadPoll::Pending => None,
                    ChunkLoadPoll::Loaded(result) => Some(AcquiredChunkEvent::Load {
                        key,
                        generation,
                        request,
                        result: Ok(result),
                    }),
                    ChunkLoadPoll::Failed(error) => Some(AcquiredChunkEvent::Load {
                        key,
                        generation,
                        request,
                        result: Err(error),
                    }),
                },
            )
        });
        self.generations.retain(|_, record| {
            visit(
                record,
                authority,
                &mut report,
                &mut self.fault,
                |key, generation, request| match generations.poll_generation(request) {
                    GenerationPoll::Pending => None,
                    GenerationPoll::Ready(result) => Some(AcquiredChunkEvent::Generated {
                        key,
                        generation,
                        request,
                        result: Ok(result),
                    }),
                    GenerationPoll::Failed(error) => Some(AcquiredChunkEvent::Generated {
                        key,
                        generation,
                        request,
                        result: Err(error),
                    }),
                },
            )
        });
        report.retained = self.loads.len() + self.generations.len();
        report
    }
}
fn visit(
    record: &mut Record,
    authority: &mut AuthorityState,
    report: &mut ChunkPollReport,
    fault: &mut Option<ServerError>,
    poll: impl FnOnce(ChunkKey, u64, ChunkRequestId) -> Option<AcquiredChunkEvent>,
) -> bool {
    if let Phase::Quarantined { start_error } = record.phase {
        // Retain the bounded original refusal without retrying an unbound start.
        let _ = start_error;
        return true;
    }
    if record.event.is_none() {
        report.polled += 1;
        record.event = poll(
            record.key,
            record.generation,
            record.request.expect("bound request"),
        );
        if record.event.is_none() {
            report.pending += 1;
            return true;
        }
    }
    let event = record.event.take().expect("held completion");
    match authority.offer_acquired(event) {
        Ok(()) => {
            report.offered += 1;
            false
        }
        Err(rejected) => {
            report.first_error.get_or_insert(rejected.error);
            if !matches!(
                rejected.error,
                ServerError::Capacity {
                    resource: Resource::ChunkResults,
                    ..
                } | ServerError::InvalidState { .. }
            ) {
                fault.get_or_insert(rejected.error);
            }
            record.event = Some(rejected.event);
            true
        }
    }
}

#[cfg(test)]
mod tests;
