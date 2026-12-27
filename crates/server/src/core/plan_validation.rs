//! The single snapshot validation entry for an arriving companion plan.

use domain::{BlockPos, ChunkPos};

use super::contracts::{AgentPlan, CurrentWorld, PlanStep, PlanningSnapshot};
use super::mutation::plan_mineable_block;

/// Why an arriving plan failed snapshot validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanCheckFailure {
    /// A frozen-snapshot (decode-time) rule refused the plan.
    InvalidPlan,
    /// The current world no longer supports the plan.
    WorldChanged,
}

/// Validates a plan against its frozen snapshot first, then against the current world.
/// A missing current world yields `WorldChanged` only after the frozen check passes.
pub fn validate_plan_against_snapshots(
    frozen: &PlanningSnapshot,
    plan: &AgentPlan,
    current: Option<&CurrentWorld>,
) -> Result<(), PlanCheckFailure> {
    validate_against_frozen(frozen, plan)?;
    let current = current.ok_or(PlanCheckFailure::WorldChanged)?;
    validate_against_current(frozen, plan, current)
}

fn target_chunk(target: BlockPos) -> ChunkPos {
    ChunkPos::new(target.x() >> 4, target.z() >> 4)
}

fn terrain_lookup(
    origin: BlockPos,
    ready_columns: &[u8],
    blocks: &[u16],
    target: BlockPos,
) -> Option<u16> {
    let dx = target.x().checked_sub(origin.x())?;
    let dy = target.y().checked_sub(origin.y())?;
    let dz = target.z().checked_sub(origin.z())?;
    if !(0..33).contains(&dx) || !(0..17).contains(&dy) || !(0..33).contains(&dz) {
        return None;
    }
    let column = (dx * 33 + dz) as usize;
    if ready_columns.get(column / 8)? & (1 << (column % 8)) == 0 {
        return None;
    }
    blocks.get(((dx * 17 + dy) * 33 + dz) as usize).copied()
}

fn validate_against_frozen(
    frozen: &PlanningSnapshot,
    plan: &AgentPlan,
) -> Result<(), PlanCheckFailure> {
    for step in &plan.steps {
        match step {
            PlanStep::GoTo { .. } => {}
            PlanStep::Follow { player_id } => {
                if !frozen
                    .online_players
                    .iter()
                    .any(|player| player.player_id == *player_id)
                {
                    return Err(PlanCheckFailure::InvalidPlan);
                }
            }
            PlanStep::Mine { x, y, z } => {
                let block = terrain_lookup(
                    frozen.terrain.origin,
                    &frozen.terrain.ready_columns,
                    &frozen.terrain.blocks,
                    BlockPos::new(*x, *y, *z),
                )
                .ok_or(PlanCheckFailure::InvalidPlan)?;
                if !plan_mineable_block(block) {
                    return Err(PlanCheckFailure::InvalidPlan);
                }
            }
            PlanStep::Place { block, .. } => {
                let item = block.item_id();
                if !frozen
                    .companion
                    .inventory
                    .iter()
                    .any(|held| held.item == item && held.count >= 1)
                {
                    return Err(PlanCheckFailure::InvalidPlan);
                }
            }
        }
    }
    Ok(())
}

fn validate_against_current(
    frozen_snapshot: &PlanningSnapshot,
    plan: &AgentPlan,
    world: &CurrentWorld,
) -> Result<(), PlanCheckFailure> {
    let terrain = &frozen_snapshot.terrain;
    for step in &plan.steps {
        match step {
            PlanStep::GoTo { .. } => {}
            PlanStep::Mine { x, y, z } => {
                let target = BlockPos::new(*x, *y, *z);
                let frozen = terrain_lookup(
                    terrain.origin,
                    &terrain.ready_columns,
                    &terrain.blocks,
                    target,
                )
                .ok_or(PlanCheckFailure::WorldChanged)?;
                let current = world
                    .blocks
                    .get(&target)
                    .copied()
                    .ok_or(PlanCheckFailure::WorldChanged)?;
                if frozen != current || !plan_mineable_block(current) {
                    return Err(PlanCheckFailure::WorldChanged);
                }
                check_revision(frozen_snapshot, world, target)?;
            }
            PlanStep::Place { x, y, z, block } => {
                let target = BlockPos::new(*x, *y, *z);
                let frozen = terrain_lookup(
                    terrain.origin,
                    &terrain.ready_columns,
                    &terrain.blocks,
                    target,
                )
                .ok_or(PlanCheckFailure::WorldChanged)?;
                let current = world
                    .blocks
                    .get(&target)
                    .copied()
                    .ok_or(PlanCheckFailure::WorldChanged)?;
                if frozen != current {
                    return Err(PlanCheckFailure::WorldChanged);
                }
                let item = block.item_id();
                if !world
                    .inventory
                    .iter()
                    .any(|held| held.item == item && held.count >= 1)
                {
                    return Err(PlanCheckFailure::WorldChanged);
                }
                check_revision(frozen_snapshot, world, target)?;
            }
            PlanStep::Follow { player_id } => {
                let frozen = frozen_snapshot
                    .online_players
                    .iter()
                    .find(|player| player.player_id == *player_id)
                    .map(|player| player.position.get())
                    .ok_or(PlanCheckFailure::WorldChanged)?;
                let current = world
                    .online_players
                    .get(player_id)
                    .copied()
                    .ok_or(PlanCheckFailure::WorldChanged)?;
                if frozen != current {
                    return Err(PlanCheckFailure::WorldChanged);
                }
            }
        }
    }
    Ok(())
}

fn check_revision(
    frozen_snapshot: &PlanningSnapshot,
    world: &CurrentWorld,
    target: BlockPos,
) -> Result<(), PlanCheckFailure> {
    let chunk = target_chunk(target);
    let frozen = frozen_snapshot
        .chunk_revisions
        .iter()
        .find(|revision| revision.pos == chunk)
        .map(|revision| revision.revision)
        .ok_or(PlanCheckFailure::WorldChanged)?;
    let current = world
        .chunk_revisions
        .get(&chunk)
        .copied()
        .ok_or(PlanCheckFailure::WorldChanged)?;
    if frozen != current {
        return Err(PlanCheckFailure::WorldChanged);
    }
    Ok(())
}
