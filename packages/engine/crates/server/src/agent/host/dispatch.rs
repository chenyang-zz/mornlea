use super::*;

impl PlanHost {
    /// Retries reclamation without repeating a transferred semantic outcome.
    pub(super) fn reap_retirements(&mut self, agent: &mut dyn AgentHandle, clock: &dyn Clock) {
        self.pending_retirements
            .retain(|id| agent.cancel(*id, Deadline::at(clock.monotonic())).is_err());
    }

    pub(super) fn retire_request(
        &mut self,
        agent: &mut dyn AgentHandle,
        clock: &dyn Clock,
        id: AgentRequestId,
    ) {
        if agent.cancel(id, Deadline::at(clock.monotonic())).is_err() {
            self.pending_retirements.insert(id);
        }
    }

    /// Transfer conserves a charged HTTP slot even when retirement refuses.
    fn check_business_capacity(&self) -> Result<(), ServerError> {
        let active = self
            .plans
            .values()
            .filter(|slot| !slot.terminal_transferred)
            .count()
            + self
                .dialogues
                .values()
                .filter(|slot| !slot.terminal_transferred)
                .count();
        if active + self.pending_retirements.len() >= 64 {
            return Err(ServerError::Capacity {
                resource: Resource::AgentRuns,
                limit: 64,
                observed: 65,
            });
        }
        Ok(())
    }

    pub(super) fn cleanup_run(
        &mut self,
        agent: &mut dyn AgentHandle,
        clock: &dyn Clock,
        leased: LeasedIdentity,
        run_id: RunId,
    ) {
        self.reap_retirements(agent, clock);
        if self.check_business_capacity().is_ok()
            && let Some(id) = cancel_admitted_run(agent, clock, leased, run_id)
        {
            self.pending_retirements.insert(id);
        }
    }

    /// Mints a fresh v4 correlation id for a `CancelRun` request.
    ///
    /// Business request and run ids stay caller-minted; only the cancel
    /// envelope needs a new identity, and a deterministic `SplitMix64`
    /// stream over the host counter keeps every dispatch reproducible.
    pub(super) fn mint_cancel_id(&mut self) -> AgentRequestId {
        loop {
            self.cancel_counter = self.cancel_counter.wrapping_add(1);
            let mut state = CANCEL_ID_SALT
                .wrapping_add(self.cancel_counter.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let mut bytes = [0u8; 16];
            for chunk in bytes.chunks_mut(8) {
                state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                state = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                state = (state ^ (state >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                let mixed = state ^ (state >> 31);
                for (index, byte) in chunk.iter_mut().enumerate() {
                    *byte = (mixed >> (index * 8)) as u8;
                }
            }
            bytes[6] = (bytes[6] & 0x0f) | 0x40;
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            if let Ok(id) = AgentRequestId::try_from_bytes(bytes) {
                return id;
            }
        }
    }

    /// Dispatches one plan: validates input, freezes the snapshot through
    /// the registry, submits the business request, and records the slot.
    ///
    /// Every refusal happens before the registry call, so a refused dispatch
    /// registers nothing and submits nothing; a failed submit cancels the
    /// registration it just created.
    pub fn dispatch_plan(
        &mut self,
        agent: &mut dyn AgentHandle,
        snapshots: &mut dyn SnapshotPort,
        clock: &dyn Clock,
        dispatch: PlanDispatch,
    ) -> Result<PlanTicket, ServerError> {
        self.reap_retirements(agent, clock);
        if dispatch.generation == 0 {
            return Err(ServerError::InvalidInput {
                field: "companion_generation",
            });
        }
        if dispatch.deadline_unix_ms < 1 {
            return Err(ServerError::InvalidInput { field: "plan" });
        }
        if dispatch.source_tick != dispatch.snapshot.source_tick() {
            return Err(ServerError::InvalidInput {
                field: "source_tick",
            });
        }
        if self.plans.contains_key(&dispatch.companion) {
            return Err(ServerError::Capacity {
                resource: Resource::AgentRuns,
                limit: 1,
                observed: 2,
            });
        }
        if self.plans.len() + self.dialogues.len() >= WORKER_CAPACITY {
            return Err(ServerError::Capacity {
                resource: Resource::AgentRuns,
                limit: WORKER_CAPACITY,
                observed: WORKER_CAPACITY + 1,
            });
        }
        self.check_business_capacity()?;
        let attempt = self.attempts.get(&dispatch.companion).copied().unwrap_or(0);
        let attempt = attempt.checked_add(1).ok_or(ServerError::InvalidInput {
            field: "companion_attempt",
        })?;
        let instruction = dispatch.snapshot.instruction.clone();
        let frozen = dispatch.snapshot.clone();
        let deadline = Deadline::after(clock.monotonic(), PLAN_REGISTER_TIMEOUT).map_err(|_| {
            ServerError::Agent {
                code: AgentErrorCode::AgentUnavailable,
                status: 503,
            }
        })?;
        let registration = snapshots.register(
            dispatch.namespace,
            dispatch.companion,
            dispatch.generation,
            dispatch.snapshot,
            deadline,
        )?;
        // The gate constructor re-checks the frozen identities before the
        // request becomes visible; a refusal cancels the registration.
        let _gate = CompanionTaskGate::try_new(
            dispatch.companion,
            dispatch.request_id,
            dispatch.run_id,
            registration.id,
            registration.digest,
            dispatch.generation,
            attempt,
        )
        .inspect_err(|_| {
            let _ = snapshots.cancel(registration.id);
        })?;
        let leased = LeasedIdentity {
            base: BaseIdentity {
                request_id: dispatch.request_id,
                client_instance_id: dispatch.client,
                namespace_id: dispatch.namespace,
            },
            lease_id: dispatch.lease,
        };
        let request = PlanRequest::try_new(
            leased,
            dispatch.run_id,
            dispatch.companion,
            dispatch.generation,
            registration.id,
            registration.digest,
            dispatch.deadline_unix_ms,
            registration.mcp_endpoint.clone(),
            base64url_unpadded(&registration.capability),
            instruction,
        )
        .inspect_err(|_| {
            let _ = snapshots.cancel(registration.id);
        })?;
        if let Err(submit_error) = agent.submit(AgentRequest::Plan(request)) {
            let _ = snapshots.cancel(registration.id);
            return Err(submit_error);
        }
        self.attempts.insert(dispatch.companion, attempt);
        self.plans.insert(
            dispatch.companion,
            PlanSlot {
                companion: dispatch.companion,
                generation: dispatch.generation,
                attempt,
                request_id: dispatch.request_id,
                run_id: dispatch.run_id,
                snapshot_id: registration.id,
                digest: registration.digest,
                lease: dispatch.lease,
                fence: dispatch.lease_fence,
                client: dispatch.client,
                namespace: dispatch.namespace,
                frozen,
                terminal_transferred: false,
            },
        );
        Ok(PlanTicket {
            companion: dispatch.companion,
            attempt,
            request_id: dispatch.request_id,
        })
    }

    /// Dispatches one dialogue line request, or skips it when the companion
    /// already holds one or workers are full; oversized persona text and an
    /// out-of-range deadline are refused before any side effect.
    pub fn dispatch_dialogue(
        &mut self,
        agent: &mut dyn AgentHandle,
        clock: &dyn Clock,
        dispatch: DialogueDispatch,
    ) -> Result<DialogueAdmit, ServerError> {
        self.reap_retirements(agent, clock);
        if dispatch.generation == 0 {
            return Err(ServerError::InvalidInput {
                field: "companion_generation",
            });
        }
        if !valid_persona(&dispatch.persona) {
            return Err(ServerError::InvalidInput {
                field: "dialogue_persona",
            });
        }
        if dispatch.deadline_unix_ms < 1
            || dispatch.deadline_unix_ms
                > clock
                    .unix_ms()
                    .saturating_add(DIALOGUE_TIMEOUT_MAX.as_millis() as i64)
        {
            return Err(ServerError::InvalidInput {
                field: "dialogue_deadline",
            });
        }
        if self.dialogues.contains_key(&dispatch.companion) {
            return Ok(DialogueAdmit::Skipped);
        }
        if self.plans.len() + self.dialogues.len() >= WORKER_CAPACITY {
            return Ok(DialogueAdmit::Skipped);
        }
        self.check_business_capacity()?;
        let attempt = self
            .dialogue_attempts
            .get(&dispatch.companion)
            .copied()
            .unwrap_or(0);
        let attempt = attempt.checked_add(1).ok_or(ServerError::InvalidInput {
            field: "dialogue_attempt",
        })?;
        let leased = LeasedIdentity {
            base: BaseIdentity {
                request_id: dispatch.request_id,
                client_instance_id: dispatch.client,
                namespace_id: dispatch.namespace,
            },
            lease_id: dispatch.lease,
        };
        let request = DialogueRequest {
            leased,
            run_id: dispatch.run_id,
            companion_id: dispatch.companion,
            generation: dispatch.generation,
            memory_epoch: dispatch.memory_epoch,
            deadline_unix_ms: dispatch.deadline_unix_ms,
            persona: dispatch.persona,
            fact_node: dispatch.fact,
            environment: dispatch.environment,
            terminal: dispatch.terminal,
        };
        agent.submit(AgentRequest::Dialogue(request))?;
        self.dialogue_attempts.insert(dispatch.companion, attempt);
        self.dialogues.insert(
            dispatch.companion,
            DialogueSlot {
                companion: dispatch.companion,
                generation: dispatch.generation,
                memory_epoch: dispatch.memory_epoch,
                attempt,
                request_id: dispatch.request_id,
                run_id: dispatch.run_id,
                lease: dispatch.lease,
                fence: dispatch.lease_fence,
                client: dispatch.client,
                namespace: dispatch.namespace,
                terminal: dispatch.terminal,
                terminal_transferred: false,
            },
        );
        Ok(DialogueAdmit::Admitted {
            companion: dispatch.companion,
            attempt,
            request_id: dispatch.request_id,
        })
    }
}

/// Cancels one admitted run within the independent failure budget.
///
/// The cancel carries the frozen lease of the failed request; a best-effort
/// attempt that never blocks the caller past the budget. An admitted request
/// that cannot retire in that window returns its identity to the host ledger.
fn cancel_admitted_run(
    agent: &mut dyn AgentHandle,
    clock: &dyn Clock,
    leased: LeasedIdentity,
    run_id: RunId,
) -> Option<AgentRequestId> {
    let deadline = Deadline::after(clock.monotonic(), CANCEL_RUN_TIMEOUT).ok()?;
    let wall_expiry = Instant::now().checked_add(CANCEL_RUN_TIMEOUT)?;
    let request_id = agent
        .submit(AgentRequest::Cancel(CancelRequest { leased, run_id }))
        .ok()?;
    loop {
        match agent.poll(request_id) {
            AgentPoll::Completed(_) | AgentPoll::Failed(_) => {
                return agent
                    .cancel(request_id, Deadline::at(clock.monotonic()))
                    .err()
                    .map(|_| request_id);
            }
            AgentPoll::Pending => {}
        }
        if deadline.expired(clock.monotonic()) || Instant::now() >= wall_expiry {
            return Some(request_id);
        }
        std::thread::sleep(
            Duration::from_millis(1).min(wall_expiry.saturating_duration_since(Instant::now())),
        );
    }
}
