use super::*;

impl PlanHost {
    /// Installs queued outcomes at the tick boundary: checks the active
    /// slot, generation, attempt, fence, run, snapshot, and digest, then
    /// revalidates the plan against the current world before the task queue
    /// admits it and the runner emits the first action. Older queued attempts
    /// cannot clear newer slots; invalid identities release their own slot.
    pub fn install(&mut self, tick: u64, lease_fence: u64, world: &CurrentWorld) -> InstallReport {
        self.install_worlds(tick, lease_fence, &|_| Some(world))
    }

    /// Installs queued outcomes like [`Self::install`], but revalidates
    /// each plan against its own companion's current world. A companion
    /// with no world supplied is rejected as world changed: its plan is
    /// discarded and its gate released, exactly as if revalidation had
    /// found the world drifted.
    pub fn install_each(
        &mut self,
        tick: u64,
        lease_fence: u64,
        worlds: &std::collections::BTreeMap<CompanionId, CurrentWorld>,
    ) -> InstallReport {
        self.install_worlds(tick, lease_fence, &|companion| worlds.get(&companion))
    }

    fn install_worlds<'w>(
        &mut self,
        tick: u64,
        lease_fence: u64,
        world_for: &dyn Fn(CompanionId) -> Option<&'w CurrentWorld>,
    ) -> InstallReport {
        let mut report = InstallReport::default();
        let outcomes: Vec<QueuedOutcome> = self.outcomes.drain(..).collect();
        for outcome in outcomes {
            match outcome {
                QueuedOutcome::Plan {
                    companion,
                    attempt,
                    response,
                } => {
                    let request = InstallPlanRequest {
                        tick,
                        lease_fence,
                        world: world_for(companion),
                        companion,
                        attempt,
                        response: &response,
                    };
                    self.install_plan(&mut report, request);
                }
                QueuedOutcome::Dialogue {
                    companion,
                    attempt,
                    response,
                } => self.install_dialogue(&mut report, lease_fence, companion, attempt, &response),
            }
        }
        report
    }

    fn install_plan(&mut self, report: &mut InstallReport, request: InstallPlanRequest<'_>) {
        let InstallPlanRequest {
            tick,
            lease_fence,
            world,
            companion,
            attempt,
            response,
        } = request;
        let Some(slot) = self.plans.get(&companion) else {
            return;
        };
        if slot.attempt != attempt || response.leased.base.request_id != slot.request_id {
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: InstallReject::StaleIdentities,
            });
            return;
        }
        if slot.fence != lease_fence
            || response.leased.lease_id != slot.lease
            || response.run_id != slot.run_id
            || response.companion_id != slot.companion
            || response.generation != slot.generation
            || response.snapshot_id != slot.snapshot_id
            || response.snapshot_digest != slot.digest
        {
            self.plans.remove(&companion);
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: InstallReject::StaleIdentities,
            });
            return;
        }
        if let Err(failure) = validate_plan_against_snapshots(&slot.frozen, &response.plan, world) {
            self.plans.remove(&companion);
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: match failure {
                    PlanCheckFailure::InvalidPlan => InstallReject::InvalidPlan,
                    PlanCheckFailure::WorldChanged => InstallReject::WorldChanged,
                },
            });
            return;
        }
        if self.tasks.len() >= TASK_CAPACITY {
            self.plans.remove(&companion);
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: InstallReject::TaskFull,
            });
            return;
        }
        let Some(envelope) = first_action(slot, tick, &response.plan) else {
            self.plans.remove(&companion);
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: InstallReject::InvalidPlan,
            });
            return;
        };
        self.plans.remove(&companion);
        self.tasks.push_back(QueuedPlan {
            companion,
            attempt,
            plan: response.plan.clone(),
        });
        report.installed += 1;
        report.envelopes.push(envelope);
    }

    fn install_dialogue(
        &mut self,
        report: &mut InstallReport,
        lease_fence: u64,
        companion: CompanionId,
        attempt: u64,
        response: &DialogueResponse,
    ) {
        let Some(slot) = self.dialogues.get(&companion) else {
            return;
        };
        if slot.attempt != attempt || response.leased.base.request_id != slot.request_id {
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: InstallReject::StaleIdentities,
            });
            return;
        }
        if slot.fence != lease_fence
            || response.leased.lease_id != slot.lease
            || response.run_id != slot.run_id
            || response.companion_id != slot.companion
            || response.generation != slot.generation
            || response.memory_epoch != slot.memory_epoch
        {
            self.dialogues.remove(&companion);
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: InstallReject::StaleIdentities,
            });
            return;
        }
        if !valid_line(&response.line) {
            self.dialogues.remove(&companion);
            report.rejected.push(InstallRejection {
                companion,
                attempt,
                reason: InstallReject::InvalidPlan,
            });
            return;
        }
        if slot.terminal {
            let Some(proposal) = &response.memory_proposal else {
                self.dialogues.remove(&companion);
                report.rejected.push(InstallRejection {
                    companion,
                    attempt,
                    reason: InstallReject::InvalidPlan,
                });
                return;
            };
            let Ok(reservation) = CommitReservation::try_new(
                companion,
                response.memory_epoch,
                proposal.operation_id,
                proposal.base_revision,
                proposal.summary.clone(),
                response.line.clone(),
            ) else {
                self.dialogues.remove(&companion);
                report.rejected.push(InstallRejection {
                    companion,
                    attempt,
                    reason: InstallReject::InvalidPlan,
                });
                return;
            };
            self.dialogues.remove(&companion);
            report.reservations.push(reservation);
            return;
        }
        self.dialogues.remove(&companion);
        report.lines.push(DialogueLine {
            companion,
            line: response.line.clone(),
        });
    }
}

fn first_action(slot: &PlanSlot, tick: u64, plan: &AgentPlan) -> Option<CompanionActionEnvelope> {
    let first = plan.steps.first()?;
    let action = match first {
        PlanStep::Mine { x, y, z } => CompanionAction::MineHold {
            target: BlockPos::new(*x, *y, *z),
        },
        PlanStep::Place { x, y, z, block } => CompanionAction::Place {
            target: BlockPos::new(*x, *y, *z),
            block: plan_block_id(*block),
        },
        PlanStep::GoTo { x, y: _, z } => {
            let position = slot.frozen.companion.position.get();
            CompanionAction::Move {
                move_x: (*x as f32 - position[0]).signum() as i8,
                move_z: (*z as f32 - position[2]).signum() as i8,
                jump: false,
                yaw: 0.0,
            }
        }
        PlanStep::Follow { player_id } => {
            let target = slot
                .frozen
                .online_players
                .iter()
                .find(|player| player.player_id == *player_id)?;
            let goal = target.position.get();
            let position = slot.frozen.companion.position.get();
            CompanionAction::Move {
                move_x: (goal[0] - position[0]).signum() as i8,
                move_z: (goal[2] - position[2]).signum() as i8,
                jump: false,
                yaw: 0.0,
            }
        }
    };
    CompanionActionEnvelope::try_new(CompanionActionEnvelopeParts {
        companion_id: slot.companion,
        source_tick: tick,
        request_id: slot.request_id,
        run_id: slot.run_id,
        snapshot_id: slot.snapshot_id,
        generation: slot.generation,
        attempt: slot.attempt,
        snapshot_digest: slot.digest,
        action,
    })
    .ok()
}

struct InstallPlanRequest<'a> {
    tick: u64,
    lease_fence: u64,
    world: Option<&'a CurrentWorld>,
    companion: CompanionId,
    attempt: u64,
    response: &'a PlanResponse,
}
