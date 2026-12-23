use super::*;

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
        // An unbatchable stack stays with the player through respawn.
        return;
    };
    if rehearsal.try_insert(&batch).is_ok() {
        drops.push(RuleEffect::Drops(batch));
        *stack = ItemStack::default();
    }
}
/// Bone-thrower kind. Only the Go `HostileKindBoneThrower` (`1` in
/// `packages/shared/network/protocol/message_hostile.go`) hurls bones and
/// drops the deterministic pair below; every other kind drops walker flesh.
pub(super) const HURLER_KIND: u8 = 1;
/// Hurler drop salt (`HostileHurlerDropSalt`,
/// `packages/server/updates/sampler.go`).
pub(super) const HURLER_DROP_SALT: u64 = 0x4855_524C_4452_4F50;
/// `Sampler.SplitMix64` (`packages/server/updates/sampler.go`), the shared
/// integer hash primitive of every random face. Each provider keeps its own
/// copy beside the chain that consumes it.
pub(super) fn splitmix64(x: u64) -> u64 {
    let mut x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}
/// One hurler kill roll over (`seed`, `world_time`, `id`)
/// (`HostileHurlerDropRolls`, `packages/server/updates/sampler.go`): bones
/// `0..2` from `hash % 3`, then the bow `1/8` from the next chain value. The
/// pair is drawn once per kill and never re-rolled on a refused placement.
pub(super) fn hurler_rolls(seed: i64, world_time: u64, id: u64) -> (u8, bool) {
    let mut hash = splitmix64(seed as u64 ^ HURLER_DROP_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    (
        u8::try_from(hash % 3).expect("modulo three fits"),
        splitmix64(hash) & 7 == 0,
    )
}
/// One hostile death batch (`hostileDeathBatch`,
/// `packages/server/sim/entity/hostile.go`): walkers one rotten flesh, hurlers
/// the deterministic bone/bow pair with an empty batch when both rolls miss.
pub(super) fn hostile_loot_batch(kind: u8, seed: i64, world_time: u64, id: u64) -> Vec<ItemStack> {
    if kind != HURLER_KIND {
        return vec![ItemStack {
            item: ITEM_ROTTEN_FLESH,
            count: 1,
            durability: 0,
        }];
    }
    let (bones, bow) = hurler_rolls(seed, world_time, id);
    let mut batch = Vec::with_capacity(2);
    if bones > 0 {
        batch.push(ItemStack {
            item: ITEM_BONE,
            count: bones,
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
    batch
}

#[cfg(test)]
pub(super) use crate::rules::mobs::loot::clamp_block_to_chunk;
pub(crate) use crate::rules::mobs::loot::death_block;
pub(super) use crate::rules::mobs::loot::{death_origin, ring_order_key};
