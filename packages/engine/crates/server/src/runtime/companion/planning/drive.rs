use super::*;

impl CompanionPlanLoop {
    /// Runs one tick-boundary pass. Authority (settled-read) failures propagate
    /// unchanged without failing or dropping individual companions.
    pub fn drive(
        &mut self,
        state: &mut AuthorityState,
        companions: &[CompanionId],
        pending_paths: &mut PendingCompanionPaths,
        ports: CompanionPlanningPorts<'_>,
    ) -> Result<CompanionPlanningReport, ServerError> {
        let mut report = CompanionPlanningReport {
            memory_commits_settled: self.poll_memory_commits(
                state,
                ports.agent,
                ports.client,
                ports.namespace,
                ports.lease,
            )?,
            ..Default::default()
        };

        self.host
            .drain_outcomes(ports.agent, ports.snapshots, ports.clock)?;
        for failure in self.host.take_failures() {
            let Some(tracked) = self.tracked.get(&failure.companion).copied() else {
                continue;
            };
            if tracked.attempt != failure.attempt {
                continue;
            }
            self.tracked.remove(&failure.companion);
            let reason = match failure.kind {
                PlanFailKind::InvalidPlan => TaskFailure::InvalidPlan,
                PlanFailKind::Unavailable => TaskFailure::PlannerUnavailable,
            };
            finish_failed(
                state,
                &mut report,
                failure.companion,
                tracked.generation,
                reason,
            )?;
        }

        let mut worlds = std::collections::BTreeMap::new();
        for companion in self.host.outcome_companions() {
            if let Ok(world) = state.companion_current_world(companion)? {
                worlds.insert(companion, world);
            }
        }
        let lease_fence = ports.lease.map(|(_, fence)| fence).unwrap_or(0);
        let install_report = self
            .host
            .install_each(state.next_tick(), lease_fence, &worlds);
        report.dialogue_lines = self.publish_dialogue_lines(state, &install_report.lines)?;
        let (reserved, submitted) = self.accept_memory_reservations(
            ports.agent,
            ports.client,
            ports.namespace,
            ports.lease,
            ports.mint_id,
            install_report.reservations.clone(),
        )?;
        report.memory_reserved = reserved;
        report.memory_commits_submitted = submitted;
        report.ignored_first_actions = install_report.envelopes.len();
        for installed in self.host.take_installed() {
            let Some(tracked) = self.tracked.get(&installed.companion).copied() else {
                continue;
            };
            if tracked.attempt != installed.attempt {
                continue;
            }
            self.tracked.remove(&installed.companion);
            if state.install_companion_chat_plan_with_timeout(
                installed.companion,
                tracked.generation,
                installed.plan,
                self.task_timeout,
            )? {
                report.installed.push(installed.companion);
            }
        }
        for rejection in &install_report.rejected {
            let Some(tracked) = self.tracked.get(&rejection.companion).copied() else {
                continue;
            };
            if tracked.attempt != rejection.attempt {
                continue;
            }
            self.tracked.remove(&rejection.companion);
            match rejection.reason {
                InstallReject::WorldChanged => finish_failed(
                    state,
                    &mut report,
                    rejection.companion,
                    tracked.generation,
                    TaskFailure::WorldChanged,
                )?,
                InstallReject::InvalidPlan => finish_failed(
                    state,
                    &mut report,
                    rejection.companion,
                    tracked.generation,
                    TaskFailure::InvalidPlan,
                )?,
                InstallReject::TaskFull => finish_failed(
                    state,
                    &mut report,
                    rejection.companion,
                    tracked.generation,
                    TaskFailure::PlannerUnavailable,
                )?,
                InstallReject::StaleIdentities => {
                    self.host
                        .clear_plan_gate(rejection.companion, rejection.attempt);
                    finish_failed(
                        state,
                        &mut report,
                        rejection.companion,
                        tracked.generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                }
            }
        }

        report.actions = drive_companion_runners(state, pending_paths)?;

        state.prepare_companion_chat()?;
        for &companion in companions {
            if self.tracked.contains_key(&companion) || self.host.plan_inflight(companion) {
                continue;
            }
            let Some(view) = state.companion_chat_queue(companion) else {
                continue;
            };
            let Some(current) = view.current else {
                continue;
            };
            if current.phase != CompanionChatPhase::Queued {
                continue;
            }
            let Some(taken) = state.take_companion_chat_planning(companion)? else {
                continue;
            };
            self.last_issuers.insert(companion, taken.issuer.clone());
            let generation = taken.generation;
            if self.host.dialogue_inflight(companion) {
                finish_failed(
                    state,
                    &mut report,
                    companion,
                    generation,
                    TaskFailure::PlannerUnavailable,
                )?;
                continue;
            }
            let snapshot = match state.companion_planning_snapshot(companion) {
                Ok(snapshot) => snapshot,
                Err(ServerError::InvalidInput { .. }) => {
                    finish_failed(
                        state,
                        &mut report,
                        companion,
                        generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let Some((lease_id, lease_fence)) = ports.lease else {
                finish_failed(
                    state,
                    &mut report,
                    companion,
                    generation,
                    TaskFailure::PlannerUnavailable,
                )?;
                continue;
            };
            let identities = (|| {
                let request = AgentRequestId::try_from_bytes((ports.mint_id)()?).map_err(|_| {
                    ServerError::InvalidInput {
                        field: "request_id",
                    }
                })?;
                let run = RunId::try_from_bytes((ports.mint_id)()?)
                    .map_err(|_| ServerError::InvalidInput { field: "run_id" })?;
                Ok::<_, ServerError>((request, run))
            })();
            let (request_id, run_id) = match identities {
                Ok(identities) => identities,
                Err(_) => {
                    finish_failed(
                        state,
                        &mut report,
                        companion,
                        generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                    continue;
                }
            };
            let dispatch = PlanDispatch {
                companion,
                generation,
                request_id,
                run_id,
                client: ports.client,
                namespace: ports.namespace,
                lease: lease_id,
                lease_fence,
                source_tick: snapshot.source_tick(),
                deadline_unix_ms: ports.clock.unix_ms().saturating_add(PLAN_DEADLINE_MS),
                snapshot,
            };
            match self
                .host
                .dispatch_plan(ports.agent, ports.snapshots, ports.clock, dispatch)
            {
                Ok(ticket) => {
                    self.tracked.insert(
                        companion,
                        TrackedDispatch {
                            generation,
                            attempt: ticket.attempt,
                        },
                    );
                    report.dispatched.push(companion);
                }
                Err(
                    ServerError::Capacity { .. }
                    | ServerError::InvalidInput { .. }
                    | ServerError::Agent { .. },
                ) => {
                    finish_failed(
                        state,
                        &mut report,
                        companion,
                        generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                }
                Err(error) => return Err(error),
            }
        }

        report.dialogues_dispatched = self.dispatch_idle_dialogues(state, companions, ports)?;
        Ok(report)
    }
}
