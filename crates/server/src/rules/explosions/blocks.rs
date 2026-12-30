use domain::blocks::{
    AIR, BedPart, BlockId, BlockState, CARROT_MATURE, DoorHalf, POTATO_MATURE, PlantHalf,
    WATER_SOURCE, WHEAT_MATURE, block_id, state_of,
};
use domain::items::{
    ITEM_FLINT, ITEM_GRAVEL, ITEM_MELON_SLICE, ITEM_NONE, ITEM_POISONOUS_POTATO, ITEM_WHEAT_SEEDS,
};
use domain::mining::{block_mining_spec, is_door, is_furnace, is_storage_container};
use domain::{BlockPos, ContainerKind, Dimension, FiniteVec3};
use storage::{ItemStack, item_stack_limit};
use world::{BlockInteraction, SupportFace, SupportType};

use super::ExplosionSpec;
use super::rays::explosion_seed;
use super::tnt::prime_tnt;
use crate::core::contracts::{
    BlockObservation, BlockTxn, BlockWrite, CapturedContainer, ContainerSlots, DropBatch,
    DropSource, EnvironmentState, MutationProducer, RuleEffect, ServerError, SystemRule,
};
use crate::core::mutation::{BlockDrop, block_drop, ore_or_single_drop_count};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::harvest;
use crate::rules::mobs::{roll_f32, splitmix64};

const SHUFFLE_SALT: u64 = 0x4558_504c_5348_5546;
const DECAY_SALT: u64 = 0x4558_504c_4445_4341;
const FIRE_SALT: u64 = 0x4558_504c_4649_5245;
const MERGE_STACK_CAP: u8 = 16;

fn output_stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

fn block_center(pos: BlockPos) -> Option<FiniteVec3> {
    FiniteVec3::try_new([
        pos.x() as f32 + 0.5,
        pos.y() as f32 + 0.5,
        pos.z() as f32 + 0.5,
    ])
    .ok()
}

fn partner_block_pos(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    obs: BlockObservation,
) -> Option<BlockObservation> {
    let state = state_of(obs.block)?;
    let pos = obs.pos;
    let partner_pos = if state.block().is_bed() {
        let facing = state.facing()?;
        let (dx, dz) = facing.offset();
        let is_head = state.bed_part() == Some(BedPart::Head);
        BlockPos::new(
            pos.x().checked_add(if is_head { -dx } else { dx })?,
            pos.y(),
            pos.z().checked_add(if is_head { -dz } else { dz })?,
        )
    } else if is_door(obs.block) {
        let upper = state.door_half() == Some(DoorHalf::Upper);
        BlockPos::new(
            pos.x(),
            pos.y().checked_add(if upper { -1 } else { 1 })?,
            pos.z(),
        )
    } else if state.block().is_double_plant() {
        let upper = state.plant_half() == Some(PlantHalf::Upper);
        BlockPos::new(
            pos.x(),
            pos.y().checked_add(if upper { -1 } else { 1 })?,
            pos.z(),
        )
    } else {
        return None;
    };
    let partner = view.observation(dimension, partner_pos)?;
    let p_state = state_of(partner.block)?;
    let matches_pair = if state.block().is_bed() {
        p_state.block().is_bed()
    } else if is_door(obs.block) {
        p_state.block() == BlockId::Door
    } else {
        p_state.block() == state.block()
    };
    matches_pair.then_some(partner)
}

fn replacement_for_exploded(block: u16) -> u16 {
    if state_of(block).is_some_and(BlockState::is_waterlogged) {
        WATER_SOURCE
    } else {
        AIR
    }
}

fn roll_block_loot(
    block: u16,
    seed: i64,
    tick: u64,
    dimension: u32,
    pos: BlockPos,
) -> Vec<ItemStack> {
    let spec = block_mining_spec(block);
    let mut stacks = Vec::new();
    match block_drop(block) {
        BlockDrop::ShortGrassSeeds | BlockDrop::FernOrSeeds => {
            if harvest::short_grass(seed, dimension, pos) {
                stacks.push(output_stack(ITEM_WHEAT_SEEDS, 1));
            }
        }
        BlockDrop::Leaves(species) => {
            stacks.extend(harvest::leaf_drops(species, seed, dimension, pos));
        }
        BlockDrop::MelonSlices if spec.drops_without_silk_touch => {
            let count = harvest::melon_slices(seed, tick, dimension, pos);
            stacks.push(output_stack(ITEM_MELON_SLICE, count));
        }
        BlockDrop::GravelOrFlint if spec.drops_without_silk_touch => {
            let item = if harvest::gravel_flint(seed, tick, dimension, pos) {
                ITEM_FLINT
            } else {
                ITEM_GRAVEL
            };
            stacks.push(output_stack(item, 1));
        }
        BlockDrop::Standard(item) if spec.drops_without_silk_touch => match block {
            WHEAT_MATURE => {
                let (wheat, seeds) = harvest::wheat(seed, tick, dimension, pos);
                stacks.push(output_stack(item, wheat));
                stacks.push(output_stack(ITEM_WHEAT_SEEDS, seeds));
            }
            POTATO_MATURE => {
                stacks.push(output_stack(
                    item,
                    harvest::potato(seed, tick, dimension, pos),
                ));
                if harvest::poison_potato(seed, tick, dimension, pos) {
                    stacks.push(output_stack(ITEM_POISONOUS_POTATO, 1));
                }
            }
            CARROT_MATURE => {
                stacks.push(output_stack(
                    item,
                    harvest::carrot(seed, tick, dimension, pos),
                ));
            }
            other => {
                let count = ore_or_single_drop_count(other, seed, tick, dimension, pos);
                stacks.push(output_stack(item, count));
            }
        },
        BlockDrop::Standard(_)
        | BlockDrop::GravelOrFlint
        | BlockDrop::MelonSlices
        | BlockDrop::None => {}
    }
    stacks
}

fn add_or_append_stack(
    merged: &mut Vec<(BlockPos, ItemStack)>,
    pos: BlockPos,
    mut stack: ItemStack,
) {
    if stack.item == ITEM_NONE || stack.count == 0 {
        return;
    }
    let cap = item_stack_limit(stack.item)
        .unwrap_or(64)
        .min(MERGE_STACK_CAP);
    for (_, existing) in merged.iter_mut() {
        if existing.item == stack.item
            && existing.durability == stack.durability
            && existing.count < cap
        {
            let transfer = stack.count.min(cap - existing.count);
            existing.count += transfer;
            stack.count -= transfer;
            if stack.count == 0 {
                return;
            }
        }
    }
    while stack.count > 0 {
        let take = stack.count.min(cap);
        merged.push((
            pos,
            ItemStack {
                item: stack.item,
                count: take,
                durability: stack.durability,
            },
        ));
        stack.count -= take;
    }
}

fn spawn_drop_stack(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    tick: u64,
    pos: BlockPos,
    stack: ItemStack,
    pickup_delay: u8,
) {
    if stack.item == ITEM_NONE || stack.count == 0 {
        return;
    }
    let Some(origin) = block_center(pos) else {
        return;
    };
    let Ok(batch) = DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Explosion,
            tick,
            target: pos,
        },
        dimension,
        origin,
        vec![stack],
        pickup_delay,
    ) else {
        return;
    };
    let _ = ctx.stage(RuleEffect::Drops(batch));
}

fn place_explosion_fires(
    ctx: &mut TickContext<'_>,
    spec: &ExplosionSpec,
    env: &EnvironmentState,
    positions: &[BlockPos],
) -> usize {
    let height = spec.dimension.facts().height();
    let tick = ctx.read().tick();
    let fire_seed = explosion_seed(env, tick, spec.dimension, spec.center, FIRE_SALT);
    let mut fires_placed = 0usize;

    for (idx, &pos) in positions.iter().enumerate() {
        let roll = splitmix64(fire_seed ^ (idx as u64));
        if !roll.is_multiple_of(3) || pos.y() <= height.min_y() {
            continue;
        }
        let candidate = {
            let view = ctx.read();
            let Some(obs) = view.observation(spec.dimension, pos) else {
                continue;
            };
            if obs.block != AIR {
                continue;
            }
            let below_pos = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
            let Some(below) = view.block(spec.dimension, below_pos) else {
                continue;
            };
            if !world::is_face_sturdy(below, SupportFace::Up, SupportType::Full) {
                continue;
            }
            let mut neighbors = [AIR; 6];
            for (slot, face) in neighbors.iter_mut().zip(SupportFace::ALL) {
                let (dx, dy, dz) = face.offset();
                if let (Some(nx), Some(ny), Some(nz)) = (
                    pos.x().checked_add(dx),
                    pos.y().checked_add(dy),
                    pos.z().checked_add(dz),
                ) && height.contains(ny)
                {
                    *slot = view
                        .block(spec.dimension, BlockPos::new(nx, ny, nz))
                        .unwrap_or(AIR);
                }
            }
            let Some(fire_block) = world::resolve_fire_block(below, neighbors) else {
                continue;
            };
            let Ok(write) = BlockWrite::try_new(obs, fire_block) else {
                continue;
            };
            write
        };
        if ctx
            .transaction()
            .try_system(SystemRule::Explosion, vec![candidate])
            .is_ok()
        {
            fires_placed += 1;
        }
    }
    fires_placed
}

pub(super) fn interact_with_blocks(
    ctx: &mut TickContext<'_>,
    spec: &ExplosionSpec,
    env: &EnvironmentState,
    positions: &mut [BlockPos],
) -> Result<(usize, usize, usize), ServerError> {
    let tick = ctx.read().tick();
    let mut blocks_broken = 0usize;
    let mut tnt_primed = 0usize;

    if spec.interaction != BlockInteraction::Keep {
        let mut rng = explosion_seed(env, tick, spec.dimension, spec.center, SHUFFLE_SALT);
        for i in (1..positions.len()).rev() {
            rng = splitmix64(rng);
            let j = (rng as usize) % (i + 1);
            positions.swap(i, j);
        }

        let decay_seed = explosion_seed(env, tick, spec.dimension, spec.center, DECAY_SALT);
        let dim_u32 = u32::from(spec.dimension.get());
        let pickup_delay = env.tunables.drop_pickup_delay_ticks();
        let mut merged_drops: Vec<(BlockPos, ItemStack)> = Vec::new();

        for (pos_idx, &pos) in positions.iter().enumerate() {
            let Some(obs) = ctx.read().observation(spec.dimension, pos) else {
                continue;
            };
            if obs.block == AIR {
                continue;
            }
            if block_id(obs.block) == Some(BlockId::Tnt) {
                let Ok(write) = BlockWrite::try_new(obs, AIR) else {
                    continue;
                };
                if ctx
                    .transaction()
                    .try_system(SystemRule::Explosion, vec![write])
                    .is_ok()
                {
                    blocks_broken += 1;
                    if prime_tnt(ctx, spec.dimension, pos, true, spec.source.indirect_owner())?
                        .is_some()
                    {
                        tnt_primed += 1;
                    }
                }
                continue;
            }

            let txn = {
                let view = ctx.read();
                let mut writes = Vec::with_capacity(2);
                let Ok(primary_write) =
                    BlockWrite::try_new(obs, replacement_for_exploded(obs.block))
                else {
                    continue;
                };
                writes.push(primary_write);
                if let Some(partner) = partner_block_pos(&view, spec.dimension, obs)
                    && let Ok(partner_write) =
                        BlockWrite::try_new(partner, replacement_for_exploded(partner.block))
                {
                    writes.push(partner_write);
                }

                let mut containers = Vec::new();
                let mut spilled = Vec::new();
                if is_storage_container(obs.block) || is_furnace(obs.block) {
                    let kind = if is_furnace(obs.block) {
                        ContainerKind::Furnace
                    } else {
                        ContainerKind::Chest
                    };
                    if let Some(record) = view.container_at(spec.dimension, pos, kind) {
                        let slots = match &record.slots {
                            ContainerSlots::Chest(slots) => slots.as_slice(),
                            ContainerSlots::Furnace { slots, .. } => slots.as_slice(),
                        };
                        spilled.extend(
                            slots
                                .iter()
                                .copied()
                                .filter(|stack| stack.item != ITEM_NONE && stack.count > 0),
                        );
                        containers.push(CapturedContainer {
                            key: obs.key,
                            record,
                        });
                    }
                }

                let drops = if spilled.is_empty() {
                    None
                } else {
                    let Some(origin) = block_center(pos) else {
                        continue;
                    };
                    let Ok(batch) = DropBatch::try_new(
                        DropSource::System {
                            rule: SystemRule::Explosion,
                            tick,
                            target: pos,
                        },
                        spec.dimension,
                        origin,
                        spilled,
                        pickup_delay,
                    ) else {
                        continue;
                    };
                    Some(batch)
                };

                BlockTxn {
                    producer: MutationProducer::System(SystemRule::Explosion),
                    tick,
                    read_basis: None,
                    writes,
                    inventory: None,
                    containers,
                    drops,
                    mining: None,
                }
            };

            if ctx.stage(RuleEffect::Blocks(txn)).is_err() {
                continue;
            }
            blocks_broken += 1;
            let loot = roll_block_loot(obs.block, env.seed, tick, dim_u32, pos);
            for (stack_idx, stack) in loot.into_iter().enumerate() {
                let survives = match spec.interaction {
                    BlockInteraction::Destroy => true,
                    BlockInteraction::DestroyWithDecay => {
                        if spec.radius <= 1.0 {
                            true
                        } else {
                            let h = splitmix64(
                                decay_seed ^ ((pos_idx as u64) << 16) ^ (stack_idx as u64),
                            );
                            roll_f32(h) <= 1.0 / spec.radius
                        }
                    }
                    BlockInteraction::Keep => false,
                };
                if survives {
                    add_or_append_stack(&mut merged_drops, pos, stack);
                }
            }
        }

        for (pos, stack) in merged_drops {
            spawn_drop_stack(ctx, spec.dimension, tick, pos, stack, pickup_delay);
        }
    }

    let fires_placed = if spec.fire {
        place_explosion_fires(ctx, spec, env, positions)
    } else {
        0
    };

    Ok((blocks_broken, tnt_primed, fires_placed))
}
