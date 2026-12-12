use super::*;

impl MemoryOwner {
    /// Submits one reconcile carrying the local mirror, active or tombstone,
    /// unless the retry wait is still armed.
    pub fn reconcile(
        &mut self,
        companion: CompanionId,
        request_id: AgentRequestId,
    ) -> Result<ReconcileAdmit, ServerError> {
        self.reconcile_admit(companion, request_id, None)
    }

    /// Only finalization may dispatch without waiting for ordinary tick backoff.
    pub(super) fn reconcile_admit(
        &mut self,
        companion: CompanionId,
        request_id: AgentRequestId,
        finalization: Option<Deadline>,
    ) -> Result<ReconcileAdmit, ServerError> {
        self.reap_retirements();
        if finalization.is_none() && self.retry_wait(companion) > 0 {
            return Ok(ReconcileAdmit::Waiting {
                ticks: self.retry_wait(companion),
            });
        }
        let mirror = self
            .mirrors
            .get(&companion)
            .ok_or(ServerError::InvalidInput {
                field: "memory_mirror",
            })?;
        if self.reconciles.contains_key(&companion) {
            return Err(ServerError::InvalidInput {
                field: "memory_reconcile",
            });
        }
        let request = reconcile_request_for(self.leased(request_id)?, companion, mirror)?;
        let epoch = mirror.epoch;
        self.check_business_capacity()?;
        if let Some(deadline) = finalization {
            self.check_finalization_deadline(deadline)?;
        }
        self.agent
            .submit(AgentRequest::Reconcile(request))
            .map_err(|_| unavailable())?;
        self.reconciles
            .insert(companion, ReconcileInflight { request_id, epoch });
        Ok(ReconcileAdmit::Admitted)
    }

    /// Polls admitted reconciles once; one companion's failure never stops
    /// the later companions and rearms its own backoff.
    pub fn poll_reconciles(&mut self) -> Vec<ReconcileSettled> {
        self.poll_reconciles_inner(None)
    }

    pub(super) fn poll_reconciles_inner(
        &mut self,
        mut authority: Option<&mut AuthorityState>,
    ) -> Vec<ReconcileSettled> {
        self.reap_retirements();
        let pending: Vec<(CompanionId, ReconcileInflight)> = self
            .reconciles
            .iter()
            .map(|(companion, record)| (*companion, *record))
            .collect();
        let mut settled = Vec::new();
        for (companion, record) in pending {
            let poll = self.agent.poll(record.request_id);
            let terminal = !matches!(poll, crate::contracts::AgentPoll::Pending);
            if terminal {
                self.reconciles.remove(&companion);
                self.confirmed_bases.remove(&companion);
            }
            match poll {
                crate::contracts::AgentPoll::Pending => {}
                crate::contracts::AgentPoll::Completed(
                    crate::contracts::AgentResponse::Reconcile(response),
                ) => {
                    let (leased, response_companion) = match &response {
                        ReconcileResponse::Active {
                            leased,
                            companion_id,
                            ..
                        }
                        | ReconcileResponse::Inactive {
                            leased,
                            companion_id,
                            ..
                        } => (leased, *companion_id),
                    };
                    let outcome = if authority.is_some()
                        && !self.matches_authority_response(
                            leased,
                            record.request_id,
                            response_companion,
                            companion,
                        ) {
                        ReconcileSettled::Fenced { companion }
                    } else {
                        self.apply_reconcile_response(
                            companion,
                            record.epoch,
                            &response,
                            authority.as_deref_mut(),
                        )
                    };
                    settled.push(outcome);
                }
                crate::contracts::AgentPoll::Completed(_) => {
                    self.reconciles.remove(&companion);
                    self.arm_retry(companion);
                    settled.push(ReconcileSettled::NotReady { companion });
                }
                crate::contracts::AgentPoll::Failed(_) => {
                    self.reconciles.remove(&companion);
                    self.arm_retry(companion);
                    settled.push(ReconcileSettled::NotReady { companion });
                }
            }
            if terminal {
                self.retire_request(record.request_id);
            }
        }
        settled
    }
}
