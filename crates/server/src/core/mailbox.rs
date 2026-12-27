//! Bounded tick mailbox, chunk-result admission, and cancellation.

use domain::{CommandEnvelope, CommandOrderScratch, order_commands};

use super::contracts::{ChunkRequestId, ChunkResult, Resource, ServerError, SessionKey};
use super::state::AuthorityState;

/// Classified outcome of one chunk-result admission.
///
/// `CancelledDiscarded` and `DuplicateDiscarded` both release the owned
/// completion buffers exactly once and never install a record; the
/// distinction is the counted discard reason the state exposes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkAdmission {
    Admitted,
    CancelledDiscarded,
    DuplicateDiscarded,
}

/// Freezes, orders by `(tick, session, sequence, arrival_index)`, and applies up to `budget` commands.
/// Carries the suffix unchanged, discards stale duplicates, and restores the batch on sort failure.
pub fn budgeted_batch(
    state: &mut AuthorityState,
    tick: u64,
    budget: usize,
) -> Result<Vec<CommandEnvelope>, ServerError> {
    let queued_before_freeze = state.queued_command_len();
    let mut batch = state.freeze_eligible(tick);
    if let Err(error) = sort_batch(&mut batch) {
        state.requeue_frozen(batch, queued_before_freeze)?;
        return Err(error);
    }
    let prefix_len = budget.min(batch.len());
    let suffix = batch.split_off(prefix_len);
    state.requeue_frozen(suffix, queued_before_freeze)?;
    let mut applied = Vec::new();
    for envelope in batch {
        let Some(key) = SessionKey::from_raw(envelope.session()) else {
            continue;
        };
        if state.apply_sequence(key, envelope.sequence()) {
            applied.push(envelope);
        }
    }
    Ok(applied)
}

/// Admits one chunk completion or discards it under a cancellation tombstone or duplicate check.
/// Returns the owned record unchanged when the mailbox is full.
#[allow(clippy::result_large_err)]
pub fn admit_chunk_result(
    state: &mut AuthorityState,
    result: ChunkResult,
) -> Result<ChunkAdmission, ChunkResult> {
    let (cancel_before, duplicate_before) = state.chunk_discard_counts();
    match state.admit_chunk(result) {
        Err(owned) => Err(owned),
        Ok(()) => {
            let (cancel_after, duplicate_after) = state.chunk_discard_counts();
            if cancel_after > cancel_before {
                Ok(ChunkAdmission::CancelledDiscarded)
            } else if duplicate_after > duplicate_before {
                Ok(ChunkAdmission::DuplicateDiscarded)
            } else {
                Ok(ChunkAdmission::Admitted)
            }
        }
    }
}

/// Drops any queued completion for `request` and arms a one-shot cancellation tombstone.
pub fn cancel_chunk_request(state: &mut AuthorityState, request: ChunkRequestId) {
    state.cancel_chunk(request)
}

fn sort_batch(batch: &mut [CommandEnvelope]) -> Result<(), ServerError> {
    let mut scratch =
        CommandOrderScratch::try_with_capacity(batch.len()).map_err(|_| ServerError::Capacity {
            resource: Resource::Commands,
            limit: batch.len(),
            observed: batch.len(),
        })?;
    order_commands(batch, &mut scratch).map_err(|_| ServerError::InvalidInput { field: "arrival" })
}
