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
                } => self.install_plan(
                    &mut report,
                    tick,
                    lease_fence,
                    world_for(companion),
                    companion,
                    attempt,
                    &response,
                ),
                QueuedOutcome::Dialogue {
                    companion,
                    attempt,
                    response,
                } => self.install_dialogue(&mut report, lease_fence, companion, attempt, &response),
            }
        }
        report
    }

    /// Installs one plan outcome against its slot and the current world.
    #[allow(clippy::too_many_arguments)]
    fn install_plan(
        &mut self,
        report: &mut InstallReport,
        tick: u64,
        lease_fence: u64,
        world: Option<&CurrentWorld>,
        companion: CompanionId,
        attempt: u64,
        response: &PlanResponse,
    ) {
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
        // One core entry decides: frozen-snapshot (decode-time) rules first,
        // then the current world; the host only maps the outcome.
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

    /// Installs one dialogue outcome against its slot.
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

/// Emits the first-step action for a validated plan: mine holds, places,
/// and clamped single-step moves toward go-to and follow targets. This is
/// the task runner's emission site; the envelopes it builds are what the
/// companion action provider admits.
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
    CompanionActionEnvelope::try_new(
        slot.companion,
        tick,
        slot.request_id,
        slot.run_id,
        slot.snapshot_id,
        slot.generation,
        slot.attempt,
        slot.digest,
        action,
    )
    .ok()
}
