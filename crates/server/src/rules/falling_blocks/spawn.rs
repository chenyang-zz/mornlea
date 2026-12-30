use domain::blocks::{
    AIR, BlockId, BlockState, DripstoneThickness, VerticalDirection, WATER_SOURCE, state_of,
};
use domain::items::ITEM_POINTED_DRIPSTONE;
use domain::{
    BlockPos, ChunkPos, Dimension, FallingBlockId, FiniteVec3, MAX_RESIDENT_FALLING_BLOCKS,
};
use storage::ItemStack;

use super::schedule::GravitySchedule;
use crate::core::contracts::{
    BlockTxn, BlockWrite, ChunkKey, DropBatch, DropSource, FallingBlockRecord, RuleEffect,
    ServerError, SystemRule,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::mobs::splitmix64;

const FALLING_ID_SALT: u64 = 0x4641_4c4c_494e_4742;
const DEFAULT_HURT_MAX: f32 = 40.0;
const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 320;

enum ScheduledAction {
    Gravity { carried: u16, hurt: Option<f32> },
    BreakStalagmite { replacement: u16 },
    FallStalactite,
}

enum SpawnOutcome {
    Spawned,
    Skipped,
    Deferred,
}

pub(super) fn chunk_key(dimension: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn derive_falling_id(
    view: &AuthorityReadView<'_>,
    tick: u64,
    dimension: Dimension,
    pos: BlockPos,
) -> FallingBlockId {
    let seed = view.environment().map_or(0, |env| env.seed as u64);
    let pos_mix =
        ((pos.x() as u32 as u64) << 40) ^ ((pos.y() as u32 as u64) << 20) ^ (pos.z() as u32 as u64);
    let base = seed
        ^ FALLING_ID_SALT
        ^ tick.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ u64::from(dimension.get()).rotate_left(48)
        ^ pos_mix;
    let mut salt = 0u64;
    loop {
        let raw = splitmix64(base ^ salt);
        if let Ok(id) = FallingBlockId::try_new(raw)
            && !view.falling_blocks().iter().any(|record| record.id == id)
        {
            return id;
        }
        salt = salt.wrapping_add(1);
    }
}

fn spawn_falling_entity(
    ctx: &mut TickContext<'_>,
    tick: u64,
    dimension: Dimension,
    pos: BlockPos,
    replacement: u16,
    carried_state: u16,
    hurt_per_distance: Option<f32>,
) -> Result<SpawnOutcome, ServerError> {
    let (write, record) = {
        let view = ctx.read();
        if view.falling_blocks().len() >= MAX_RESIDENT_FALLING_BLOCKS {
            return Ok(SpawnOutcome::Deferred);
        }
        let Some(obs) = view.observation(dimension, pos) else {
            return Ok(SpawnOutcome::Skipped);
        };
        let write = BlockWrite::try_new(obs, replacement).map_err(|_| ServerError::Internal {
            invariant: "falling block spawn write",
        })?;
        let id = derive_falling_id(&view, tick, dimension, pos);
        let position =
            FiniteVec3::try_new([pos.x() as f32 + 0.5, pos.y() as f32, pos.z() as f32 + 0.5])
                .map_err(|_| ServerError::Internal {
                    invariant: "falling block spawn position",
                })?;
        let velocity = FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
            invariant: "falling block spawn velocity",
        })?;
        let record = FallingBlockRecord {
            id,
            dimension,
            block_state: carried_state,
            position,
            velocity,
            age: 0,
            fall_distance: 0.0,
            hurt_per_distance,
            hurt_max: DEFAULT_HURT_MAX,
            drop_item: true,
            cancel_drop: false,
        };
        (write, record)
    };
    let txn = BlockTxn::system(SystemRule::FallingBlock, tick, vec![write]);
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Blocks(txn),
        RuleEffect::FallingBlock {
            before: None,
            after: Some(record),
        },
    ]))
    .map_err(|_| ServerError::Internal {
        invariant: "falling block spawn stage",
    })?;
    Ok(SpawnOutcome::Spawned)
}

fn break_stalagmite(
    ctx: &mut TickContext<'_>,
    tick: u64,
    dimension: Dimension,
    pos: BlockPos,
    replacement: u16,
) -> Result<SpawnOutcome, ServerError> {
    let (write, batch) = {
        let view = ctx.read();
        let Some(obs) = view.observation(dimension, pos) else {
            return Ok(SpawnOutcome::Skipped);
        };
        let write = BlockWrite::try_new(obs, replacement).map_err(|_| ServerError::Internal {
            invariant: "stalagmite break write",
        })?;
        let pickup_delay = view
            .environment()
            .map_or(10, |env| env.tunables.drop_pickup_delay_ticks());
        let origin = FiniteVec3::try_new([
            pos.x() as f32 + 0.5,
            pos.y() as f32 + 0.5,
            pos.z() as f32 + 0.5,
        ])
        .map_err(|_| ServerError::Internal {
            invariant: "stalagmite break origin",
        })?;
        let batch = DropBatch::try_new(
            DropSource::System {
                rule: SystemRule::FallingBlock,
                tick,
                target: pos,
            },
            dimension,
            origin,
            vec![ItemStack {
                item: ITEM_POINTED_DRIPSTONE,
                count: 1,
                durability: 0,
            }],
            pickup_delay,
        )
        .map_err(|_| ServerError::Internal {
            invariant: "stalagmite break drop batch",
        })?;
        if view.check_drop_batch(&batch).is_err() {
            return Ok(SpawnOutcome::Deferred);
        }
        (write, batch)
    };
    match ctx
        .transaction()
        .try_system_with_drops(SystemRule::FallingBlock, vec![write], batch)
    {
        Ok(_) => Ok(SpawnOutcome::Spawned),
        Err(_) => Ok(SpawnOutcome::Deferred),
    }
}

fn spawn_falling_stalactite(
    ctx: &mut TickContext<'_>,
    tick: u64,
    dimension: Dimension,
    top_pos: BlockPos,
) -> Result<(usize, Option<BlockPos>), ServerError> {
    let mut spawned = 0usize;
    let mut fall_y = top_pos.y();
    while fall_y >= WORLD_MIN_Y {
        let step = {
            let view = ctx.read();
            let fall_pos = BlockPos::new(top_pos.x(), fall_y, top_pos.z());
            let Some(block) = view.block(dimension, fall_pos) else {
                break;
            };
            let Some(state) = state_of(block) else {
                break;
            };
            if state.block() != BlockId::PointedDripstone
                || state.vertical_direction() != Some(VerticalDirection::Down)
            {
                break;
            }
            if view.falling_blocks().len() >= MAX_RESIDENT_FALLING_BLOCKS {
                return Ok((spawned, Some(fall_pos)));
            }
            let carried = state.with_waterlogged(false).unwrap_or(state).id();
            let replacement = if state.is_waterlogged() {
                WATER_SOURCE
            } else {
                AIR
            };
            let is_tip = matches!(
                state.dripstone_thickness(),
                Some(DripstoneThickness::Tip | DripstoneThickness::TipMerge)
            );
            let hurt = is_tip.then(|| (1 + top_pos.y() - fall_y).max(6) as f32);
            (fall_pos, replacement, carried, hurt, is_tip)
        };
        let (fall_pos, replacement, carried, hurt, is_tip) = step;
        match spawn_falling_entity(ctx, tick, dimension, fall_pos, replacement, carried, hurt)? {
            SpawnOutcome::Spawned => spawned += 1,
            SpawnOutcome::Deferred => return Ok((spawned, Some(fall_pos))),
            SpawnOutcome::Skipped => break,
        }
        if is_tip {
            break;
        }
        fall_y -= 1;
    }
    Ok((spawned, None))
}

pub(super) fn drain_due_schedule(
    ctx: &mut TickContext<'_>,
    tick: u64,
    schedule: &mut GravitySchedule,
) -> Result<(usize, usize), ServerError> {
    let due = schedule.pop_due(tick);
    let examined = due.len();
    let mut applied = 0usize;
    let mut deferred = Vec::new();
    for (dim, pos) in due {
        let action = {
            let view = ctx.read();
            if !view.ready_chunk(chunk_key(dim, pos)) {
                continue;
            }
            let Some(block) = view.block(dim, pos) else {
                continue;
            };
            if world::is_gravity_block(block) {
                let below_free = if pos.y() > WORLD_MIN_Y {
                    match view.block(dim, BlockPos::new(pos.x(), pos.y() - 1, pos.z())) {
                        Some(below) => world::is_free_for_falling(below),
                        None => false,
                    }
                } else {
                    pos.y() == WORLD_MIN_Y
                };
                if !below_free {
                    continue;
                }
                let carried = state_of(block)
                    .and_then(|s| s.with_waterlogged(false))
                    .map_or(block, BlockState::id);
                let hurt = world::falling_hurt_per_distance(carried);
                Some(ScheduledAction::Gravity { carried, hurt })
            } else if let Some(state) = state_of(block)
                && state.block() == BlockId::PointedDripstone
            {
                let dir = state.vertical_direction().expect("dripstone direction");
                let behind_y = match dir {
                    VerticalDirection::Up => pos.y() - 1,
                    VerticalDirection::Down => pos.y() + 1,
                };
                let behind = if (WORLD_MIN_Y..WORLD_MAX_Y).contains(&behind_y) {
                    view.block(dim, BlockPos::new(pos.x(), behind_y, pos.z()))
                        .unwrap_or(AIR)
                } else {
                    AIR
                };
                if world::pointed_dripstone_can_survive(dir, behind) {
                    continue;
                }
                match dir {
                    VerticalDirection::Up => {
                        let replacement = if state.is_waterlogged() {
                            WATER_SOURCE
                        } else {
                            AIR
                        };
                        Some(ScheduledAction::BreakStalagmite { replacement })
                    }
                    VerticalDirection::Down => Some(ScheduledAction::FallStalactite),
                }
            } else {
                None
            }
        };

        match action {
            Some(ScheduledAction::Gravity { carried, hurt }) => {
                match spawn_falling_entity(ctx, tick, dim, pos, AIR, carried, hurt)? {
                    SpawnOutcome::Spawned => applied += 1,
                    SpawnOutcome::Deferred => deferred.push((dim, pos)),
                    SpawnOutcome::Skipped => {}
                }
            }
            Some(ScheduledAction::BreakStalagmite { replacement }) => {
                match break_stalagmite(ctx, tick, dim, pos, replacement)? {
                    SpawnOutcome::Spawned => applied += 1,
                    SpawnOutcome::Deferred => deferred.push((dim, pos)),
                    SpawnOutcome::Skipped => {}
                }
            }
            Some(ScheduledAction::FallStalactite) => {
                let (spawned, remainder) = spawn_falling_stalactite(ctx, tick, dim, pos)?;
                applied += spawned;
                if let Some(rem_pos) = remainder {
                    deferred.push((dim, rem_pos));
                }
            }
            None => {}
        }
    }
    let retry_tick = tick.saturating_add(1);
    for (dim, pos) in deferred {
        schedule.enqueue(dim, pos, retry_tick);
    }
    Ok((examined, applied))
}
