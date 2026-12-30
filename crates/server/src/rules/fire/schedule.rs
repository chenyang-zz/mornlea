use std::collections::{BTreeMap, BTreeSet};

use domain::blocks::{BlockId, block_id};
use domain::{BlockPos, ChunkPos, Dimension};

use crate::core::contracts::ChunkKey;
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::random_blocks::roll;

const MAX_FIRE_SCHEDULE: usize = 16_384;
const FIRE_TICK_DELAY_SALT: u64 = 0x4649_5245_4445_4c41;
const CHUNK_CELLS: u32 = 24 * 4096;

/// Deterministic fire reschedule delay in ticks (`30..=39`), matching Horizon `FireBlock.tick`.
pub fn fire_tick_delay(seed: i64, tick: u64, dimension: Dimension, pos: BlockPos) -> u64 {
    30 + (roll(seed, tick, dimension, pos, FIRE_TICK_DELAY_SALT) % 10)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChunkScanState {
    Clean,
    Pending { next_index: u32, rewrap: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ScanOutcome {
    Clean,
    Wrapped,
    Full,
}

fn cell_index(pos: BlockPos) -> Option<u32> {
    let y = pos.y();
    if !(domain::MIN_Y..domain::MAX_Y).contains(&y) {
        return None;
    }
    let ly = (y - domain::MIN_Y) as u32;
    let lz = (pos.z() & 15) as u32;
    let lx = (pos.x() & 15) as u32;
    Some((ly << 8) | (lz << 4) | lx)
}

fn chunk_key(dimension: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn ready_active_chunks(view: &AuthorityReadView<'_>, active_keys: &[ChunkKey]) -> Vec<ChunkKey> {
    let mut active_ready: Vec<ChunkKey> = active_keys
        .iter()
        .copied()
        .filter(|&key| view.ready_chunk(key))
        .collect();
    active_ready.sort_unstable();
    active_ready.dedup();
    active_ready
}

fn sorted_skip(skip: &[(Dimension, BlockPos)]) -> Vec<(Dimension, BlockPos)> {
    if skip.is_empty() {
        return Vec::new();
    }
    let mut items = skip.to_vec();
    items.sort_unstable();
    items.dedup();
    items
}

fn is_skipped(skip_sorted: &[(Dimension, BlockPos)], key: (Dimension, BlockPos)) -> bool {
    !skip_sorted.is_empty() && skip_sorted.binary_search(&key).is_ok()
}

/// Deduplicated min-ordered schedule for pending regular fire ticks.
/// Earliest due tick wins per `(Dimension, BlockPos)` on `enqueue`.
/// When full, rejected enqueues mark their chunk pending so later rescans pick them up.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FireSchedule {
    queue: BTreeSet<(u64, Dimension, BlockPos)>,
    due_by_pos: BTreeMap<(Dimension, BlockPos), u64>,
    chunk_states: BTreeMap<ChunkKey, ChunkScanState>,
    resume_chunk: Option<ChunkKey>,
    capacity: usize,
}

impl Default for FireSchedule {
    fn default() -> Self {
        Self::new()
    }
}

impl FireSchedule {
    pub fn new() -> Self {
        Self::with_capacity(MAX_FIRE_SCHEDULE)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            queue: BTreeSet::new(),
            due_by_pos: BTreeMap::new(),
            chunk_states: BTreeMap::new(),
            resume_chunk: None,
            capacity: capacity.max(1),
        }
    }

    fn mark_chunk_pending(&mut self, dimension: Dimension, pos: BlockPos) {
        let key = chunk_key(dimension, pos);
        let idx = cell_index(pos).unwrap_or(0);
        match self.chunk_states.get_mut(&key) {
            None => {}
            Some(state @ ChunkScanState::Clean) => {
                *state = ChunkScanState::Pending {
                    next_index: idx,
                    rewrap: false,
                };
            }
            Some(ChunkScanState::Pending { next_index, rewrap }) => {
                if idx < *next_index {
                    *rewrap = true;
                }
            }
        }
    }

    pub fn enqueue(&mut self, dimension: Dimension, pos: BlockPos, due_tick: u64) -> bool {
        let key = (dimension, pos);
        if let Some(&existing) = self.due_by_pos.get(&key) {
            if existing <= due_tick {
                return true;
            }
            self.queue.remove(&(existing, dimension, pos));
            self.queue.insert((due_tick, dimension, pos));
            self.due_by_pos.insert(key, due_tick);
            return true;
        }
        if self.due_by_pos.len() >= self.capacity {
            self.mark_chunk_pending(dimension, pos);
            return false;
        }
        self.queue.insert((due_tick, dimension, pos));
        self.due_by_pos.insert(key, due_tick);
        true
    }

    pub fn enqueue_if_absent(
        &mut self,
        dimension: Dimension,
        pos: BlockPos,
        due_tick: u64,
    ) -> bool {
        let key = (dimension, pos);
        if self.due_by_pos.contains_key(&key) {
            return true;
        }
        if self.due_by_pos.len() >= self.capacity {
            self.mark_chunk_pending(dimension, pos);
            return false;
        }
        self.queue.insert((due_tick, dimension, pos));
        self.due_by_pos.insert(key, due_tick);
        true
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

    pub fn is_full(&self) -> bool {
        self.due_by_pos.len() >= self.capacity
    }

    pub fn deferred_chunk_count(&self, ctx: &TickContext<'_>, active_keys: &[ChunkKey]) -> usize {
        let view = ctx.read();
        ready_active_chunks(&view, active_keys)
            .into_iter()
            .filter(|&key| {
                !matches!(self.chunk_states.get(&key), Some(ChunkScanState::Clean))
                    && view.fire_section_mask(key).is_some_and(|mask| mask != 0)
            })
            .count()
    }

    pub fn has_deferred_work(&self, ctx: &TickContext<'_>, active_keys: &[ChunkKey]) -> bool {
        let view = ctx.read();
        active_keys.iter().copied().any(|key| {
            view.ready_chunk(key)
                && !matches!(self.chunk_states.get(&key), Some(ChunkScanState::Clean))
                && view.fire_section_mask(key).is_some_and(|mask| mask != 0)
        })
    }

    /// Scans pending active ready chunks for unscheduled `Fire` blocks, skipping
    /// non-fire sections in O(1) via the chunk section index and rotating across
    /// chunks when schedule capacity is reached.
    pub fn rescan_active_chunks(
        &mut self,
        ctx: &TickContext<'_>,
        active_keys: &[ChunkKey],
        now: u64,
        skip: &[(Dimension, BlockPos)],
    ) {
        let view = ctx.read();
        let seed = view.environment().map_or(0, |env| env.seed);
        let active_ready = ready_active_chunks(&view, active_keys);
        self.chunk_states
            .retain(|key, _| active_ready.binary_search(key).is_ok());
        if self
            .resume_chunk
            .is_some_and(|key| active_ready.binary_search(&key).is_err())
        {
            self.resume_chunk = None;
        }
        if active_ready.is_empty() {
            return;
        }
        let skip_sorted = sorted_skip(skip);
        let start = self
            .resume_chunk
            .and_then(|key| active_ready.binary_search(&key).ok())
            .unwrap_or(0);
        let count = active_ready.len();
        // At most two passes are needed: pass 1 clears any `rewrap` flags after yielding
        // to peer chunks in round-robin order, and pass 2 sweeps from index 0 if room remains.
        for _pass in 0..2 {
            let mut wrapped = false;
            for offset in 0..count {
                let key = active_ready[(start + offset) % count];
                if matches!(self.chunk_states.get(&key), Some(ChunkScanState::Clean)) {
                    continue;
                }
                let Some(mask) = view.fire_section_mask(key) else {
                    continue;
                };
                if mask == 0 {
                    self.chunk_states.insert(key, ChunkScanState::Clean);
                    continue;
                }
                if self.is_full() {
                    self.resume_chunk = Some(key);
                    return;
                }
                match self.scan_chunk(&view, seed, now, key, mask, &skip_sorted) {
                    ScanOutcome::Clean => {}
                    ScanOutcome::Wrapped => wrapped = true,
                    ScanOutcome::Full => return,
                }
            }
            if !wrapped {
                self.resume_chunk = None;
                return;
            }
        }
        self.resume_chunk = None;
    }

    fn scan_chunk(
        &mut self,
        view: &AuthorityReadView<'_>,
        seed: i64,
        now: u64,
        key: ChunkKey,
        mask: u32,
        skip_sorted: &[(Dimension, BlockPos)],
    ) -> ScanOutcome {
        let (Some(base_x), Some(base_z)) =
            (key.pos.x().checked_mul(16), key.pos.z().checked_mul(16))
        else {
            self.chunk_states.insert(key, ChunkScanState::Clean);
            return ScanOutcome::Clean;
        };
        let height = key.dimension.facts().height();
        let (mut idx, rewrap) = match self.chunk_states.get(&key).copied() {
            Some(ChunkScanState::Pending { next_index, rewrap }) => (next_index, rewrap),
            Some(ChunkScanState::Clean) => return ScanOutcome::Clean,
            None => (0, false),
        };
        while idx < CHUNK_CELLS {
            let section = (idx >> 12) as usize;
            if (mask & (1u32 << section)) == 0 {
                idx = ((section as u32) + 1) << 12;
                continue;
            }
            let y = domain::MIN_Y + ((idx >> 8) as i32);
            if !height.contains_logical(y) {
                idx = ((idx >> 8) + 1) << 8;
                continue;
            }
            let lz = ((idx >> 4) & 15) as i32;
            let lx = (idx & 15) as i32;
            if let (Some(x), Some(z)) = (base_x.checked_add(lx), base_z.checked_add(lz)) {
                let pos = BlockPos::new(x, y, z);
                let cell_key = (key.dimension, pos);
                if view.block(key.dimension, pos).and_then(block_id) == Some(BlockId::Fire)
                    && !is_skipped(skip_sorted, cell_key)
                    && !self.due_by_pos.contains_key(&cell_key)
                {
                    if self.is_full() {
                        self.chunk_states.insert(
                            key,
                            ChunkScanState::Pending {
                                next_index: idx,
                                rewrap,
                            },
                        );
                        self.resume_chunk = Some(key);
                        return ScanOutcome::Full;
                    }
                    let delay = fire_tick_delay(seed, now, key.dimension, pos);
                    let _ = self.enqueue_if_absent(key.dimension, pos, now.saturating_add(delay));
                }
            }
            idx += 1;
        }
        if rewrap {
            self.chunk_states.insert(
                key,
                ChunkScanState::Pending {
                    next_index: 0,
                    rewrap: false,
                },
            );
            ScanOutcome::Wrapped
        } else {
            self.chunk_states.insert(key, ChunkScanState::Clean);
            ScanOutcome::Clean
        }
    }
}
