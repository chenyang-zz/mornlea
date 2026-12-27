use super::*;

/// Immutable tick-boundary path search request for the runtime.
#[derive(Debug)]
pub struct CompanionPathRequest {
    pub companion: CompanionId,
    pub generation: u64,
    pub start: BlockPos,
    pub goal: BlockPos,
    pub grid: PathGrid,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionPathOutcome {
    pub companion: CompanionId,
    pub generation: u64,
    pub outcome: PathOutcome,
}

#[derive(Debug, Default)]
pub struct CompanionRunnerOutput {
    pub actions: Vec<(CompanionId, CompanionAction)>,
    pub path_requests: Vec<CompanionPathRequest>,
}

/// Builds the 33x9x33 tick-boundary path grid around `center`; returns `None` if any covered chunk is not Ready.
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
        world_path_table(),
        revisions,
    )
    .ok()
}
