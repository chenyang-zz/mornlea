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

/// Walks the accepted engine raycast kernel (`NativeRaycast`, the landed
/// `RaycastOp` implementation whose DDA the authority's own target walks
/// drive) along one pose's look ray against the step-borrowed grid, and
/// records the first target cell it reaches.
///
/// The walk mirrors the accepted target-walk shape: a checked cursor over
/// the normalized look direction, batch-by-batch kernel batches, every
/// traversed cell classified against the only world data the step borrowed —
/// a covered, loaded cell carrying at least one collision box is a target
/// cell, a covered, loaded empty cell passes over, and the first cell the
/// grid does not cover — outside its extent or not loaded — ends the walk
/// with no hit, because nothing beyond the borrowed view may be claimed. The
/// reach is the landed authority interaction
/// distance, so the recorded hit is a hit of exactly the ray the projection
/// publishes. The bounded DDA crosses at most `3 x reach + 2` cells inside
/// one 64-record kernel batch, so the walk is one bounded kernel call.
pub(in crate::prediction) fn ray_target(
    origin: [f32; 3],
    look: LookAngles,
    source_revision: ConfirmedRevision,
    classify: impl Fn([i32; 3]) -> CellView,
) -> Result<Option<RayTarget>, ClientError> {
    let direction = look_direction(look.yaw(), look.pitch());
    let Some(direction) = normalized_direction(direction) else {
        // No normalizable direction means no ray to walk; recording no hit
        // invents nothing.
        return Ok(None);
    };
    let mut cursor = RayCursor::try_new(Ray {
        origin,
        direction,
        maximum: FiniteRay::MAX_REACH,
    })
    .map_err(|_| ClientError::Internal)?;
    loop {
        let batch = NativeRaycast
            .next_batch(&mut cursor)
            .map_err(|_| ClientError::Internal)?;
        for record in batch.records() {
            match classify(record.cell) {
                CellView::Uncovered => return Ok(None),
                CellView::Passes => {}
                CellView::Target => {
                    return RayTarget::try_new(
                        BlockPos::new(record.cell[0], record.cell[1], record.cell[2]),
                        source_revision,
                    )
                    .map(Some);
                }
            }
        }
        if batch.is_done() {
            return Ok(None);
        }
    }
}

/// The classification of one traversed cell against the borrowed grid.
pub(in crate::prediction) enum CellView {
    /// Inside the grid's cover, loaded, and carrying at least one collision
    /// box: a target cell.
    Target,
    /// Inside the cover, loaded, and empty of boxes: the walk passes over
    /// it.
    Passes,
    /// Outside the grid's cover or unloaded: nothing may be claimed past it.
    Uncovered,
}

/// Classifies one world cell against the borrowed collision grid, mirroring
/// the native physics wrapper's cell order (y-major, then x, then z) with the
/// same widened relative arithmetic, so the ray walk and the physics solver
/// read one grid. An unloaded in-cover cell is a knowledge boundary, not an
/// empty one: the collision core treats it as unknown and the accepted
/// target walk terminates at the first unobserved cell, so the ray walk ends
/// there too instead of claiming a solid cell beyond data the view does not
/// carry.
pub(in crate::prediction) fn grid_target_cell(
    grid: &CollisionGrid<'_>,
    cell: [i32; 3],
) -> CellView {
    let origin = grid.origin();
    let dims = grid.dimensions();
    let relative = [
        i64::from(cell[0]) - i64::from(origin[0]),
        i64::from(cell[1]) - i64::from(origin[1]),
        i64::from(cell[2]) - i64::from(origin[2]),
    ];
    if (0..3).any(|axis| relative[axis] < 0 || relative[axis] >= i64::from(dims[axis])) {
        return CellView::Uncovered;
    }
    let index = ((relative[1] as usize * dims[0] as usize) + relative[0] as usize)
        * dims[2] as usize
        + relative[2] as usize;
    let Some(observed) = grid.cells().get(index) else {
        return CellView::Uncovered;
    };
    if !observed.loaded() {
        return CellView::Uncovered;
    }
    if observed.used() > 0 {
        CellView::Target
    } else {
        CellView::Passes
    }
}
