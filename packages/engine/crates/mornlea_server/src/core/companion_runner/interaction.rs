use super::*;

impl TaskRunner {
    /// One interaction-phase tick: mine holds and reads the settled
    /// progress, place checks reach and submits, then reads the block.
    pub(super) fn interact(
        &mut self,
        steps: &[PlanStep],
        step: &PlanStep,
        input: &RunnerTick,
    ) -> Vec<RunnerEffect> {
        let observation = &input.interaction;
        match *step {
            PlanStep::Mine { x, y, z } => {
                self.hold_mining(steps, BlockPos::new(x, y, z), observation)
            }
            PlanStep::Place { x, y, z, block } => {
                let target = BlockPos::new(x, y, z);
                let block = plan_block_id(block);
                // A target chunk that is not Ready is never judged.
                let Some(current) = observation.target_block else {
                    return Vec::new();
                };
                if current == block {
                    // The planned block is in place: normally this
                    // companion's placement settled on the previous tick.
                    // Another actor placing the same block also meets the
                    // step goal, so ownership is not distinguished.
                    return self.advance_step(steps);
                }
                if current != AIR_BLOCK {
                    // Occupied by something else: never overwrite.
                    return self.fail(TaskFailure::WorldChanged);
                }
                if !observation.holds_item {
                    return self.fail(TaskFailure::InventoryFull);
                }
                if !within_interaction_reach(
                    input.position,
                    observation.eye_height,
                    observation.reach,
                    target,
                ) {
                    // Placement settlement does not check distance, so this
                    // gate is the only one: wait for the body to settle and
                    // let the deadline bound the wait.
                    return Vec::new();
                }
                vec![RunnerEffect::Interact(CompanionAction::Place {
                    target,
                    block,
                })]
            }
            PlanStep::GoTo { .. } | PlanStep::Follow { .. } => Vec::new(),
        }
    }

    /// One mining tick: keep holding, and use the settled progress as the
    /// only completion and failure signal.
    ///
    /// - Progress regressing or its required ticks changing means another
    ///   actor replaced the target: the task fails as world changed and the
    ///   new block is never mined.
    /// - Saturated progress with the block still present means the
    ///   settlement refused for capacity; when the product cannot fit, the
    ///   task fails as inventory full with the block unchanged.
    /// - Progress gone with the target emptied completes the step only when
    ///   the last observation was one tick short of the requirement (the
    ///   settlement tick); otherwise another actor removed the block.
    fn hold_mining(
        &mut self,
        steps: &[PlanStep],
        target: BlockPos,
        observation: &InteractionObservation,
    ) -> Vec<RunnerEffect> {
        let Some(block) = observation.target_block else {
            // Never judge a half-loaded world; the hold is left as is.
            return Vec::new();
        };
        let progress = observation
            .mining
            .filter(|progress| progress.target == target);
        let Some(progress) = progress else {
            if block == AIR_BLOCK {
                if self.mine_required != 0
                    && self.mine_progress.saturating_add(1) >= self.mine_required
                {
                    return self.advance_step(steps);
                }
                return self.fail(TaskFailure::WorldChanged);
            }
            // The block is present and no progress accumulated yet: keep
            // holding; zero progress is the authority's out-of-reach signal.
            return self.hold(target);
        };
        if self.mine_required != 0
            && (progress.elapsed < self.mine_progress || progress.required != self.mine_required)
        {
            return self.fail(TaskFailure::WorldChanged);
        }
        if progress.elapsed == progress.required && observation.capacity_exceeded {
            return self.fail(TaskFailure::InventoryFull);
        }
        self.mine_progress = progress.elapsed;
        self.mine_required = progress.required;
        self.hold(target)
    }

    pub(super) fn hold(&mut self, target: BlockPos) -> Vec<RunnerEffect> {
        self.mining_held = true;
        vec![RunnerEffect::Interact(CompanionAction::MineHold { target })]
    }

    /// Releases a mining hold the task has moved past. The authority keeps
    /// a companion hold across ticks until a release, so a hold left on a
    /// finished step could resume mining unattended. A terminal effect
    /// needs no release action here: the finish path clears the hold and
    /// the progress with the task, and the running generation that could
    /// carry the action is already gone.
    pub(super) fn release_finished_mining(
        &mut self,
        steps: &[PlanStep],
        effects: &mut Vec<RunnerEffect>,
    ) {
        if !self.mining_held || self.finished {
            return;
        }
        let holding = self.interaction_ready
            && self.interact_step == Some(self.step_index)
            && matches!(steps.get(self.step_index), Some(PlanStep::Mine { .. }));
        if holding {
            return;
        }
        self.mining_held = false;
        effects.push(RunnerEffect::Interact(CompanionAction::MineRelease));
    }
}
