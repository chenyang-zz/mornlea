use super::*;

impl MemoryOwner {
    /// Reserves one terminal operation; a second reservation for the same
    /// companion is refused without touching the first.
    pub fn reserve(&mut self, reservation: CommitReservation) -> Result<(), ServerError> {
        if self.reservations.contains_key(&reservation.companion) {
            return Err(ServerError::InvalidInput {
                field: "memory_reservation",
            });
        }
        if self.reservations.len() >= 64 {
            return Err(ServerError::Capacity {
                resource: Resource::AgentRuns,
                limit: 64,
                observed: 65,
            });
        }
        self.reservations.insert(reservation.companion, reservation);
        Ok(())
    }

    /// Submits the reserved commit; the request repeats the same operation,
    /// base revision, epoch, and summary on every retry, never a new one.
    pub fn commit(
        &mut self,
        companion: CompanionId,
        request_id: AgentRequestId,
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
        let reservation = self
            .reservations
            .get(&companion)
            .ok_or(ServerError::InvalidInput {
                field: "memory_reservation",
            })?;
        if self.commits.contains_key(&companion) {
            return Err(ServerError::InvalidInput {
                field: "memory_commit",
            });
        }
        let request = commit_request_for(self.leased(request_id)?, companion, reservation);
        self.check_business_capacity()?;
        self.agent.submit(AgentRequest::Commit(request))?;
        self.commits
            .insert(companion, CommitInflight { request_id });
        Ok(())
    }

    /// Polls admitted commits once and applies fenced outcomes.
    pub fn poll_commits(&mut self) -> Vec<CommitSettled> {
        self.poll_commits_inner(None)
            .into_iter()
            .map(|settled| settled.outcome)
            .collect()
    }

    pub(super) fn poll_commits_inner(
        &mut self,
        mut authority: Option<&mut AuthorityState>,
    ) -> Vec<CommitSettlement> {
        self.reap_retirements();
        let pending: Vec<(CompanionId, CommitInflight)> = self
            .commits
            .iter()
            .map(|(companion, record)| (*companion, *record))
            .collect();
        let mut settled = Vec::new();
        for (companion, record) in pending {
            let poll = self.agent.poll(record.request_id);
            let terminal = !matches!(poll, crate::contracts::AgentPoll::Pending);
            if terminal {
                self.commits.remove(&companion);
                self.confirmed_bases.remove(&companion);
            }
            match poll {
                crate::contracts::AgentPoll::Pending => {}
                crate::contracts::AgentPoll::Completed(
                    crate::contracts::AgentResponse::Commit(response),
                ) => {
                    let malformed = authority.is_some()
                        && self
                            .reservations
                            .get(&companion)
                            .is_some_and(|proposal| !Self::valid_authority_proposal(proposal));
                    let proposal = authority.as_ref().and_then(|_| {
                        self.reservations
                            .get(&companion)
                            .filter(|proposal| Self::valid_authority_proposal(proposal))
                            .cloned()
                    });
                    let outcome = if authority.is_some()
                        && !self.matches_authority_response(
                            &response.leased,
                            record.request_id,
                            response.companion_id,
                            companion,
                        ) {
                        CommitSettled::Fenced { companion }
                    } else if malformed {
                        self.ready.insert(companion, false);
                        CommitSettled::Failed {
                            companion,
                            error: ServerError::InvalidInput {
                                field: "memory_proposal",
                            },
                        }
                    } else {
                        self.apply_commit_response(companion, &response, authority.as_deref_mut())
                    };
                    let fulfilled = if matches!(outcome, CommitSettled::Applied { .. }) {
                        proposal
                    } else {
                        None
                    };
                    settled.push(CommitSettlement { outcome, fulfilled });
                }
                crate::contracts::AgentPoll::Completed(_) => {
                    self.commits.remove(&companion);
                    settled.push(CommitSettlement {
                        outcome: CommitSettled::Failed {
                            companion,
                            error: unavailable(),
                        },
                        fulfilled: None,
                    });
                }
                crate::contracts::AgentPoll::Failed(error) => {
                    self.commits.remove(&companion);
                    settled.push(CommitSettlement {
                        outcome: CommitSettled::Failed { companion, error },
                        fulfilled: None,
                    });
                }
            }
            if terminal {
                self.retire_request(record.request_id);
            }
        }
        settled
    }
}
