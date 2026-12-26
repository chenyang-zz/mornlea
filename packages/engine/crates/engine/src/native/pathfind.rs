//! Native search surface for deterministic bounded pathfinding.

use crate::native::contracts::pathfind::{
    PathCell, PathError, PathGrid, PathResult, PathScratch, PathfindOp,
};

pub use crate::pathfind::{
    block_at, block_path_type, flat_index, is_passable, is_standing, node_path_type,
};

/// Runs the deterministic bounded search through caller scratch capacity.
///
/// A grid whose cell count exceeds scratch capacity fails with
/// `ScratchTooSmall` before any expansion.
/// Scratch keeps all working buffers across calls; only successful owned
/// result construction allocates after admission.
pub fn find_path(
    grid: &PathGrid,
    start: PathCell,
    goal: PathCell,
    scratch: &mut PathScratch,
) -> Result<PathResult, PathError> {
    crate::pathfind::find_path(grid, start, goal, scratch)
}

/// Zero-sized native provider for deterministic bounded pathfinding.
pub struct NativePathfind;

impl PathfindOp for NativePathfind {
    /// Searches the immutable grid snapshot for an owned waypoint path.
    ///
    /// Start standing and scratch capacity are validated before the trivial
    /// start-equals-goal result or bounded expansion. Failures publish no path.
    fn find(
        &self,
        grid: &PathGrid,
        start: PathCell,
        goal: PathCell,
        scratch: &mut PathScratch,
    ) -> Result<PathResult, PathError> {
        find_path(grid, start, goal, scratch)
    }
}
