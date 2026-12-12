use super::*;

/// One path search the runtime must run: the tick-boundary grid built
/// from settled state, with the standing start and goal cells. The grid
/// is immutable after issue, so a later world change cannot leak into
/// the search.
#[derive(Debug)]
pub struct CompanionPathRequest {
    /// Companion the search belongs to.
    pub companion: CompanionId,
    /// Task generation the search belongs to; stale results are dropped.
    pub generation: u64,
    /// Standing cell the search starts from.
    pub start: BlockPos,
    /// Standing cell the search must reach.
    pub goal: BlockPos,
    /// Frozen tick-boundary path grid.
    pub grid: PathGrid,
}

/// One path outcome handed back to the authority at a tick boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionPathOutcome {
    /// Companion the outcome belongs to.
    pub companion: CompanionId,
    /// Task generation the outcome belongs to.
    pub generation: u64,
    /// The search result.
    pub outcome: PathOutcome,
}

/// Effects of one authority runner pass: movement actions to submit for
/// this tick and path searches for the runtime to run.
#[derive(Debug, Default)]
pub struct CompanionRunnerOutput {
    /// At most one movement action per companion.
    pub actions: Vec<(CompanionId, CompanionAction)>,
    /// At most one outstanding search per companion.
    pub path_requests: Vec<CompanionPathRequest>,
}

/// Builds the tick-boundary path grid for one companion from settled
/// state: the 33x9x33 window around the standing cell, every covered
/// chunk Ready. A window whose chunks are not all Ready returns `None`;
/// the caller defers the search to a later tick without recording a
/// failure, matching the Go grid construction.
pub fn build_path_grid(
    view: &super::super::state::AuthorityReadView<'_>,
    dimension: domain::Dimension,
    center: BlockPos,
) -> Option<PathGrid> {
    use engine::native::contracts::pathfind::{PathBlockTable, PathCell, PathRevision};

    const HORIZONTAL_RADIUS: i32 = 16;
    const VERTICAL_RADIUS: i32 = 4;
    const WORLD_MIN_Y: i32 = -64;
    const WORLD_MAX_Y: i32 = 320;

    // The window is always the fixed 33x9x33 around the centre, as in
    // Go: heights are never clamped, and cells outside the world
    // vertical range read as air in the fill below.
    let origin = PathCell {
        x: center.x().checked_sub(HORIZONTAL_RADIUS)?,
        y: center.y().checked_sub(VERTICAL_RADIUS)?,
        z: center.z().checked_sub(HORIZONTAL_RADIUS)?,
    };
    let size = [
        (2 * HORIZONTAL_RADIUS + 1) as u32,
        (2 * VERTICAL_RADIUS + 1) as u32,
        (2 * HORIZONTAL_RADIUS + 1) as u32,
    ];
    let chunk_origin = [origin.x >> 4, origin.z >> 4];
    let chunk_end = [
        (center.x().checked_add(HORIZONTAL_RADIUS)?) >> 4,
        (center.z().checked_add(HORIZONTAL_RADIUS)?) >> 4,
    ];
    let mut revisions = Vec::with_capacity(9);
    for cz in chunk_origin[1]..=chunk_end[1] {
        for cx in chunk_origin[0]..=chunk_end[0] {
            let key = super::super::contracts::ChunkKey {
                dimension,
                pos: domain::ChunkPos::new(cx, cz),
            };
            revisions.push(PathRevision {
                chunk: [cx, cz],
                revision: view.ready_chunk_revision(key)?,
            });
        }
    }
    // Passable ids mirror the Go companion path block table: air, crops,
    // snow layers, the door upper half, torches, short grass and saplings
    // pass; everything else blocks.
    let mut passable: Vec<u16> = vec![0, 84, 89];
    passable.extend(37..=44u16);
    passable.extend(46..=53u16);
    passable.extend(54..=61u16);
    passable.push(70);
    passable.extend(71..=75u16);
    passable.extend(85..=88u16);
    let table = PathBlockTable::from_passable_ids(&passable).ok()?;
    let cells = size[0] as usize * size[1] as usize * size[2] as usize;
    let mut blocks = vec![u16::MAX; cells];
    for lx in 0..size[0] as i32 {
        for lz in 0..size[2] as i32 {
            for ly in 0..size[1] as i32 {
                let pos = BlockPos::new(origin.x + lx, origin.y + ly, origin.z + lz);
                if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&pos.y()) {
                    // Out-of-world heights read as air, as the Go chunk
                    // read normalises them.
                    blocks[(lx as usize * size[2] as usize + lz as usize) * size[1] as usize
                        + ly as usize] = 0;
                } else if let Some(observed) = view.observation(dimension, pos) {
                    let index = (lx as usize * size[2] as usize + lz as usize) * size[1] as usize
                        + ly as usize;
                    blocks[index] = observed.block;
                }
            }
        }
    }
    PathGrid::try_new(origin, size, blocks.into_boxed_slice(), table, revisions).ok()
}
