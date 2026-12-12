use super::*;

impl MemoryOwner {
    /// Submits one delete advancing the epoch by exactly one toward the
    /// tombstone.
    pub fn delete(
        &mut self,
        companion: CompanionId,
        request_id: AgentRequestId,
        tombstone: OperationId,
    ) -> Result<(), ServerError> {
        self.reap_retirements();
        let mirror = self
            .mirrors
            .get(&companion)
            .ok_or(ServerError::InvalidInput {
                field: "memory_mirror",
            })?;
        if !mirror.active {
            return Err(ServerError::InvalidInput {
                field: "memory_mirror",
            });
        }
        if self.deletes.contains_key(&companion) || self.commits.contains_key(&companion) {
            return Err(ServerError::InvalidInput {
                field: "memory_delete",
            });
        }
        let old_epoch = mirror.epoch;
        let new_epoch = old_epoch.checked_add(1).ok_or(ServerError::InvalidInput {
            field: "memory_epoch",
        })?;
        let request = delete_request_for(
            self.leased(request_id)?,
            companion,
            old_epoch,
            new_epoch,
            tombstone,
        );
        self.check_business_capacity()?;
        let intent = DeleteIntent {
            new_epoch,
            tombstone,
        };
        // A retry keeps the original tombstone identity after HTTP retirement.
        if let Some(retained) = self.delete_intents.get(&companion) {
            if *retained != intent {
                return Err(ServerError::InvalidInput {
                    field: "memory delete intent",
                });
            }
        } else if self.delete_intents.len() >= 64 {
            return Err(ServerError::Capacity {
                resource: Resource::AgentRuns,
                limit: 64,
                observed: 65,
            });
        }
        self.agent
            .submit(AgentRequest::Delete(request))
            .map_err(|_| unavailable())?;
        self.delete_intents.insert(companion, intent);
        self.deletes.insert(
            companion,
            DeleteInflight {
                request_id,
                new_epoch,
                tombstone,
            },
        );
        Ok(())
    }

    /// Polls admitted deletes once and installs matching tombstones.
    pub fn poll_deletes(&mut self) -> Vec<DeleteSettled> {
        self.poll_deletes_inner(None)
    }

    pub(super) fn poll_deletes_inner(
        &mut self,
        mut authority: Option<&mut AuthorityState>,
    ) -> Vec<DeleteSettled> {
        self.reap_retirements();
        let pending: Vec<(CompanionId, DeleteInflight)> = self
            .deletes
            .iter()
            .map(|(companion, record)| (*companion, *record))
            .collect();
        let mut settled = Vec::new();
        for (companion, record) in pending {
            let poll = self.agent.poll(record.request_id);
            let terminal = !matches!(poll, crate::contracts::AgentPoll::Pending);
            if terminal {
                self.deletes.remove(&companion);
                self.confirmed_bases.remove(&companion);
            }
            match poll {
                crate::contracts::AgentPoll::Pending => {}
                crate::contracts::AgentPoll::Completed(
                    crate::contracts::AgentResponse::Delete(response),
                ) => {
                    let outcome = if authority.is_some()
                        && (!self.matches_authority_response(
                            &response.leased,
                            record.request_id,
                            response.companion_id,
                            companion,
                        ) || response.memory_epoch != record.new_epoch
                            || response.tombstone_operation_id != record.tombstone)
                    {
                        DeleteSettled::Fenced { companion }
                    } else if let Some(authority) = authority.as_deref_mut() {
                        match self
                            .confirm_delete_authority(authority, companion, &record, &response)
                        {
                            Ok(()) => self.apply_delete_response(&record, companion, &response),
                            Err(error) => {
                                self.ready.insert(companion, false);
                                DeleteSettled::Failed { companion, error }
                            }
                        }
                    } else {
                        self.apply_delete_response(&record, companion, &response)
                    };
                    settled.push(outcome);
                }
                crate::contracts::AgentPoll::Completed(_) => {
                    self.deletes.remove(&companion);
                    settled.push(DeleteSettled::Failed {
                        companion,
                        error: unavailable(),
                    });
                }
                crate::contracts::AgentPoll::Failed(error) => {
                    self.deletes.remove(&companion);
                    settled.push(DeleteSettled::Failed { companion, error });
                }
            }
            if terminal {
                self.retire_request(record.request_id);
            }
        }
        settled
    }
}
