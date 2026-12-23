use super::*;
use crate::rules::mobs::{HostileKind, splitmix64};

/// One whole player slot at one ring candidate (`placeDeathDrops`). Only a
/// successful cumulative preview clears the slot; durable armor keeps its
/// original form, and refused stacks remain available to later candidates.
#[allow(clippy::too_many_arguments)]
pub(crate) fn drop_player_stack(
    rehearsal: &mut DropRehearsal<'_>,
    actor: ActorKey,
    tick: u64,
    dimension: Dimension,
    block: BlockPos,
    candidate: ChunkKey,
    stack: &mut ItemStack,
    pickup_delay: u8,
    drops: &mut Vec<RuleEffect>,
) {
    if stack.item == ITEM_NONE {
        return;
    }
    let Some(origin) = death_origin(block, candidate.pos) else {
        return;
    };
    let Ok(batch) = DropBatch::try_new(
        DropSource::Death { actor, tick },
        dimension,
        origin,
        vec![*stack],
        pickup_delay,
    ) else {
        return;
    };
    if rehearsal.try_insert(&batch).is_ok() {
        drops.push(RuleEffect::Drops(batch));
        *stack = ItemStack::default();
    }
}

const NIGHTWALKER_DROP_SALT: u64 = 0x5741_4C4B_4452_4F50;
const BONE_THROWER_DROP_SALT: u64 = 0x4855_524C_4452_4F50;
const BOW_DROP_NUMERATOR: u64 = 85;
const BOW_DROP_DENOMINATOR: u64 = 1000;

/// Deterministic Horizon Zombie loot roll: `0..=2` rotten flesh.
pub(super) fn nightwalker_rotten_flesh_count(seed: i64, world_time: u64, id: u64) -> u8 {
    let mut hash = splitmix64((seed as u64) ^ NIGHTWALKER_DROP_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    (hash % 3) as u8
}

/// Deterministic Horizon Skeleton loot rolls: `0..=2` bones, `0..=2` arrows,
/// and `85/1000` (`8.5%`) intact bow.
pub(super) fn bone_thrower_rolls(seed: i64, world_time: u64, id: u64) -> (u8, u8, bool) {
    let mut hash = splitmix64((seed as u64) ^ BONE_THROWER_DROP_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    let bones = (hash % 3) as u8;
    hash = splitmix64(hash);
    let arrows = (hash % 3) as u8;
    hash = splitmix64(hash);
    let bow = (hash % BOW_DROP_DENOMINATOR) < BOW_DROP_NUMERATOR;
    (bones, arrows, bow)
}

/// Deterministic Horizon hostile death drop batch for one killed hostile.
pub(super) fn hostile_loot_batch(kind: u8, seed: i64, world_time: u64, id: u64) -> Vec<ItemStack> {
    if HostileKind::from_wire(kind) == Some(HostileKind::BoneThrower) {
        let (bones, arrows, bow) = bone_thrower_rolls(seed, world_time, id);
        let mut batch = Vec::with_capacity(3);
        if bones > 0 {
            batch.push(ItemStack {
                item: ITEM_BONE,
                count: bones,
                durability: 0,
            });
        }
        if arrows > 0 {
            batch.push(ItemStack {
                item: ITEM_ARROW,
                count: arrows,
                durability: 0,
            });
        }
        if bow {
            batch.push(ItemStack {
                item: ITEM_BOW,
                count: 1,
                durability: domain::durability_max(ITEM_BOW).expect("bow durability"),
            });
        }
        return batch;
    }
    let flesh = nightwalker_rotten_flesh_count(seed, world_time, id);
    if flesh == 0 {
        return Vec::new();
    }
    vec![ItemStack {
        item: ITEM_ROTTEN_FLESH,
        count: flesh,
        durability: 0,
    }]
}

#[cfg(test)]
pub(super) use crate::rules::mobs::loot::clamp_block_to_chunk;
pub(crate) use crate::rules::mobs::loot::death_block;
pub(super) use crate::rules::mobs::loot::{death_origin, ring_order_key};
