use super::*;

/// Builds one commit request from the reservation; kept beside the owner so
/// retries resubmit the identical operation, base revision, epoch, and
/// summary.
pub(super) fn commit_request_for(
    leased: LeasedIdentity,
    companion: CompanionId,
    reservation: &CommitReservation,
) -> CommitRequest {
    CommitRequest {
        leased,
        companion_id: companion,
        memory_epoch: reservation.memory_epoch,
        base_revision: reservation.base_revision,
        operation_id: reservation.operation,
        summary: reservation.summary.clone(),
    }
}

/// Builds one delete request advancing exactly one epoch toward the
/// tombstone.
pub(super) fn delete_request_for(
    leased: LeasedIdentity,
    companion: CompanionId,
    old_epoch: u64,
    new_epoch: u64,
    tombstone: OperationId,
) -> DeleteRequest {
    DeleteRequest {
        leased,
        companion_id: companion,
        old_memory_epoch: old_epoch,
        new_memory_epoch: new_epoch,
        tombstone_operation_id: tombstone,
    }
}

/// Builds one reconcile request from the local mirror; an inactive mirror
/// without a tombstone is refused before any side effect.
pub(super) fn reconcile_request_for(
    leased: LeasedIdentity,
    companion: CompanionId,
    mirror: &MemoryMirror,
) -> Result<ReconcileRequest, ServerError> {
    if mirror.active {
        Ok(ReconcileRequest::Active {
            leased,
            companion_id: companion,
            memory_epoch: mirror.epoch,
            mirror: mirror.state(),
        })
    } else {
        let Some(tombstone) = mirror.tombstone else {
            return Err(ServerError::InvalidInput {
                field: "memory_tombstone",
            });
        };
        Ok(ReconcileRequest::Inactive {
            leased,
            companion_id: companion,
            memory_epoch: mirror.epoch,
            tombstone_operation_id: tombstone,
        })
    }
}

pub(super) fn unavailable() -> ServerError {
    ServerError::Agent {
        code: crate::contracts::AgentErrorCode::AgentUnavailable,
        status: 503,
    }
}
