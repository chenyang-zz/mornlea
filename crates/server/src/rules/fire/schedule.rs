use std::collections::{BTreeMap, BTreeSet};

use domain::blocks::{BlockId, block_id};
use domain::{BlockPos, Dimension};

use crate::core::contracts::ChunkKey;
use crate::core::state::TickContext;
use crate::rules::random_blocks::roll;

const MAX_FIRE_SCHEDULE: usize = 16_384;
const FIRE_TICK_DELAY_SALT: u64 = 0x4649_5245_4445_4c41;

/// Deterministic fire reschedule delay in ticks (`30..=39`), matching Horizon `FireBlock.tick`.
pub fn fire_tick_delay(seed: i64, tick: u64, dimension: Dimension, pos: BlockPos) -> u64 {
    30 + (roll(seed, tick, dimension, pos, FIRE_TICK_DELAY_SALT) % 10)
}

/// Deduplicated min-ordered schedule for pending regular fire ticks.
/// Earliest due tick wins per `(Dimension, BlockPos)` on `enqueue`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FireSchedule {
    queue: BTreeSet<(u64, Dimension, BlockPos)>,
    due_by_pos: BTreeMap<(Dimension, BlockPos), u64>,
    known_chunks: BTreeSet<ChunkKey>,
}

impl FireSchedule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, dimension: Dimension, pos: BlockPos, due_tick: u64) {
        let key = (dimension, pos);
        if let Some(&existing) = self.due_by_pos.get(&key) {
            if existing <= due_tick {
                return;
            }
            self.queue.remove(&(existing, dimension, pos));
            self.queue.insert((due_tick, dimension, pos));
            self.due_by_pos.insert(key, due_tick);
            return;
        }
        if self.due_by_pos.len() >= MAX_FIRE_SCHEDULE {
            return;
        }
        self.queue.insert((due_tick, dimension, pos));
        self.due_by_pos.insert(key, due_tick);
    }

    pub fn enqueue_if_absent(&mut self, dimension: Dimension, pos: BlockPos, due_tick: u64) {
        let key = (dimension, pos);
        if self.due_by_pos.contains_key(&key) || self.due_by_pos.len() >= MAX_FIRE_SCHEDULE {
            return;
        }
        self.queue.insert((due_tick, dimension, pos));
        self.due_by_pos.insert(key, due_tick);
    }

    pub fn cancel(&mut self, dimension: Dimension, pos: BlockPos) -> bool {
        let Some(existing) = self.due_by_pos.remove(&(dimension, pos)) else {
            return false;
        };
        self.queue.remove(&(existing, dimension, pos));
        true
    }

    pub fn pop_due(&mut self, tick: u64) -> Vec<(Dimension, BlockPos)> {
        let mut ready = Vec::new();
        while let Some(&(due, dimension, pos)) = self.queue.first() {
            if due > tick {
                break;
            }
            self.queue.pop_first();
            self.due_by_pos.remove(&(dimension, pos));
            ready.push((dimension, pos));
        }
        ready
    }

    pub fn due(&self, dimension: Dimension, pos: BlockPos) -> Option<u64> {
        self.due_by_pos.get(&(dimension, pos)).copied()
    }

    pub fn len(&self) -> usize {
        self.due_by_pos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.due_by_pos.is_empty()
    }

    /// Scans newly active ready chunks for pre-existing `Fire` blocks, skipping
    /// non-fire sections in O(1) via the chunk section index.
    pub fn rescan_active_chunks(
        &mut self,
        ctx: &TickContext<'_>,
        active_keys: &[ChunkKey],
        now: u64,
    ) {
        let view = ctx.read();
        let seed = view.environment().map_or(0, |env| env.seed);
        let active_set: BTreeSet<ChunkKey> = active_keys.iter().copied().collect();
        self.known_chunks
            .retain(|key| active_set.contains(key) && view.ready_chunk(*key));
        for key in active_set {
            if self.known_chunks.contains(&key) {
                continue;
            }
            let Some(mut mask) = view.fire_section_mask(key) else {
                continue;
            };
            let height = key.dimension.facts().height();
            let (Some(base_x), Some(base_z)) =
                (key.pos.x().checked_mul(16), key.pos.z().checked_mul(16))
            else {
                self.known_chunks.insert(key);
                continue;
            };
            while mask != 0 {
                let section = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let base_y = domain::MIN_Y + (section as i32) * 16;
                for ly in 0..16 {
                    let y = base_y + ly;
                    if !height.contains_logical(y) {
                        continue;
                    }
                    for lz in 0..16 {
                        let Some(z) = base_z.checked_add(lz) else {
                            continue;
                        };
                        for lx in 0..16 {
                            let Some(x) = base_x.checked_add(lx) else {
                                continue;
                            };
                            let pos = BlockPos::new(x, y, z);
                            if view.block(key.dimension, pos).and_then(block_id)
                                == Some(BlockId::Fire)
                            {
                                let delay = fire_tick_delay(seed, now, key.dimension, pos);
                                self.enqueue_if_absent(
                                    key.dimension,
                                    pos,
                                    now.saturating_add(delay),
                                );
                            }
                        }
                    }
                }
            }
            self.known_chunks.insert(key);
        }
    }
}
