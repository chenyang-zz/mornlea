use std::collections::BTreeSet;

use domain::{BlockPos, ChunkPos, Dimension};
use world::SupportFace;

use crate::core::contracts::{BlockWrite, ChunkKey, ServerError, SystemRule};
use crate::core::state::{AuthorityReadView, TickContext};

fn checked_offset(pos: BlockPos, dx: i32, dy: i32, dz: i32) -> Option<BlockPos> {
    let x = pos.x().checked_add(dx)?;
    let y = pos.y().checked_add(dy)?;
    let z = pos.z().checked_add(dz)?;
    (-64..320).contains(&y).then(|| BlockPos::new(x, y, z))
}

fn pos_in_scope(scope: Option<&[ChunkKey]>, dimension: Dimension, pos: BlockPos) -> bool {
    scope.is_none_or(|keys| {
        keys.binary_search(&ChunkKey {
            dimension,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        })
        .is_ok()
    })
}

/// Checks whether concrete powder at `pos` touches a solidifying water face.
///
/// Mirrors Horizon `ConcretePowderBlock.touchesLiquid`: checks the five upper
/// and horizontal neighbors unconditionally, and the cell directly below only
/// when `pos` itself currently holds water.
pub fn concrete_touches_water(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> bool {
    let here_is_water = view.block(dimension, pos).is_some_and(world::is_water);
    for dir in SupportFace::ALL {
        if dir == SupportFace::Down && !here_is_water {
            continue;
        }
        let (dx, dy, dz) = dir.offset();
        let Some(neighbor) = checked_offset(pos, dx, dy, dz) else {
            continue;
        };
        if view
            .block(dimension, neighbor)
            .is_some_and(|block| world::is_water_solidifier(block, dir.opposite()))
        {
            return true;
        }
    }
    false
}

fn settle_concrete_at(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    pos: BlockPos,
    scope: Option<&[ChunkKey]>,
) -> Result<bool, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput {
        field: "falling_block",
    };
    if !pos_in_scope(scope, dimension, pos) {
        return Ok(false);
    }
    let (obs, solid) = {
        let view = ctx.read();
        let Some(obs) = view.observation(dimension, pos) else {
            return Ok(false);
        };
        let Some(solid) = world::concrete_solid_block(obs.block) else {
            return Ok(false);
        };
        if !concrete_touches_water(&view, dimension, pos) {
            return Ok(false);
        }
        (obs, solid)
    };
    let write = BlockWrite::try_new(obs, solid).map_err(|_| REFUSAL)?;
    ctx.transaction()
        .try_system(SystemRule::FallingBlock, vec![write])
        .map_err(|_| REFUSAL)?;
    Ok(true)
}

/// Solidifies any concrete powder cells changed or adjacent to a changed cell
/// during the current tick when they now touch water.
pub fn settle_changed_concrete_reactions(
    ctx: &mut TickContext<'_>,
    scope: Option<&[ChunkKey]>,
) -> Result<usize, ServerError> {
    let changed = ctx.changed_blocks();
    if changed.is_empty() {
        return Ok(0);
    }
    let mut visited = BTreeSet::new();
    let mut applied = 0usize;
    for observed in changed {
        let dim = observed.key.dimension;
        if visited.insert((dim, observed.pos)) && settle_concrete_at(ctx, dim, observed.pos, scope)?
        {
            applied += 1;
        }
        for dir in SupportFace::ALL {
            let (dx, dy, dz) = dir.offset();
            let Some(neighbor) = checked_offset(observed.pos, dx, dy, dz) else {
                continue;
            };
            if visited.insert((dim, neighbor)) && settle_concrete_at(ctx, dim, neighbor, scope)? {
                applied += 1;
            }
        }
    }
    Ok(applied)
}
