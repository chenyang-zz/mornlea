use super::super::*;

impl PredictionReplay {
    pub(super) fn compute_replay(
        base: &ConfirmedBase,
        pending: &[PendingStep],
        environment: BorrowedEnvironment<'_>,
    ) -> Result<ReplayOutcome, ClientError> {
        let mut state = base.state;
        let mut locomotion = base.locomotion;
        let mut fall_distance = base.fall_distance;
        let mut mining = base.mining_base.reconcile_world(environment);
        for step in pending {
            let (stepped, next_locomotion, next_fall_distance) = environment.step(
                StepInput {
                    state,
                    locomotion,
                    fall_distance,
                    hunger: base.hunger,
                    bow_drawing: step.bow_drawing && base.health > 0,
                },
                &step.control,
            )?;
            state = stepped.state;
            locomotion = next_locomotion;
            fall_distance = next_fall_distance;
            mining = mining
                .advance(
                    AdvanceInput {
                        active: step.mining_active && base.health > 0,
                        look: step.control.look(),
                        tool_slot: step.tool_slot,
                        held: step.held,
                        position: state.position,
                        pose: locomotion.pose,
                        on_ground: state.on_ground,
                        revision: base.revision,
                    },
                    environment,
                )?
                .retain_if_matching(step.mined);
        }
        let has_pending = !pending.is_empty();
        let predicted = has_pending.then_some(state);
        let predicted_locomotion = has_pending.then_some(locomotion);
        let predicted_fall_distance = has_pending.then_some(fall_distance);
        let confirmed_target = environment.target(base.state.position, base.look, base.revision)?;
        let predicted_target = match (predicted, pending.last()) {
            (Some(pstate), Some(step)) => {
                environment.target(pstate.position, step.control.look(), base.revision)?
            }
            _ => None,
        };
        Ok(ReplayOutcome {
            predicted,
            predicted_locomotion,
            predicted_fall_distance,
            mining,
            confirmed_target,
            predicted_target,
        })
    }

    pub(super) fn compute_targets(
        base: &ConfirmedBase,
        predicted: Option<PhysicsState>,
        last_step: Option<&PendingStep>,
        mining: PredictedMining,
        environment: BorrowedEnvironment<'_>,
        revision: Option<ConfirmedRevision>,
    ) -> Result<(PredictedMining, Option<RayTarget>, Option<RayTarget>), ClientError> {
        let next_mining = mining.reconcile_world(environment);
        let rev = revision.unwrap_or(base.revision);
        let confirmed_target = environment.target(base.state.position, base.look, rev)?;
        let predicted_target = match (predicted, last_step) {
            (Some(state), Some(step)) => {
                environment.target(state.position, step.control.look(), rev)?
            }
            _ => None,
        };
        Ok((next_mining, confirmed_target, predicted_target))
    }
}

pub(super) struct ReplayOutcome {
    pub(super) predicted: Option<PhysicsState>,
    pub(super) predicted_locomotion: Option<LocomotionState>,
    pub(super) predicted_fall_distance: Option<f32>,
    pub(super) mining: PredictedMining,
    pub(super) confirmed_target: Option<RayTarget>,
    pub(super) predicted_target: Option<RayTarget>,
}

const MAX_CLIENT_RAY_VISITS: usize = 256;

struct WorldRayWorld<'a> {
    cursor: crate::WorldBlockCursor<'a>,
}

impl RayWorld for WorldRayWorld<'_> {
    type Error = ();
    type Block = u16;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        self.cursor
            .block_at(BlockPos::new(cell[0], cell[1], cell[2]))
            .ok_or(())
    }

    fn block_shape(
        &mut self,
        block: Self::Block,
        cell: [i32; 3],
        mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(::world::block_ray_shape(block, mode, || {
            self.cursor
                .block_at(BlockPos::new(cell[0], cell[1].saturating_sub(1), cell[2]))
        }))
    }

    fn fluid_shape(
        &mut self,
        _block: Self::Block,
        _cell: [i32; 3],
        _mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(RayShape::Empty)
    }
}

pub(in crate::prediction) fn ray_target_world(
    origin: [f32; 3],
    look: LookAngles,
    source_revision: ConfirmedRevision,
    cursor: crate::WorldBlockCursor<'_>,
) -> Result<Option<RayTarget>, ClientError> {
    let Some((start, end)) = ray_segment(
        origin,
        look_direction(look.yaw(), look.pitch()),
        FiniteRay::MAX_REACH,
    ) else {
        return Ok(None);
    };
    let mut ray_world = WorldRayWorld { cursor };
    match clip_world(
        &mut ray_world,
        start,
        end,
        RayBlockMode::Outline,
        RayFluidMode::None,
        MAX_CLIENT_RAY_VISITS,
    ) {
        Ok(Some(hit)) => RayTarget::try_new(
            BlockPos::new(hit.hit.cell[0], hit.hit.cell[1], hit.hit.cell[2]),
            source_revision,
        )
        .map(Some),
        Ok(None) | Err(RayError::World(())) => Ok(None),
        Err(RayError::Traversal(_)) => Err(ClientError::Internal),
    }
}
