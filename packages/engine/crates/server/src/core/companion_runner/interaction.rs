use super::*;

impl TaskRunner {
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
                let Some(current) = observation.target_block else {
                    return Vec::new();
                };
                if current == block {
                    return self.advance_step(steps);
                }
                if current != AIR_BLOCK {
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

    fn hold_mining(
        &mut self,
        steps: &[PlanStep],
        target: BlockPos,
        observation: &InteractionObservation,
    ) -> Vec<RunnerEffect> {
        let Some(block) = observation.target_block else {
            return Vec::new();
        };
        let progress = observation
            .mining
            .filter(|progress| progress.target == target);
        let Some(progress) = progress else {
            if block == AIR_BLOCK {
                if observation.mining_completed {
                    return self.advance_step(steps);
                }
                return self.fail(TaskFailure::WorldChanged);
            }
            return self.hold(target);
        };
        if self.mine_block != 0
            && (progress.progress < self.mine_progress
                || progress.observed_block != self.mine_block)
        {
            return self.fail(TaskFailure::WorldChanged);
        }
        if progress.progress >= 1.0 && observation.capacity_exceeded {
            return self.fail(TaskFailure::InventoryFull);
        }
        self.mine_progress = progress.progress;
        self.mine_block = progress.observed_block;
        self.hold(target)
    }

    pub(super) fn hold(&mut self, target: BlockPos) -> Vec<RunnerEffect> {
        self.mining_held = true;
        vec![RunnerEffect::Interact(CompanionAction::MineHold { target })]
    }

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
