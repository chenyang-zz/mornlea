use super::*;
use crate::rules::mobs::{HostileKind, splitmix64};

pub(crate) struct DeathDrop<'a, 'rehearsal> {
    pub(crate) rehearsal: &'a mut DropRehearsal<'rehearsal>,
    pub(crate) actor: ActorKey,
    pub(crate) tick: u64,
    pub(crate) dimension: Dimension,
    pub(crate) block: BlockPos,
    pub(crate) candidate: ChunkKey,
    pub(crate) stack: &'a mut ItemStack,
    pub(crate) pickup_delay: u8,
    pub(crate) drops: &'a mut Vec<RuleEffect>,
}

pub(crate) fn drop_player_stack(request: DeathDrop<'_, '_>) {
    let DeathDrop {
        rehearsal,
        actor,
        tick,
        dimension,
        block,
        candidate,
        stack,
        pickup_delay,
        drops,
    } = request;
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
const NIGHTWALKER_RARE_SALT: u64 = 0x5741_4C4B_5241_5245;
const BONE_THROWER_DROP_SALT: u64 = 0x4855_524C_4452_4F50;
const CREEPER_DROP_SALT: u64 = 0x4352_4545_5045_5244;
const BOW_DROP_NUMERATOR: u64 = 85;
const BOW_DROP_DENOMINATOR: u64 = 1000;
const RARE_CROP_DROP_NUMERATOR: u64 = 25;
const RARE_CROP_DROP_DENOMINATOR: u64 = 1000;

pub(super) fn nightwalker_rotten_flesh_count(seed: i64, world_time: u64, id: u64) -> u8 {
    let mut hash = splitmix64((seed as u64) ^ NIGHTWALKER_DROP_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    (hash % 3) as u8
}

pub(super) fn nightwalker_rare_crop(seed: i64, world_time: u64, id: u64) -> Option<u16> {
    let mut hash = splitmix64((seed as u64) ^ NIGHTWALKER_RARE_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    if (hash % RARE_CROP_DROP_DENOMINATOR) >= RARE_CROP_DROP_NUMERATOR {
        return None;
    }
    hash = splitmix64(hash);
    Some(if (hash & 1) == 0 {
        ITEM_POTATO
    } else {
        ITEM_CARROT
    })
}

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

pub(super) fn creeper_gunpowder_count(seed: i64, world_time: u64, id: u64) -> u8 {
    let mut hash = splitmix64((seed as u64) ^ CREEPER_DROP_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    (hash % 3) as u8
}

pub(super) fn hostile_loot_batch(
    kind: u8,
    seed: i64,
    world_time: u64,
    id: u64,
    killed_by_player: bool,
) -> Vec<ItemStack> {
    if HostileKind::from_wire(kind) == Some(HostileKind::Creeper) {
        let gunpowder = creeper_gunpowder_count(seed, world_time, id);
        return if gunpowder > 0 {
            vec![ItemStack {
                item: domain::items::ITEM_GUNPOWDER,
                count: gunpowder,
                durability: 0,
            }]
        } else {
            Vec::new()
        };
    }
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
    let rare_crop = if killed_by_player {
        nightwalker_rare_crop(seed, world_time, id)
    } else {
        None
    };
    let mut batch = Vec::with_capacity(2);
    if flesh > 0 {
        batch.push(ItemStack {
            item: ITEM_ROTTEN_FLESH,
            count: flesh,
            durability: 0,
        });
    }
    if let Some(item) = rare_crop {
        batch.push(ItemStack {
            item,
            count: 1,
            durability: 0,
        });
    }
    batch
}

#[cfg(test)]
pub(super) use crate::rules::mobs::loot::clamp_block_to_chunk;
pub(crate) use crate::rules::mobs::loot::death_block;
pub(super) use crate::rules::mobs::loot::{death_origin, ring_order_key};
