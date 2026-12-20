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

const AIR: u16 = 0;
const WHEAT_FIRST: u16 = 37;
const WHEAT_LAST: u16 = 44;
const POTATO_FIRST: u16 = 46;
const POTATO_LAST: u16 = 53;
const CARROT_FIRST: u16 = 54;
const CARROT_LAST: u16 = 61;
const DOOR_UPPER: u16 = 70;
const TORCH_FIRST: u16 = 71;
const TORCH_LAST: u16 = 75;
const SHORT_GRASS: u16 = 84;
const SNOW_FIRST: u16 = 85;
const SNOW_LAST: u16 = 88;
const SAPLING: u16 = 89;

static PATH_PASSABLE_WORDS: [u64; 1024] =
    engine::native::contracts::pathfind::PathBlockTable::pack_passable_ranges(&[
        (AIR, AIR),
        (WHEAT_FIRST, WHEAT_LAST),
        (POTATO_FIRST, POTATO_LAST),
        (CARROT_FIRST, CARROT_LAST),
        (DOOR_UPPER, DOOR_UPPER),
        (TORCH_FIRST, TORCH_LAST),
        (SHORT_GRASS, SHORT_GRASS),
        (SNOW_FIRST, SNOW_LAST),
        (SAPLING, SAPLING),
    ]);

pub(crate) fn path_passable_table() -> engine::native::contracts::pathfind::PathBlockTable {
    engine::native::contracts::pathfind::PathBlockTable::from_static(&PATH_PASSABLE_WORDS)
}

/// Builds the tick-boundary path grid for one companion from settled
/// state: the 33x9x33 window around the standing cell, every covered
/// chunk Ready. A window whose chunks are not all Ready returns `None`;
/// the caller defers the search to a later tick without recording a
/// failure.
pub fn build_path_grid(
    view: &super::super::state::AuthorityReadView<'_>,
    dimension: domain::Dimension,
    center: BlockPos,
) -> Option<PathGrid> {
    use engine::native::contracts::pathfind::{PathCell, PathRevision};

    const HORIZONTAL_RADIUS: i32 = 16;
    const VERTICAL_RADIUS: i32 = 4;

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
    let cells = size[0] as usize * size[1] as usize * size[2] as usize;
    let mut blocks = vec![u16::MAX; cells];
    view.fill_block_box_y_fast(
        dimension,
        [origin.x, origin.y, origin.z],
        size,
        Some(0),
        &mut blocks,
    );
    PathGrid::try_new(
        origin,
        size,
        blocks.into_boxed_slice(),
        path_passable_table(),
        revisions,
    )
    .ok()
}
