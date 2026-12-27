use super::*;

impl MemoryOwner {
    pub(super) fn leased(&self, request_id: AgentRequestId) -> Result<LeasedIdentity, ServerError> {
        Ok(LeasedIdentity {
            base: BaseIdentity {
                request_id,
                client_instance_id: self.client,
                namespace_id: self.namespace,
            },
            lease_id: self.lease.ok_or(ServerError::InvalidInput {
                field: "memory_lease",
            })?,
        })
    }

    pub(super) fn arm_retry(&mut self, companion: CompanionId) {
        let retry = self.retries.entry(companion).or_default();
        retry.attempts = retry.attempts.saturating_add(1).min(RECONCILE_MAX_ATTEMPTS);
        retry.wait_ticks = reconcile_wait_ticks(retry.attempts);
        self.ready.insert(companion, false);
    }

    pub(super) fn clear_retry(&mut self, companion: CompanionId) {
        self.retries.remove(&companion);
        self.ready.insert(companion, true);
    }

    pub(super) fn resolve_reservation(
        &mut self,
        companion: CompanionId,
        epoch: u64,
        revision: u64,
        operation: OperationId,
        summary: &str,
    ) -> Option<CommitReservation> {
        let reservation = self.reservations.get(&companion)?;
        if reservation.memory_epoch != epoch
            || reservation.base_revision.checked_add(1)? != revision
            || reservation.operation != operation
            || reservation.summary != summary
        {
            return None;
        }
        self.reservations.remove(&companion)
    }

    pub(super) fn apply_commit_response(
        &mut self,
        companion: CompanionId,
        response: &CommitResponse,
        authority: Option<&mut AuthorityState>,
    ) -> CommitSettled {
        let Some(reservation) = self.reservations.get(&companion).cloned() else {
            self.commits.remove(&companion);
            return CommitSettled::Fenced { companion };
        };
        if response.memory_epoch != reservation.memory_epoch
            || response.operation_id != reservation.operation
            || response.committed_revision.get() != reservation.base_revision + 1
        {
            self.commits.remove(&companion);
            return CommitSettled::Fenced { companion };
        }
        let revision = response.committed_revision.get();
        if let Some(authority) = authority {
            if let Err(error) = self.accept_commit_authority(authority, &reservation, revision) {
                self.ready.insert(companion, false);
                self.commits.remove(&companion);
                return CommitSettled::Failed { companion, error };
            }
        } else if let Some(mirror) = self.mirrors.get_mut(&companion) {
            mirror.revision = revision;
            mirror.operation = Some(reservation.operation);
            mirror.summary = reservation.summary.clone();
        }
        self.commits.remove(&companion);
        self.reservations.remove(&companion);
        CommitSettled::Applied {
            companion,
            revision,
        }
    }

    pub(super) fn apply_reconcile_response(
        &mut self,
        companion: CompanionId,
        requested_epoch: u64,
        response: &ReconcileResponse,
        authority: Option<&mut AuthorityState>,
    ) -> ReconcileSettled {
        match response {
            ReconcileResponse::Active {
                memory_epoch,
                memory,
                ..
            } => {
                if *memory_epoch != requested_epoch {
                    self.reconciles.remove(&companion);
                    return ReconcileSettled::Fenced { companion };
                }
                if let Some(authority) = authority {
                    self.apply_active_authority(authority, companion, *memory_epoch, memory)
                } else {
                    self.apply_active_reconcile(companion, *memory_epoch, memory)
                }
            }
            ReconcileResponse::Inactive {
                memory_epoch,
                tombstone_operation_id,
                ..
            } => {
                if *memory_epoch != requested_epoch {
                    self.reconciles.remove(&companion);
                    return ReconcileSettled::Fenced { companion };
                }
                if let Some(authority) = authority {
                    return self.apply_inactive_authority(
                        authority,
                        companion,
                        *memory_epoch,
                        *tombstone_operation_id,
                    );
                }
                let mirror = self.mirrors.get(&companion).cloned();
                let Some(mirror) = mirror else {
                    self.reconciles.remove(&companion);
                    return ReconcileSettled::Fenced { companion };
                };
                if mirror.active || mirror.epoch != *memory_epoch {
                    self.reconciles.remove(&companion);
                    self.arm_retry(companion);
                    return ReconcileSettled::NotReady { companion };
                }
                self.reconciles.remove(&companion);
                if mirror.tombstone != Some(*tombstone_operation_id) {
                    self.arm_retry(companion);
                    return ReconcileSettled::NotReady { companion };
                }
                self.clear_retry(companion);
                ReconcileSettled::Ready {
                    companion,
                    fulfilled: None,
                }
            }
        }
    }

    fn apply_active_reconcile(
        &mut self,
        companion: CompanionId,
        epoch: u64,
        memory: &MemoryState,
    ) -> ReconcileSettled {
        let mirror = self.mirrors.get(&companion).cloned();
        let Some(mirror) = mirror else {
            self.reconciles.remove(&companion);
            return ReconcileSettled::Fenced { companion };
        };
        if !mirror.active || mirror.epoch != epoch {
            self.reconciles.remove(&companion);
            self.arm_retry(companion);
            return ReconcileSettled::NotReady { companion };
        }
        match memory {
            MemoryState::Absent => {
                self.reconciles.remove(&companion);
                if mirror.revision != 0 {
                    self.arm_retry(companion);
                    return ReconcileSettled::NotReady { companion };
                }
                self.clear_retry(companion);
                ReconcileSettled::Ready {
                    companion,
                    fulfilled: None,
                }
            }
            MemoryState::Present {
                revision,
                operation_id,
                summary,
            } => {
                let revision = revision.get();
                if revision < mirror.revision
                    || (revision == mirror.revision
                        && (mirror.operation != Some(*operation_id) || mirror.summary != *summary))
                {
                    self.reconciles.remove(&companion);
                    self.arm_retry(companion);
                    return ReconcileSettled::NotReady { companion };
                }
                if let Some(live) = self.mirrors.get_mut(&companion) {
                    live.revision = revision;
                    live.operation = Some(*operation_id);
                    live.summary = summary.clone();
                }
                let fulfilled =
                    self.resolve_reservation(companion, epoch, revision, *operation_id, summary);
                self.reconciles.remove(&companion);
                self.clear_retry(companion);
                ReconcileSettled::Ready {
                    companion,
                    fulfilled,
                }
            }
        }
    }

    pub(super) fn apply_delete_response(
        &mut self,
        record: &DeleteInflight,
        companion: CompanionId,
        response: &DeleteResponse,
    ) -> DeleteSettled {
        if response.memory_epoch != record.new_epoch
            || response.tombstone_operation_id != record.tombstone
            || response.companion_id != companion
        {
            return DeleteSettled::Fenced { companion };
        }
        if let Some(mirror) = self.mirrors.get_mut(&companion) {
            mirror.active = false;
            mirror.epoch = record.new_epoch;
            mirror.tombstone = Some(record.tombstone);
        }
        self.deletes.remove(&companion);
        self.delete_intents.remove(&companion);
        self.reservations.remove(&companion);
        DeleteSettled::Deleted {
            companion,
            epoch: record.new_epoch,
        }
    }
}
