use super::*;

impl PlanHost {
    /// Polls admitted business requests once; successful responses wait in
    /// the outcome queue while every failure path cancels its registry entry
    /// and sends an independent `CancelRun` for the admitted run.
    ///
    /// A permanently invalid terminal echo releases only its own gate. A full
    /// outcome queue retains the untransferred request for the next drain.
    pub fn drain_outcomes(
        &mut self,
        agent: &mut dyn AgentHandle,
        snapshots: &mut dyn SnapshotPort,
        clock: &dyn Clock,
    ) -> Result<DrainReport, ServerError> {
        self.reap_retirements(agent, clock);
        let mut report = DrainReport::default();
        let companions: Vec<CompanionId> = self.plans.keys().copied().collect();
        for companion in companions {
            let Some(slot) = self.plans.get(&companion) else {
                continue;
            };
            if slot.terminal_transferred {
                continue;
            }
            match agent.poll(slot.request_id) {
                AgentPoll::Pending => {}
                AgentPoll::Completed(AgentResponse::Plan(response)) => {
                    if response.leased.base.request_id != slot.request_id {
                        let error = ServerError::Agent {
                            code: AgentErrorCode::InvalidModelOutput,
                            status: 422,
                        };
                        self.fail_plan_slot(agent, snapshots, clock, companion, &error);
                        report.failed += 1;
                        continue;
                    }
                    if self.outcomes.len() >= OUTCOME_CAPACITY {
                        continue;
                    }
                    let _ = snapshots.complete(slot.snapshot_id);
                    self.outcomes.push_back(QueuedOutcome::Plan {
                        companion,
                        attempt: slot.attempt,
                        response,
                    });
                    let request_id = slot.request_id;
                    self.plans.get_mut(&companion).unwrap().terminal_transferred = true;
                    self.retire_request(agent, clock, request_id);
                    report.completed += 1;
                }
                AgentPoll::Completed(_) => {
                    self.fail_plan_slot(
                        agent,
                        snapshots,
                        clock,
                        companion,
                        &ServerError::Agent {
                            code: AgentErrorCode::InvalidModelOutput,
                            status: 422,
                        },
                    );
                    report.failed += 1;
                }
                AgentPoll::Failed(error) => {
                    self.fail_plan_slot(agent, snapshots, clock, companion, &error);
                    report.failed += 1;
                }
            }
        }
        let speakers: Vec<CompanionId> = self.dialogues.keys().copied().collect();
        for companion in speakers {
            let Some(slot) = self.dialogues.get(&companion) else {
                continue;
            };
            if slot.terminal_transferred {
                continue;
            }
            match agent.poll(slot.request_id) {
                AgentPoll::Pending => {}
                AgentPoll::Completed(AgentResponse::Dialogue(response)) => {
                    if response.leased.base.request_id != slot.request_id {
                        let error = ServerError::Agent {
                            code: AgentErrorCode::InvalidModelOutput,
                            status: 422,
                        };
                        self.fail_dialogue_slot(agent, clock, companion, &error);
                        report.failed += 1;
                        continue;
                    }
                    if self.outcomes.len() >= OUTCOME_CAPACITY {
                        continue;
                    }
                    self.outcomes.push_back(QueuedOutcome::Dialogue {
                        companion,
                        attempt: slot.attempt,
                        response,
                    });
                    let request_id = slot.request_id;
                    self.dialogues
                        .get_mut(&companion)
                        .unwrap()
                        .terminal_transferred = true;
                    self.retire_request(agent, clock, request_id);
                    report.completed += 1;
                }
                AgentPoll::Completed(_) => {
                    self.fail_dialogue_slot(
                        agent,
                        clock,
                        companion,
                        &ServerError::Agent {
                            code: AgentErrorCode::InvalidModelOutput,
                            status: 422,
                        },
                    );
                    report.failed += 1;
                }
                AgentPoll::Failed(error) => {
                    self.fail_dialogue_slot(agent, clock, companion, &error);
                    report.failed += 1;
                }
            }
        }
        Ok(report)
    }

    /// Cleans one failed plan slot: releases the gate, cancels the registry
    /// entry, sends the independent `CancelRun`, and records the failure.
    fn fail_plan_slot(
        &mut self,
        agent: &mut dyn AgentHandle,
        snapshots: &mut dyn SnapshotPort,
        clock: &dyn Clock,
        companion: CompanionId,
        error: &ServerError,
    ) {
        let Some(slot) = self.plans.remove(&companion) else {
            return;
        };
        self.retire_request(agent, clock, slot.request_id);
        let _ = snapshots.cancel(slot.snapshot_id);
        let leased = LeasedIdentity {
            base: BaseIdentity {
                request_id: self.mint_cancel_id(),
                client_instance_id: slot.client,
                namespace_id: slot.namespace,
            },
            lease_id: slot.lease,
        };
        self.cleanup_run(agent, clock, leased, slot.run_id);
        self.failures.push(PlanFailure {
            companion,
            attempt: slot.attempt,
            kind: classify_failure(error),
        });
    }

    /// Cleans one failed dialogue slot: releases the gate, sends the
    /// independent `CancelRun`, and records the failure.
    fn fail_dialogue_slot(
        &mut self,
        agent: &mut dyn AgentHandle,
        clock: &dyn Clock,
        companion: CompanionId,
        error: &ServerError,
    ) {
        let Some(slot) = self.dialogues.remove(&companion) else {
            return;
        };
        self.retire_request(agent, clock, slot.request_id);
        let leased = LeasedIdentity {
            base: BaseIdentity {
                request_id: self.mint_cancel_id(),
                client_instance_id: slot.client,
                namespace_id: slot.namespace,
            },
            lease_id: slot.lease,
        };
        self.cleanup_run(agent, clock, leased, slot.run_id);
        self.failures.push(PlanFailure {
            companion,
            attempt: slot.attempt,
            kind: classify_failure(error),
        });
    }
}
