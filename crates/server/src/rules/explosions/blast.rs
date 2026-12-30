use super::blocks::interact_with_blocks;
use super::entities::hurt_entities;
use super::rays::calculate_exploded_positions;
use super::{ExplosionOutcome, ExplosionSpec};
use crate::core::contracts::ServerError;
use crate::core::state::TickContext;

/// Executes an authoritative server explosion matching Horizon `ServerExplosion.explode`:
/// ray-marches blast positions, applies entity exposure/damage/knockback and existing drop
/// destruction first, then breaks blocks, spills containers, spawns decayed merged drops,
/// chain-primes TNT, and optionally places fire.
pub fn explode(
    ctx: &mut TickContext<'_>,
    spec: ExplosionSpec,
) -> Result<ExplosionOutcome, ServerError> {
    let env = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "explosion environment snapshot",
        })?;
    let mut positions =
        calculate_exploded_positions(&ctx.read(), &env, spec.dimension, spec.center, spec.radius);
    let damaged_players = hurt_entities(ctx, &spec, &env)?;
    let (blocks_broken, tnt_primed, fires_placed) =
        interact_with_blocks(ctx, &spec, &env, &mut positions)?;
    Ok(ExplosionOutcome {
        blocks_broken,
        tnt_primed,
        fires_placed,
        damaged_players,
    })
}
