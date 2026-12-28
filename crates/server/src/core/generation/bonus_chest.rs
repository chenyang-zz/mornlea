use domain::blocks::{AIR, BlockId, CHEST, TORCH_STANDING, block_id};
use domain::items::{
    ITEM_ACACIA_LOG, ITEM_BIRCH_LOG, ITEM_BREAD, ITEM_JUNGLE_LOG, ITEM_MELON_SLICE, ITEM_OAK_LOG,
    ITEM_OAK_PLANKS, ITEM_POTATO, ITEM_SPRUCE_LOG, ITEM_STICK, ITEM_STONE_PICKAXE,
    ITEM_STONE_SWORD, ITEM_WOODEN_SWORD,
};
use domain::{BlockPos, ChunkPos, MAX_Y, MIN_Y, SECTION_SIZE, chunk_block_index, durability_max};
use engine::native::contracts::CollisionBox;
use storage::{ChestSlot, ItemStack};
use world::{SupportFace, SupportType, block_collision_box, is_face_sturdy};

const BONUS_CHEST_SALT: u64 = 0x424F_4E55_535F_4348;
const CHEST_SLOTS: usize = 27;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        debug_assert!(bound > 0);
        (self.next_u64() % (bound as u64)) as usize
    }

    fn range_u8(&mut self, min: u8, max: u8) -> u8 {
        debug_assert!(min <= max);
        min + self.next_usize(usize::from(max - min) + 1) as u8
    }
}

#[derive(Clone, Copy)]
struct LootEntry {
    item: u16,
    min: u8,
    max: u8,
    weight: usize,
}

const WEAPON_POOL: &[LootEntry] = &[
    LootEntry {
        item: ITEM_WOODEN_SWORD,
        min: 1,
        max: 1,
        weight: 3,
    },
    LootEntry {
        item: ITEM_STONE_SWORD,
        min: 1,
        max: 1,
        weight: 1,
    },
];

const FOOD_POOL: &[LootEntry] = &[
    LootEntry {
        item: ITEM_MELON_SLICE,
        min: 1,
        max: 2,
        weight: 5,
    },
    LootEntry {
        item: ITEM_BREAD,
        min: 1,
        max: 2,
        weight: 3,
    },
    LootEntry {
        item: ITEM_POTATO,
        min: 1,
        max: 2,
        weight: 3,
    },
];

const SUPPLY_POOL: &[LootEntry] = &[
    LootEntry {
        item: ITEM_STICK,
        min: 1,
        max: 12,
        weight: 10,
    },
    LootEntry {
        item: ITEM_OAK_PLANKS,
        min: 1,
        max: 12,
        weight: 10,
    },
    LootEntry {
        item: ITEM_OAK_LOG,
        min: 1,
        max: 3,
        weight: 3,
    },
    LootEntry {
        item: ITEM_BIRCH_LOG,
        min: 1,
        max: 3,
        weight: 3,
    },
    LootEntry {
        item: ITEM_SPRUCE_LOG,
        min: 1,
        max: 3,
        weight: 3,
    },
    LootEntry {
        item: ITEM_JUNGLE_LOG,
        min: 1,
        max: 3,
        weight: 3,
    },
    LootEntry {
        item: ITEM_ACACIA_LOG,
        min: 1,
        max: 3,
        weight: 3,
    },
];

fn dense_index(lx: usize, y: i32, lz: usize) -> usize {
    let size = SECTION_SIZE as usize;
    ((y - MIN_Y) as usize) * size * size + lz * size + lx
}

fn is_log_or_leaves(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(
            BlockId::OakLog
                | BlockId::BirchLog
                | BlockId::SpruceLog
                | BlockId::JungleLog
                | BlockId::AcaciaLog
                | BlockId::Leaves
                | BlockId::BirchLeaves
                | BlockId::SpruceLeaves
                | BlockId::JungleLeaves
                | BlockId::AcaciaLeaves
        )
    )
}

fn fresh_stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: durability_max(item).unwrap_or(0),
    }
}

fn roll_entry(rng: &mut SplitMix64, pool: &[LootEntry]) -> ItemStack {
    let total: usize = pool.iter().map(|entry| entry.weight).sum();
    let mut pick = rng.next_usize(total);
    for entry in pool {
        if pick < entry.weight {
            let count = rng.range_u8(entry.min, entry.max);
            return fresh_stack(entry.item, count);
        }
        pick -= entry.weight;
    }
    unreachable!("non-empty loot pool")
}

fn roll_bonus_loot(rng: &mut SplitMix64) -> [ItemStack; CHEST_SLOTS] {
    let mut stacks = Vec::with_capacity(9);
    stacks.push(fresh_stack(ITEM_STONE_PICKAXE, 1));
    stacks.push(roll_entry(rng, WEAPON_POOL));
    for _ in 0..3 {
        stacks.push(roll_entry(rng, FOOD_POOL));
    }
    for _ in 0..4 {
        stacks.push(roll_entry(rng, SUPPLY_POOL));
    }
    let mut slot_order: [usize; CHEST_SLOTS] = std::array::from_fn(|index| index);
    for i in (1..CHEST_SLOTS).rev() {
        let j = rng.next_usize(i + 1);
        slot_order.swap(i, j);
    }
    let mut items = [ItemStack::default(); CHEST_SLOTS];
    for (stack, slot) in stacks.into_iter().zip(slot_order) {
        items[slot] = stack;
    }
    items
}

/// Deterministically places a bonus chest and adjacent ground torches inside
/// the spawn anchor chunk before compaction.
pub(super) fn place_bonus_chest(
    seed: i64,
    chunk_pos: ChunkPos,
    dense: &mut [u16],
) -> Option<ChestSlot> {
    let mut rng = SplitMix64((seed as u64) ^ BONUS_CHEST_SALT);
    let size = SECTION_SIZE as usize;
    let mut columns = Vec::with_capacity(size * size);
    for lz in 0..size {
        for lx in 0..size {
            // Keep the anchor spawn column and immediate diagonal corner clear.
            if lx <= 1 && lz <= 1 {
                continue;
            }
            columns.push((lx, lz));
        }
    }
    for i in (1..columns.len()).rev() {
        let j = rng.next_usize(i + 1);
        columns.swap(i, j);
    }

    for (lx, lz) in columns {
        let Some(ground_y) = (MIN_Y..MAX_Y)
            .rev()
            .find(|&y| dense[dense_index(lx, y, lz)] != AIR)
        else {
            continue;
        };
        let chest_y = ground_y + 1;
        if chest_y >= MAX_Y {
            continue;
        }
        let ground = dense[dense_index(lx, ground_y, lz)];
        if is_log_or_leaves(ground) || block_collision_box(ground) != Some(CollisionBox::UNIT) {
            continue;
        }
        let chest_idx = dense_index(lx, chest_y, lz);
        if dense[chest_idx] != AIR {
            continue;
        }
        dense[chest_idx] = CHEST;
        for (dx, dz) in [(0isize, -1isize), (1, 0), (0, 1), (-1, 0)] {
            let nx = lx as isize + dx;
            let nz = lz as isize + dz;
            if !(0..SECTION_SIZE as isize).contains(&nx)
                || !(0..SECTION_SIZE as isize).contains(&nz)
            {
                continue;
            }
            let (nx, nz) = (nx as usize, nz as usize);
            let torch_idx = dense_index(nx, chest_y, nz);
            if dense[torch_idx] == AIR
                && is_face_sturdy(
                    dense[dense_index(nx, ground_y, nz)],
                    SupportFace::Up,
                    SupportType::Center,
                )
            {
                dense[torch_idx] = TORCH_STANDING;
            }
        }
        let pos = BlockPos::new(
            chunk_pos.x() * SECTION_SIZE + lx as i32,
            chest_y,
            chunk_pos.z() * SECTION_SIZE + lz as i32,
        );
        let items = roll_bonus_loot(&mut rng);
        return Some(ChestSlot {
            generation: 1,
            active: true,
            block_index: chunk_block_index(pos),
            items,
        });
    }
    None
}
