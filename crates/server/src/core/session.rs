//! Session admission, bounded sequenced intake, and the control plane.

use domain::{CommandEnvelope, CommandOrderScratch, order_commands};
use protocol::{AdmittedLogin, PlayIntent};

use super::contracts::{
    CloseReason, Resource, ServerError, SessionKey, SubmissionReceipt, TransportKind,
};
use super::state::AuthorityState;

/// Admits a protocol-checked login into the active session plane, returning a monotonic nonzero key.
pub fn admit(
    state: &mut AuthorityState,
    login: AdmittedLogin,
    transport: TransportKind,
) -> Result<SessionKey, ServerError> {
    state.allocate(login, transport)
}

/// Routes control intents immediately and enqueues sequenced intents without advancing the sequence watermark.
pub fn submit(
    state: &mut AuthorityState,
    session: SessionKey,
    intent: PlayIntent,
) -> Result<SubmissionReceipt, ServerError> {
    state.accept(session, intent)
}

/// Retires a session once; a second retirement reports `StaleSession`.
pub fn close_session(
    state: &mut AuthorityState,
    session: SessionKey,
    reason: CloseReason,
) -> Result<(), ServerError> {
    state.retire(session, reason)
}

/// Freezes, sorts by `(tick, session, sequence, arrival_index)`, and applies one tick's sequenced batch.
/// Discards stale duplicates; restores the frozen batch to the queue if sorting fails.
pub fn apply_sorted_batch(
    state: &mut AuthorityState,
    tick: u64,
) -> Result<Vec<CommandEnvelope>, ServerError> {
    let queued_before_freeze = state.queued_command_len();
    let mut batch = state.freeze_eligible(tick);
    if let Err(error) = sort_batch(&mut batch) {
        state.requeue_frozen(batch, queued_before_freeze)?;
        return Err(error);
    }
    let mut applied = Vec::new();
    for envelope in &batch {
        let Some(key) = SessionKey::from_raw(envelope.session()) else {
            continue;
        };
        if state.apply_sequence(key, envelope.sequence()) {
            applied.push(*envelope);
        }
    }
    Ok(applied)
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

pub fn set_trusted_observer_enabled(
    state: &mut AuthorityState,
    enabled: bool,
) -> Result<(), ServerError> {
    state.set_trusted_observer_enabled(enabled)
}

/// Attaches one trusted observer between ticks. Does not take a player slot.
pub fn attach_trusted_observer(state: &mut AuthorityState) -> Result<SessionKey, ServerError> {
    state.attach_trusted_observer()
}

/// Detaches one trusted observer between ticks.
pub fn detach_trusted_observer(
    state: &mut AuthorityState,
    session: SessionKey,
) -> Result<(), ServerError> {
    state.detach_trusted_observer(session)
}

/// Queues a trusted-observer center; applied at the next tick boundary.
pub fn set_trusted_observer_center(
    state: &mut AuthorityState,
    session: SessionKey,
    dimension: domain::Dimension,
    center: domain::ChunkPos,
) -> Result<(), ServerError> {
    state.set_trusted_observer_center(session, dimension, center)
}
