use crate::collision::{
    Bounds, CollisionCells, CollisionInputData, EPSILON, GROUND_PROBE, PLAYER_HEIGHT, PLAYER_WIDTH,
    resolve_move_and_step,
};
use crate::native::contracts::KernelError;
use crate::native::contracts::collision::{CollisionOp, CollisionRequest, CollisionResult};
use std::cell::Cell;

pub struct NativeCollision;

impl CollisionOp for NativeCollision {
    fn resolve(&self, request: &CollisionRequest<'_>) -> Result<CollisionResult, KernelError> {
        resolve_collision(request)
    }
}

pub fn resolve_collision(request: &CollisionRequest<'_>) -> Result<CollisionResult, KernelError> {
    let pos = request.position;
    let disp = request.displacement;
    let step = request.step_height;

    if !step.is_finite() || !pos.into_iter().chain(disp).all(f32::is_finite) {
        return Err(KernelError::InvalidInput);
    }

    const HALF_WIDTH: f32 = PLAYER_WIDTH / 2.0;

    let min_x = pos[0].min(pos[0] + disp[0]) - HALF_WIDTH - EPSILON;
    let max_x = pos[0].max(pos[0] + disp[0]) + HALF_WIDTH + EPSILON;
    let min_y = pos[1] + 0.0_f32.min(disp[1]).min(step) - GROUND_PROBE - EPSILON;
    let max_y = pos[1] + 0.0_f32.max(disp[1]).max(step) + PLAYER_HEIGHT + EPSILON;
    let min_z = pos[2].min(pos[2] + disp[2]) - HALF_WIDTH - EPSILON;
    let max_z = pos[2].max(pos[2] + disp[2]) + HALF_WIDTH + EPSILON;

    // Standalone collision must cover the entire sweep, even a step the solver skips.
    let grid_wrapper = CheckedGrid::new(request.grid);
    if !grid_wrapper.scan_is_admitted([min_x, min_y, min_z], [max_x, max_y, max_z]) {
        return Err(KernelError::DisplacementOutOfBounds);
    }
    let input = CollisionInputData {
        cells: &grid_wrapper,
        position: pos,
        displacement: disp,
        began_grounded: request.began_grounded,
        step_height: step,
    };

    let result = resolve_move_and_step(&input);

    if grid_wrapper.failed() {
        return Err(KernelError::DisplacementOutOfBounds);
    }
    Ok(CollisionResult {
        position: result.position,
        clipped: result.clipped,
        on_ground: result.on_ground,
        used_step: result.used_step,
        hit_unknown: result.hit_unknown,
    })
}

/// Once a scan falls outside the supplied grid, the solver must publish no result.
pub(super) struct CheckedGrid<'a> {
    grid: crate::native::contracts::collision::CollisionGrid<'a>,
    failed: Cell<bool>,
}

impl CollisionCells for CheckedGrid<'_> {
    fn scan_is_admitted(&self, minimum: [f32; 3], maximum: [f32; 3]) -> bool {
        if self.failed.get() {
            return false;
        }
        let origin = self.grid.origin();
        let dimensions = self.grid.dimensions();
        let admitted = (0..3).all(|axis| {
            if !minimum[axis].is_finite()
                || !maximum[axis].is_finite()
                || minimum[axis] > maximum[axis]
            {
                return false;
            }
            // Widen before flooring/range checks; f32 casts to i32 saturate and
            // would otherwise let an out-of-world scan alias a boundary cell.
            let low = f64::from(minimum[axis]).floor();
            let high = f64::from(maximum[axis]).floor();
            if low < f64::from(i32::MIN) || high > f64::from(i32::MAX) {
                return false;
            }
            let grid_low = i64::from(origin[axis]);
            let grid_high = grid_low + i64::from(dimensions[axis]) - 1;
            low as i64 >= grid_low && high as i64 <= grid_high
        });
        if !admitted {
            self.failed.set(true);
        }
        admitted
    }

    fn loaded(&self, position: [i32; 3]) -> bool {
        self.cell(position).is_some_and(|cell| cell.loaded())
    }
    fn count(&self, position: [i32; 3]) -> usize {
        self.cell(position).map_or(0, |cell| cell.used() as usize)
    }
    fn bounds(&self, position: [i32; 3], index: usize) -> Bounds {
        let Some(aabb) = self.cell(position).and_then(|cell| cell.boxes().get(index)) else {
            self.failed.set(true);
            return Bounds::default();
        };
        Bounds {
            minimum: std::array::from_fn(|axis| aabb.minimum[axis] + position[axis] as f32),
            maximum: std::array::from_fn(|axis| aabb.maximum[axis] + position[axis] as f32),
        }
    }
}

impl<'a> CheckedGrid<'a> {
    pub(super) fn new(grid: crate::native::contracts::collision::CollisionGrid<'a>) -> Self {
        Self {
            grid,
            failed: Cell::new(false),
        }
    }

    pub(super) fn failed(&self) -> bool {
        self.failed.get()
    }

    fn cell(
        &self,
        position: [i32; 3],
    ) -> Option<&crate::native::contracts::collision::CollisionCell> {
        if self.failed.get() {
            return None;
        }
        let origin = self.grid.origin();
        let dims = self.grid.dimensions();
        let relative = std::array::from_fn::<_, 3, _>(|axis| {
            i64::from(position[axis]) - i64::from(origin[axis])
        });
        if (0..3).any(|axis| relative[axis] < 0 || relative[axis] >= i64::from(dims[axis])) {
            self.failed.set(true);
            return None;
        }
        let index = ((relative[1] as usize * dims[0] as usize) + relative[0] as usize)
            * dims[2] as usize
            + relative[2] as usize;
        let cell = self.grid.cells().get(index);
        if cell.is_none() {
            self.failed.set(true);
        }
        cell
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::CollisionCells;
    use crate::native::contracts::collision::{CollisionCell, CollisionGrid};

    #[test]
    fn scan_endpoints_and_defensive_reads_use_wide_arithmetic() {
        let cells = [CollisionCell::default(); 128];
        for origin_x in [i32::MIN, i32::MAX - 127] {
            let grid = CollisionGrid::try_new([origin_x, 0, 0], [128, 1, 1], &cells).unwrap();
            let wrapper = CheckedGrid::new(grid);
            let inside_scan = [origin_x as f32, 0.0, 0.0];
            assert!(wrapper.scan_is_admitted(inside_scan, inside_scan));
            assert!(wrapper.cell([origin_x + 1, 0, 0]).is_some());
            let outside = if origin_x == i32::MIN {
                i32::MAX
            } else {
                i32::MIN
            };
            let outside_scan = [outside as f32, 0.0, 0.0];
            assert!(!wrapper.scan_is_admitted(outside_scan, outside_scan));
            assert!(wrapper.failed.get());
            assert!(!wrapper.scan_is_admitted(inside_scan, inside_scan));
            assert!(wrapper.cell([outside, 0, 0]).is_none());

            let defensive = CheckedGrid::new(grid);
            assert!(defensive.cell([outside, 0, 0]).is_none());
            assert!(defensive.failed.get());
        }
    }
}
