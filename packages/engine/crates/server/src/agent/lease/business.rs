use super::*;

impl AgentHandle for LeaseController {
    fn submit(&mut self, request: AgentRequest) -> Result<AgentRequestId, ServerError> {
        let (leased, id) = business_identity(&request)?;
        let mut core = self.shared.core.lock().unwrap();
        let finalizer = is_finalizer_request(&request);
        if core.closed || (core.phase == ControlPhase::Frozen && !finalizer) {
            return Err(unavailable());
        }
        if core.business.contains_key(&id) {
            return Err(ServerError::InvalidInput {
                field: "agent_request_id",
            });
        }
        // Freeze closes planner work while finalization keeps the retained
        // identity until release. A caller cannot borrow another namespace.
        let now = self.shared.clock.monotonic();
        let (lease_snapshot, fence_snapshot) =
            eligible_business_lease(&core, finalizer, now).ok_or_else(unavailable)?;
        if leased.lease_id != lease_snapshot
            || leased.base.client_instance_id != self.shared.config.client_instance_id
            || leased.base.namespace_id != self.shared.config.namespace_id
        {
            return Err(unavailable());
        }
        if core.business.len() >= 64 {
            return Err(ServerError::Capacity {
                resource: Resource::AgentRuns,
                limit: 64,
                observed: 65,
            });
        }
        let deadline = Deadline::after(now, crate::agent::http::BUSINESS_RPC_TIMEOUT)?;
        let cancel = RpcCancellation::default();
        let state = Arc::new(Mutex::new(BusinessState::Pending));
        let worker_cancel = cancel.clone();
        let worker_state = state.clone();
        let shared = self.shared.clone();
        // One RPC per admission. The correlation lock also prevents the worker
        // from publishing before its actual join is installed in the owner map.
        let join = std::thread::Builder::new()
            .spawn(move || {
                let outcome = shared
                    .wire
                    .rpc_cancellable(request, deadline, &worker_cancel);
                let poll = {
                    let core = shared.core.lock().unwrap();
                    if worker_cancel.is_cancelled() || core.closed {
                        AgentPoll::Failed(unavailable())
                    } else {
                        let correlated =
                            eligible_business_lease(&core, finalizer, shared.clock.monotonic())
                                == Some((lease_snapshot, fence_snapshot));
                        match (outcome, correlated) {
                            (Ok(response), true) => AgentPoll::Completed(response),
                            (Ok(_), false) => AgentPoll::Failed(unavailable()),
                            (Err(error), _) => AgentPoll::Failed(error),
                        }
                    }
                };
                *worker_state.lock().unwrap() = BusinessState::Done(poll);
            })
            .map_err(|_| unavailable())?;
        core.business.insert(
            id,
            BusinessSlot {
                cancel,
                state,
                join: Some(join),
            },
        );
        Ok(id)
    }

    fn poll(&mut self, id: AgentRequestId) -> AgentPoll {
        let core = self.shared.core.lock().unwrap();
        let Some(slot) = core.business.get(&id) else {
            return AgentPoll::Failed(unavailable());
        };
        if slot.join.as_ref().is_some_and(|join| !join.is_finished()) {
            return AgentPoll::Pending;
        }
        match &*slot.state.lock().unwrap() {
            BusinessState::Pending => AgentPoll::Failed(ServerError::Internal {
                invariant: "agent business worker",
            }),
            BusinessState::Done(poll) => poll.clone(),
        }
    }

    fn cancel(&mut self, id: AgentRequestId, deadline: Deadline) -> Result<(), ServerError> {
        let cancel = {
            let core = self.shared.core.lock().unwrap();
            let Some(slot) = core.business.get(&id) else {
                return Ok(());
            };
            slot.cancel.clone()
        };
        cancel.cancel();
        let mut wall_expiry = None;
        loop {
            let retired = {
                let mut core = self.shared.core.lock().unwrap();
                // Another shared handle may already have consumed the join.
                // Proven absence completes retirement, including after a panic.
                let Some(slot) = core.business.get(&id) else {
                    return Ok(());
                };
                if slot.join.as_ref().is_some_and(|join| join.is_finished()) {
                    core.business.remove(&id)
                } else {
                    None
                }
            };
            if let Some(mut slot) = retired {
                // Only a finished producer can relinquish its charged slot;
                // joining outside the core lock consumes its outcome exactly once.
                return slot
                    .join
                    .take()
                    .ok_or(ServerError::Internal {
                        invariant: "agent business worker",
                    })?
                    .join()
                    .map_err(|_| ServerError::Internal {
                        invariant: "agent business worker",
                    });
            }
            let now = self.shared.clock.monotonic();
            let expiry = match wall_expiry {
                Some(expiry) => expiry,
                None => {
                    // A paused controller clock cannot extend caller ownership
                    // waits. The real clock only bounds this retirement attempt.
                    let expiry = Instant::now()
                        .checked_add(deadline.instant().saturating_duration_since(now))
                        .ok_or(ServerError::InvalidInput { field: "deadline" })?;
                    wall_expiry = Some(expiry);
                    expiry
                }
            };
            let wall_now = Instant::now();
            if deadline.expired(now) || wall_now >= expiry {
                return Err(ServerError::Timeout {
                    operation: Operation::AgentRpc,
                });
            }
            std::thread::sleep(
                Duration::from_millis(2)
                    .min(deadline.instant().saturating_duration_since(now))
                    .min(expiry.saturating_duration_since(wall_now)),
            );
        }
    }

    fn freeze(&mut self, clock: &dyn Clock) -> Option<FrozenLease> {
        let mut core = self.shared.core.lock().unwrap();
        if !core.closed {
            // Fence every late outcome without relinquishing its producer handle.
            match core.control_revision.checked_add(1) {
                Some(revision) => {
                    core.control_revision = revision;
                    core.phase = ControlPhase::Frozen;
                }
                None => {
                    core.closed = true;
                    core.phase = ControlPhase::Closed;
                }
            }
            core.inflight = None;
        }
        if let Some(worker) = &core.worker {
            // Freeze has no caller deadline, so it can only signal the producer.
            // Close still owns the join if fencing overflowed or an RPC hangs.
            worker.cancel.cancel();
        }
        if core.closed {
            return None;
        }
        if core.frozen.is_none() && !core.released {
            let retained = core
                .active
                .as_ref()
                .filter(|active| active.expires_at > clock.monotonic())
                .map(|active| (active.id, active.fence, active.expires_at));
            if let Some((id, fence, expires_at)) = retained {
                core.frozen = Some(FrozenLease {
                    client: self.shared.config.client_instance_id,
                    namespace: self.shared.config.namespace_id,
                    lease: id,
                    lease_fence: fence,
                    expires_at,
                });
            }
        }
        // Release retries retain the same frozen identity until success/expiry.
        core.frozen
            .clone()
            .filter(|lease| lease.expires_at > clock.monotonic())
    }

    fn release(&mut self, lease: &FrozenLease, deadline: Deadline) -> Result<(), ServerError> {
        let request = {
            let mut core = self.shared.core.lock().unwrap();
            if core.closed {
                return Err(unavailable());
            }
            if core.released {
                return Ok(());
            }
            let Some(frozen) = &core.frozen else {
                // Nothing retained: the machine phase records the skip
                // instead of inventing a receipt.
                core.released = true;
                return Ok(());
            };
            if frozen.lease != lease.lease
                || frozen.lease_fence != lease.lease_fence
                || frozen.client != lease.client
                || frozen.namespace != lease.namespace
            {
                return Err(ServerError::InvalidInput { field: "lease" });
            }
            if frozen.expires_at <= self.shared.clock.monotonic() {
                // Expiry permits the skip.
                core.released = true;
                return Ok(());
            }
            AgentRequest::Release(LeasedIdentity {
                base: BaseIdentity {
                    request_id: self.mint_request_id(),
                    client_instance_id: lease.client,
                    namespace_id: lease.namespace,
                },
                lease_id: lease.lease,
            })
        };
        let outcome = self.shared.wire.rpc(request, deadline);
        let mut core = self.shared.core.lock().unwrap();
        match outcome {
            Ok(AgentResponse::Release(echo))
                if echo.leased.lease_id == lease.lease
                    && echo.leased.base.client_instance_id == lease.client
                    && echo.leased.base.namespace_id == lease.namespace =>
            {
                core.released = true;
                core.frozen = None;
                Ok(())
            }
            Ok(_) => Err(unavailable()),
            // A failed release keeps the frozen identity for the retry.
            Err(error) => Err(error),
        }
    }

    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        let first_close = {
            let mut core = self.shared.core.lock().unwrap();
            // Closed phase alone may reflect revision overflow, not wire close.
            // The separate marker makes retries resume all retained ownership.
            let first_close = !core.close_started;
            core.close_started = true;
            core.closed = true;
            core.phase = ControlPhase::Closed;
            if first_close && let Some(revision) = core.control_revision.checked_add(1) {
                core.control_revision = revision;
            }
            core.active = None;
            core.inflight = None;
            core.frozen = None;
            if let Some(worker) = &core.worker {
                worker.cancel.cancel();
            }
            for slot in core.business.values() {
                slot.cancel.cancel();
            }
            first_close
        };
        if first_close {
            // Interrupt request sockets before any producer wait. Unfinished
            // joins remain retained if a provider cannot yet observe the signal.
            self.shared.wire.close();
        }
        let mut wall_expiry = None;
        loop {
            let (finished, outstanding) = {
                let mut core = self.shared.core.lock().unwrap();
                let mut finished = Vec::with_capacity(65);
                if core.worker.as_ref().is_some_and(|worker| {
                    worker.join.as_ref().is_some_and(|join| join.is_finished())
                }) {
                    let mut worker = core.worker.take().unwrap();
                    finished.push((worker.join.take().unwrap(), "agent control worker"));
                }
                let retired: Vec<_> = core
                    .business
                    .iter()
                    .filter_map(|(id, slot)| {
                        slot.join
                            .as_ref()
                            .is_some_and(|join| join.is_finished())
                            .then_some(*id)
                    })
                    .collect();
                for id in retired {
                    let mut slot = core.business.remove(&id).unwrap();
                    finished.push((slot.join.take().unwrap(), "agent business worker"));
                }
                let outstanding = core.worker.is_some() || !core.business.is_empty();
                (finished, outstanding)
            };
            let mut error = None;
            for (join, invariant) in finished {
                if join.join().is_err() && error.is_none() {
                    error = Some(ServerError::Internal { invariant });
                }
            }
            if let Some(error) = error {
                return Err(error);
            }
            if !outstanding {
                return Ok(());
            }
            let now = self.shared.clock.monotonic();
            let expiry = match wall_expiry {
                Some(expiry) => expiry,
                None => {
                    // A fixed authority clock cannot extend a caller's close
                    // budget; wall time bounds only this ownership wait.
                    let expiry = Instant::now()
                        .checked_add(deadline.instant().saturating_duration_since(now))
                        .ok_or(ServerError::InvalidInput { field: "deadline" })?;
                    wall_expiry = Some(expiry);
                    expiry
                }
            };
            let wall_now = Instant::now();
            if deadline.expired(now) || wall_now >= expiry {
                return Err(ServerError::Timeout {
                    operation: Operation::Close,
                });
            }
            std::thread::sleep(
                Duration::from_millis(2)
                    .min(deadline.instant().saturating_duration_since(now))
                    .min(expiry.saturating_duration_since(wall_now)),
            );
        }
    }
}
