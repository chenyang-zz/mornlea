//! Prepared live acquisition and legacy fixture identity checks.

use std::collections::{BTreeMap, BTreeSet};

use crate::core::contracts::{
    ChunkKey, ChunkRequestId, ChunkResult, PhaseReport, RuleCall, RulePhase, ServerError,
};
use crate::core::state::TickContext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct WantRecord {
    generation: u64,
    request: ChunkRequestId,
}

/// Caller-owned chunk want ledger keyed by [`ChunkKey`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChunkWants {
    wanted: BTreeMap<ChunkKey, WantRecord>,
    consumed: BTreeSet<ChunkRequestId>,
}

impl ChunkWants {
    pub fn new() -> Self {
        Self::default()
    }

    /// Issues one want for a key at a generation under one request identity.
    pub fn want(&mut self, key: ChunkKey, generation: u64, request: ChunkRequestId) {
        self.wanted.insert(
            key,
            WantRecord {
                generation,
                request,
            },
        );
    }

    /// Drops the want and returns its issued request id.
    pub fn forget(&mut self, key: ChunkKey) -> Option<ChunkRequestId> {
        self.wanted.remove(&key).map(|want| want.request)
    }

    /// The current want generation and issued request for one key.
    pub fn want_at(&self, key: ChunkKey) -> Option<(u64, ChunkRequestId)> {
        self.wanted
            .get(&key)
            .map(|want| (want.generation, want.request))
    }
}

/// Outcome of one completion at the install gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcquireOutcome {
    Installed,
    Refused(AcquireRefusal),
}

/// Counted refusal reasons for completions the mailbox already admitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcquireRefusal {
    /// No current want for the key.
    NotWanted,
    /// The key is wanted at a different generation or request identity.
    StaleGeneration { wanted: u64, found: u64 },
    /// This request was already answered (installed or failed).
    AlreadyConsumed,
    /// The producer reported a completion error: nothing installs, the
    /// request is consumed, and the want survives for the reconcile retry.
    Failed,
}

/// The install gate for one admitted completion.
pub fn apply(wants: &mut ChunkWants, result: &ChunkResult) -> AcquireOutcome {
    if wants.consumed.contains(&result.request) {
        return AcquireOutcome::Refused(AcquireRefusal::AlreadyConsumed);
    }
    let Some(want) = wants.wanted.get(&result.key) else {
        return AcquireOutcome::Refused(AcquireRefusal::NotWanted);
    };
    if want.request != result.request || want.generation != result.generation {
        return AcquireOutcome::Refused(AcquireRefusal::StaleGeneration {
            wanted: want.generation,
            found: result.generation,
        });
    }
    if result.result.is_err() {
        wants.consumed.insert(result.request);
        return AcquireOutcome::Refused(AcquireRefusal::Failed);
    }
    wants.consumed.insert(result.request);
    AcquireOutcome::Installed
}

/// Applies one drained mailbox batch and reports the phase counts.
pub fn apply_drained(wants: &mut ChunkWants, drained: &[ChunkResult]) -> PhaseReport {
    let mut report = PhaseReport {
        examined: drained.len(),
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for result in drained {
        match apply(wants, result) {
            AcquireOutcome::Installed => report.applied += 1,
            AcquireOutcome::Refused(_) => report.rejected += 1,
        }
    }
    report
}

/// Applies managed prepared completions only for the exact acquisition call.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::Acquire
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        });
    }
    Ok(ctx.apply_live_acquisition())
}
