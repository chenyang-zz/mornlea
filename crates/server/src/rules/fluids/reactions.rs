use std::collections::BTreeSet;

use domain::blocks::AIR;

use super::*;

const FLOW_REACTION_OFFSETS: [(i32, i32, i32); 5] =
    [(0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

pub(super) fn settle_lava_reaction_at(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> Result<bool, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "fluid" };
    let (obs, replacement) = {
        let view = ctx.read();
        let Some(obs) = view.observation(dimension, pos) else {
            return Ok(false);
        };
        if !world::is_lava(obs.block) {
            return Ok(false);
        }
        let below = checked_add_pos(pos, 0, -1, 0)
            .and_then(|p| view.block(dimension, p))
            .unwrap_or(AIR);
        let mut flow_neighbors = [AIR; 5];
        for (slot, &(dx, dy, dz)) in flow_neighbors.iter_mut().zip(&FLOW_REACTION_OFFSETS) {
            *slot = checked_add_pos(pos, dx, dy, dz)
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

pub(super) fn settle_reactions_around<F>(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    pos: BlockPos,
    mut allow: F,
    reacted: &mut Vec<BlockPos>,
) -> Result<usize, ServerError>
where
    F: FnMut(BlockPos) -> bool,
{
    let mut applied = 0usize;
    if allow(pos) && settle_lava_reaction_at(ctx, dimension, pos)? {
        applied += 1;
        reacted.push(pos);
    }
    for (dx, dy, dz) in SIX_NEIGHBORS {
        let Some(neighbor) = checked_add_pos(pos, dx, dy, dz) else {
            continue;
        };
        if allow(neighbor) && settle_lava_reaction_at(ctx, dimension, neighbor)? {
            applied += 1;
            reacted.push(neighbor);
        }
    }
    Ok(applied)
}

/// Resolves immediate lava/water and lava/soul-soil/blue-ice reactions around blocks changed in this tick.
pub fn settle_changed_reactions(ctx: &mut TickContext<'_>) -> Result<usize, ServerError> {
    let changed = ctx.changed_blocks();
    if changed.is_empty() {
        return Ok(0);
    }
    let mut visited = BTreeSet::new();
    let mut applied = 0usize;
    for observed in changed {
        let dim = observed.key.dimension;
        if visited.insert((dim, observed.pos)) && settle_lava_reaction_at(ctx, dim, observed.pos)? {
            applied += 1;
        }
        for (dx, dy, dz) in SIX_NEIGHBORS {
            let Some(neighbor) = checked_add_pos(observed.pos, dx, dy, dz) else {
                continue;
            };
            if visited.insert((dim, neighbor)) && settle_lava_reaction_at(ctx, dim, neighbor)? {
                applied += 1;
            }
        }
    }
    Ok(applied)
}
