use domain::CompanionId;

use super::contracts::{
    AgentRequestId, CompanionAction, CompanionActionEnvelope, CompanionActionEnvelopeParts,
    CompanionReceipt, Resource, RunId, ServerError, SnapshotId,
};

const MIN_WORLD_Y: i32 = -64;
const MAX_WORLD_Y: i32 = 320;

/// Pending-candidate ceiling across all companions; overflow refuses without consuming an arrival index.
pub const INBOX_CAPACITY: usize = 4;

mod seal {
    pub trait Seal {}
}

/// Sealed marker proving a candidate carries no human-session handle.
pub trait SessionlessCandidate: seal::Seal {}

impl SessionlessCandidate for CompanionActionEnvelope {}
impl seal::Seal for CompanionActionEnvelope {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompanionTaskGateParts {
    pub companion_id: CompanionId,
    pub request_id: AgentRequestId,
    pub run_id: RunId,
    pub snapshot_id: SnapshotId,
    pub snapshot_digest: [u8; 32],
    pub generation: u64,
    pub attempt: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompanionTaskGate {
    companion_id: CompanionId,
    request_id: AgentRequestId,
    run_id: RunId,
    snapshot_id: SnapshotId,
    snapshot_digest: [u8; 32],
    generation: u64,
    attempt: u64,
}

impl CompanionTaskGate {
    /// Freezes an active-task gate; requires a nonzero digest and positive generation and attempt.
    pub fn try_new(parts: CompanionTaskGateParts) -> Result<Self, ServerError> {
        let CompanionTaskGateParts {
            companion_id,
            request_id,
            run_id,
            snapshot_id,
            snapshot_digest,
            generation,
            attempt,
        } = parts;
        if generation == 0 || attempt == 0 {
            return Err(ServerError::InvalidInput {
                field: "companion_generation",
            });
        }
        if snapshot_digest == [0; 32] {
            return Err(ServerError::InvalidInput {
                field: "snapshot_digest",
            });
        }
        Ok(Self {
            companion_id,
            request_id,
            run_id,
            snapshot_id,
            snapshot_digest,
            generation,
            attempt,
        })
    }

    pub fn companion_id(&self) -> CompanionId {
        self.companion_id
    }

    pub fn request_id(&self) -> AgentRequestId {
        self.request_id
    }

    pub fn run_id(&self) -> RunId {
        self.run_id
    }

    pub fn snapshot_id(&self) -> SnapshotId {
        self.snapshot_id
    }

    pub fn snapshot_digest(&self) -> [u8; 32] {
        self.snapshot_digest
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn attempt(&self) -> u64 {
        self.attempt
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueuedCandidate {
    pub arrival_index: u64,
    pub envelope: CompanionActionEnvelope,
}

pub struct CompanionIngress {
    pending: Vec<QueuedCandidate>,
    next_arrival: u64,
}

impl CompanionIngress {
    /// Reserves the inbox storage up front so admission cannot hit an
    /// allocation failure after validation.
    pub fn try_new() -> Result<Self, ServerError> {
        let mut pending = Vec::new();
        pending
            .try_reserve_exact(INBOX_CAPACITY)
            .map_err(|_| ServerError::Capacity {
                resource: Resource::Commands,
                limit: INBOX_CAPACITY,
                observed: INBOX_CAPACITY,
            })?;
        Ok(Self {
            pending,
            next_arrival: 0,
        })
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Validates provenance, source tick, and payload before capacity; refusals mutate nothing.
    pub fn admit(
        &mut self,
        gate: &CompanionTaskGate,
        tick: u64,
        candidate: CompanionActionEnvelope,
    ) -> Result<CompanionReceipt, ServerError> {
        self.validate_provenance(gate, tick, &candidate)?;
        validate_payload(&candidate)?;
        self.refuse_duplicate(&candidate)?;
        if self.pending.len() >= INBOX_CAPACITY {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: INBOX_CAPACITY,
                observed: self.pending.len() + 1,
            });
        }
        let arrival_index = self.next_arrival;
        let next = arrival_index.checked_add(1).ok_or(ServerError::Capacity {
            resource: Resource::Arrivals,
            limit: usize::MAX,
            observed: usize::MAX,
        })?;
        self.next_arrival = next;
        self.pending.push(QueuedCandidate {
            arrival_index,
            envelope: candidate,
        });
        Ok(CompanionReceipt::new(tick, arrival_index))
    }

    /// Drains all pending candidates in arrival order while keeping arrival indices monotonic.
    pub fn drain(&mut self) -> Vec<QueuedCandidate> {
        std::mem::take(&mut self.pending)
    }

    fn validate_provenance(
        &self,
        gate: &CompanionTaskGate,
        tick: u64,
        candidate: &CompanionActionEnvelope,
    ) -> Result<(), ServerError> {
        if candidate.companion_id != gate.companion_id {
            return Err(ServerError::InvalidInput {
                field: "companion_id",
            });
        }
        if candidate.generation != gate.generation {
            return Err(ServerError::InvalidInput {
                field: "companion_generation",
            });
        }
        if candidate.attempt != gate.attempt {
            return Err(ServerError::InvalidInput {
                field: "companion_attempt",
            });
        }
        if candidate.request_id != gate.request_id {
            return Err(ServerError::InvalidInput {
                field: "agent_request_id",
            });
        }
        if candidate.run_id != gate.run_id {
            return Err(ServerError::InvalidInput { field: "run_id" });
        }
        if candidate.snapshot_id != gate.snapshot_id {
            return Err(ServerError::InvalidInput {
                field: "snapshot_id",
            });
        }
        if candidate.snapshot_digest != gate.snapshot_digest {
            return Err(ServerError::InvalidInput {
                field: "snapshot_digest",
            });
        }
        if candidate.source_tick > tick {
            return Err(ServerError::InvalidInput {
                field: "source_tick",
            });
        }
        Ok(())
    }

    fn refuse_duplicate(&self, candidate: &CompanionActionEnvelope) -> Result<(), ServerError> {
        if self.pending.iter().any(|queued| {
            let envelope = &queued.envelope;
            envelope.request_id == candidate.request_id
                && envelope.generation == candidate.generation
                && envelope.attempt == candidate.attempt
        }) {
            return Err(ServerError::InvalidInput {
                field: "companion_action",
            });
        }
        Ok(())
    }
}

fn validate_payload(candidate: &CompanionActionEnvelope) -> Result<(), ServerError> {
    let _ = CompanionActionEnvelope::try_new(CompanionActionEnvelopeParts {
        companion_id: candidate.companion_id,
        source_tick: candidate.source_tick,
        request_id: candidate.request_id,
        run_id: candidate.run_id,
        snapshot_id: candidate.snapshot_id,
        generation: candidate.generation,
        attempt: candidate.attempt,
        snapshot_digest: candidate.snapshot_digest,
        action: candidate.action.clone(),
    })?;
    let target = match candidate.action {
        CompanionAction::MineHold { target } => Some(target),
        CompanionAction::Place { target, .. } => Some(target),
        CompanionAction::Move { .. } | CompanionAction::MineRelease => None,
    };
    if let Some(target) = target
        && (target.y() < MIN_WORLD_Y || target.y() >= MAX_WORLD_Y)
    {
        return Err(ServerError::InvalidInput { field: "target" });
    }
    Ok(())
}
