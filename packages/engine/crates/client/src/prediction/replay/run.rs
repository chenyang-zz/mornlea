use super::super::*;

impl PredictionReplay {
    /// Rebuilds the attributed predicted state: the frozen kernel folds the
    /// remaining pending entries in sequence order starting from the latest
    /// confirmed base — never from the pre-correction prediction. With no
    /// pending entries nothing is attributable and the confirmed base is the
    /// whole projection.
    pub(super) fn replay(
        &mut self,
        environment: BorrowedEnvironment<'_>,
    ) -> Result<(), ClientError> {
        let Some(base) = self.confirmed.as_ref() else {
            return Ok(());
        };
        let mut state = base.state;
        self.swing = base.swing.filter(|s| s.applies(environment));
        for step in &self.pending {
            state = environment.step(state, &step.control)?.0;
            self.swing = Swing::advance(
                self.swing,
                &step.control,
                step.held,
                state.position,
                environment,
                base.revision,
            )?
            .filter(|swing| Some(swing.identity()) == step.mined);
        }
        self.predicted = (!self.pending.is_empty()).then_some(state);
        self.refresh_ray_targets(environment, None)?;
        Ok(())
    }

    /// Re-derives both recorded ray targets against the grid the current
    /// step or replay borrowed: the confirmed pose's look ray and the
    /// predicted pose's own look ray, each capped by the landed interaction
    /// reach, each hit stamped with the confirmed base's revision. No hit
    /// within the borrowed view records `None`; the walk stops at the first
    /// cell the grid does not cover or does not load, because nothing beyond
    /// that view's data may be claimed. The confirmed target is confirmed
    /// data; the predicted target is data only.
    pub(super) fn refresh_ray_targets(
        &mut self,
        environment: BorrowedEnvironment<'_>,
        revision: Option<ConfirmedRevision>,
    ) -> Result<(), ClientError> {
        let Some(base) = self.confirmed.as_ref() else {
            self.confirmed_target = None;
            self.predicted_target = None;
            return Ok(());
        };
        self.swing = self.swing.filter(|s| s.applies(environment));
        let revision = revision.unwrap_or(base.revision);
        self.confirmed_target = environment.target(base.state.position, base.look, revision)?;
        self.predicted_target = match (self.predicted, self.pending.last()) {
            (Some(state), Some(step)) => {
                environment.target(state.position, step.control.look(), revision)?
            }
            _ => None,
        };
        Ok(())
    }
}

/// Gates the sprint bit by the confirmed hunger and sneak precedence before
/// the control is stepped and journaled, mirroring the accepted predictor's
/// intake shaping: below the hunger floor no sprint boost is predicted, and
/// a sneaking step never sprints.
pub(in crate::prediction) fn effective_control(
    control: PlayerControl,
    hunger: u8,
) -> PlayerControl {
    let mut actions = control.actions();
    if hunger < HUNGER_SPRINT_FLOOR {
        actions.sprinting = false;
    }
    if actions.sneaking {
        actions.sprinting = false;
    }
    PlayerControl::new(PlayerControlParts {
        movement: control.movement(),
        look: control.look(),
        actions,
    })
}

pub(in crate::prediction) fn physics_controls(
    control: &PlayerControl,
    body_in_fluid: bool,
) -> PhysicsControls {
    let look = control.look();
    let yaw = f64::from(look.yaw());
    PhysicsControls {
        move_x: control.movement().move_x,
        move_z: control.movement().move_z,
        jump: control.movement().jump,
        yaw_sin: yaw.sin() as f32,
        yaw_cos: yaw.cos() as f32,
        body_in_fluid,
        sprinting: control.actions().sprinting,
        sneaking: control.actions().sneaking,
    }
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

pub(in crate::prediction) fn ray_target_grid(
    origin: [f32; 3],
    look: LookAngles,
    source_revision: ConfirmedRevision,
    grid: &CollisionGrid<'_>,
) -> Result<Option<RayTarget>, ClientError> {
    use std::ops::ControlFlow;
    let Some((start, end)) = ray_segment(
        origin,
        look_direction(look.yaw(), look.pitch()),
        FiniteRay::MAX_REACH,
    ) else {
        return Ok(None);
    };
    let grid_origin = grid.origin();
    let dims = grid.dimensions();
    let mut local_boxes = [RayBox::UNIT; 8];
    let outcome =
        engine::native::raycast::traverse_blocks(start, end, MAX_CLIENT_RAY_VISITS, |cell| {
            let relative = [
                i64::from(cell[0]) - i64::from(grid_origin[0]),
                i64::from(cell[1]) - i64::from(grid_origin[1]),
                i64::from(cell[2]) - i64::from(grid_origin[2]),
            ];
            if (0..3).any(|axis| relative[axis] < 0 || relative[axis] >= i64::from(dims[axis])) {
                return ControlFlow::Break(None);
            }
            let index = ((relative[1] as usize * dims[0] as usize) + relative[0] as usize)
                * dims[2] as usize
                + relative[2] as usize;
            let Some(observed) = grid.cells().get(index) else {
                return ControlFlow::Break(None);
            };
            if !observed.loaded() {
                return ControlFlow::Break(None);
            }
            let boxes = observed.boxes();
            if boxes.is_empty() {
                return ControlFlow::Continue(());
            }
            let count = boxes.len().min(local_boxes.len());
            for (dst, src) in local_boxes[..count].iter_mut().zip(boxes) {
                *dst = RayBox::new(src.minimum.map(f64::from), src.maximum.map(f64::from));
            }
            if engine::native::raycast::clip_boxes(&local_boxes[..count], start, end, cell)
                .is_some()
            {
                ControlFlow::Break(Some(cell))
            } else {
                ControlFlow::Continue(())
            }
        })
        .map_err(|_| ClientError::Internal)?;
    match outcome.flatten() {
        Some(cell) => {
            RayTarget::try_new(BlockPos::new(cell[0], cell[1], cell[2]), source_revision).map(Some)
        }
        None => Ok(None),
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
