use std::collections::BTreeSet;

use domain::blocks::AIR;

use super::*;

const FLOW_REACTION_OFFSETS: [(i32, i32, i32); 5] =
    [(0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

fn pos_in_scope(scope: Option<&[ChunkKey]>, dimension: Dimension, pos: BlockPos) -> bool {
    scope.is_none_or(|keys| {
        keys.binary_search(&ChunkKey {
            dimension,
            pos: chunk_of(pos),
        })
        .is_ok()
    })
}

pub(super) fn settle_lava_reaction_at(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    pos: BlockPos,
    scope: Option<&[ChunkKey]>,
) -> Result<bool, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "fluid" };
    if !pos_in_scope(scope, dimension, pos) {
        return Ok(false);
    }
    let (obs, replacement) = {
        let view = ctx.read();
        let Some(obs) = view.observation(dimension, pos) else {
            return Ok(false);
        };
        if !world::is_lava(obs.block) {
            return Ok(false);
        }
        let below = checked_add_pos(pos, 0, -1, 0)
            .filter(|&p| pos_in_scope(scope, dimension, p))
            .and_then(|p| view.block(dimension, p))
            .unwrap_or(AIR);
        let mut flow_neighbors = [AIR; 5];
        for (slot, &(dx, dy, dz)) in flow_neighbors.iter_mut().zip(&FLOW_REACTION_OFFSETS) {
            *slot = checked_add_pos(pos, dx, dy, dz)
                .filter(|&p| pos_in_scope(scope, dimension, p))
                .and_then(|p| view.block(dimension, p))
                .unwrap_or(AIR);
        }
        let Some(replacement) = world::lava_reaction_block(obs.block, below, flow_neighbors) else {
            return Ok(false);
        };
        (obs, replacement)
    };
    let write = BlockWrite::try_new(obs, replacement).map_err(|_| REFUSAL)?;
    ctx.transaction()
        .try_system(SystemRule::Fluid, vec![write])
        .map_err(|_| REFUSAL)?;
    Ok(true)
}

pub(super) fn settle_reactions_around(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    pos: BlockPos,
    scope: Option<&[ChunkKey]>,
    reacted: &mut Vec<BlockPos>,
) -> Result<usize, ServerError> {
    let mut applied = 0usize;
    if settle_lava_reaction_at(ctx, dimension, pos, scope)? {
        applied += 1;
        reacted.push(pos);
    }
    for (dx, dy, dz) in SIX_NEIGHBORS {
        let Some(neighbor) = checked_add_pos(pos, dx, dy, dz) else {
            continue;
        };
        if settle_lava_reaction_at(ctx, dimension, neighbor, scope)? {
            applied += 1;
            reacted.push(neighbor);
        }
    }
    Ok(applied)
}

/// Resolves immediate lava/water and lava/soul-soil/blue-ice reactions around blocks changed in this tick.
pub fn settle_changed_reactions(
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
        if visited.insert((dim, observed.pos))
            && settle_lava_reaction_at(ctx, dim, observed.pos, scope)?
        {
            applied += 1;
        }
        for (dx, dy, dz) in SIX_NEIGHBORS {
            let Some(neighbor) = checked_add_pos(observed.pos, dx, dy, dz) else {
                continue;
            };
            if visited.insert((dim, neighbor))
                && settle_lava_reaction_at(ctx, dim, neighbor, scope)?
            {
                applied += 1;
            }
        }
    }
    Ok(applied)
}
