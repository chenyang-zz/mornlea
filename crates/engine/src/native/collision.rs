use crate::collision::{
    box_collides_world as scan_box_collides, resolve_box_move_world as sweep_box_move_world,
    resolve_move_world, resolve_move_world_with_height,
};
use crate::native::contracts::KernelError;
use crate::native::contracts::collision::{
    COLLISION_EPSILON, CellBoxes, CollisionBox, CollisionError, CollisionGrid, CollisionOp,
    CollisionRequest, CollisionResult, CollisionWorld, PLAYER_HEIGHT, PLAYER_WIDTH,
};

pub struct NativeCollision;

impl CollisionOp for NativeCollision {
    fn resolve(&self, request: &CollisionRequest<'_>) -> Result<CollisionResult, KernelError> {
        resolve_collision(request)
    }
}

pub fn box_collides_world<W: CollisionWorld>(
    world: &mut W,
    bounds: CollisionBox,
) -> Result<bool, CollisionError<W::Error>> {
    scan_box_collides(world, bounds)
}

pub fn resolve_collision_world<W: CollisionWorld>(
    world: &mut W,
    position: [f32; 3],
    displacement: [f32; 3],
    began_grounded: bool,
    step_height: f32,
) -> Result<CollisionResult, CollisionError<W::Error>> {
    let result = resolve_move_world(world, position, displacement, began_grounded, step_height)?;
    Ok(CollisionResult {
        position: result.position,
        clipped: result.clipped,
        on_ground: result.on_ground,
        used_step: result.used_step,
        hit_unknown: result.hit_unknown,
    })
}

pub fn resolve_collision_world_with_height<W: CollisionWorld>(
    world: &mut W,
    position: [f32; 3],
    displacement: [f32; 3],
    began_grounded: bool,
    step_height: f32,
    height: f64,
) -> Result<CollisionResult, CollisionError<W::Error>> {
    let result = resolve_move_world_with_height(
        world,
        position,
        displacement,
        began_grounded,
        step_height,
        height,
    )?;
    Ok(CollisionResult {
        position: result.position,
        clipped: result.clipped,
        on_ground: result.on_ground,
        used_step: result.used_step,
        hit_unknown: result.hit_unknown,
    })
}

pub fn resolve_box_move_world<W: CollisionWorld>(
    world: &mut W,
    position: [f32; 3],
    displacement: [f32; 3],
    width: f64,
    height: f64,
) -> Result<CollisionResult, CollisionError<W::Error>> {
    sweep_box_move_world(world, position, displacement, width, height)
}

pub fn resolve_collision(request: &CollisionRequest<'_>) -> Result<CollisionResult, KernelError> {
    let pos = request.position;
    let disp = request.displacement;
    let step = request.step_height;

    if !step.is_finite() || !pos.into_iter().chain(disp).all(f32::is_finite) {
        return Err(KernelError::InvalidInput);
    }

    let half_width = PLAYER_WIDTH / 2.0;
    let pos_f64 = pos.map(f64::from);
    let disp_f64 = disp.map(f64::from);
    let step_f64 = f64::from(step);
    let min_x = pos_f64[0].min(pos_f64[0] + disp_f64[0]) - half_width - COLLISION_EPSILON;
    let max_x = pos_f64[0].max(pos_f64[0] + disp_f64[0]) + half_width + COLLISION_EPSILON;
    let min_y = pos_f64[1] + 0.0_f64.min(disp_f64[1]).min(step_f64) - COLLISION_EPSILON;
    let max_y =
        pos_f64[1] + 0.0_f64.max(disp_f64[1]).max(step_f64) + PLAYER_HEIGHT + COLLISION_EPSILON;
    let min_z = pos_f64[2].min(pos_f64[2] + disp_f64[2]) - half_width - COLLISION_EPSILON;
    let max_z = pos_f64[2].max(pos_f64[2] + disp_f64[2]) + half_width + COLLISION_EPSILON;

    let mut grid_world = CollisionGridWorld::new(request.grid);
    if !grid_world.admits_bounds([min_x, min_y, min_z], [max_x, max_y, max_z]) {
        return Err(KernelError::DisplacementOutOfBounds);
    }

    resolve_collision_world(&mut grid_world, pos, disp, request.began_grounded, step).map_err(
        |err| match err {
            CollisionError::InvalidInput => KernelError::InvalidInput,
            CollisionError::World(()) => KernelError::DisplacementOutOfBounds,
        },
    )
}

pub(super) struct CollisionGridWorld<'a> {
    grid: CollisionGrid<'a>,
}

impl<'a> CollisionGridWorld<'a> {
    pub(super) fn new(grid: CollisionGrid<'a>) -> Self {
        Self { grid }
    }

    fn admits_bounds(&self, minimum: [f64; 3], maximum: [f64; 3]) -> bool {
        let origin = self.grid.origin();
        let dimensions = self.grid.dimensions();
        (0..3).all(|axis| {
            if !minimum[axis].is_finite()
                || !maximum[axis].is_finite()
                || minimum[axis] > maximum[axis]
            {
                return false;
            }
            let low = minimum[axis].floor();
            let high = maximum[axis].floor();
            if low < f64::from(i32::MIN) || high > f64::from(i32::MAX) {
                return false;
            }
            let grid_low = i64::from(origin[axis]);
            let grid_high = grid_low + i64::from(dimensions[axis]) - 1;
            low as i64 >= grid_low && high as i64 <= grid_high
        })
    }
}

impl CollisionWorld for CollisionGridWorld<'_> {
    type Error = ();

    fn cell(&mut self, position: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        let origin = self.grid.origin();
        let dims = self.grid.dimensions();
        let relative = std::array::from_fn::<_, 3, _>(|axis| {
            i64::from(position[axis]) - i64::from(origin[axis])
        });
        if (0..3).any(|axis| relative[axis] < 0 || relative[axis] >= i64::from(dims[axis])) {
            return Err(());
        }
        let index = ((relative[1] as usize * dims[0] as usize) + relative[0] as usize)
            * dims[2] as usize
            + relative[2] as usize;
        let cell = self.grid.cells().get(index).ok_or(())?;
        if !cell.loaded() {
            Ok(CellBoxes::Unloaded)
        } else if cell.used() == 0 {
            Ok(CellBoxes::Empty)
        } else {
            Ok(CellBoxes::Slice(cell.boxes()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::contracts::collision::{CollisionCell, CollisionGrid};

    #[test]
    fn grid_world_bounds_and_reads_use_wide_arithmetic() {
        let cells = [CollisionCell::default(); 128];
        for origin_x in [i32::MIN, i32::MAX - 127] {
            let grid = CollisionGrid::try_new([origin_x, 0, 0], [128, 1, 1], &cells).unwrap();
            let mut world = CollisionGridWorld::new(grid);
            let inside = [f64::from(origin_x), 0.0, 0.0];
            assert!(world.admits_bounds(inside, inside));
            assert!(matches!(
                world.cell([origin_x + 1, 0, 0]),
                Ok(CellBoxes::Unloaded)
            ));
            let outside = if origin_x == i32::MIN {
                i32::MAX
            } else {
                i32::MIN
            };
            let outside_pt = [f64::from(outside), 0.0, 0.0];
            assert!(!world.admits_bounds(outside_pt, outside_pt));
            assert_eq!(world.cell([outside, 0, 0]), Err(()));
        }
    }
}
