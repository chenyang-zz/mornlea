use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::{BlockPos, ChunkPos, Dimension};

use crate::core::contracts::ChunkKey;

pub(super) const SMALL_QUEUE_LINEAR_LIMIT: usize = 32;
const HORIZONTAL_NEIGHBOR_AND_SELF: [(i32, i32); 5] = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)];

fn cardinal_chunk_keys(key: ChunkKey) -> impl Iterator<Item = ChunkKey> {
    HORIZONTAL_NEIGHBOR_AND_SELF
        .into_iter()
        .filter_map(move |(dx, dz)| {
            Some(ChunkKey {
                dimension: key.dimension,
                pos: ChunkPos::new(key.pos.x().checked_add(dx)?, key.pos.z().checked_add(dz)?),
            })
        })
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum SupportWork {
    Changed(Dimension, BlockPos),
    Leaf(Dimension, BlockPos),
}

impl SupportWork {
    pub(super) const fn dimension(self) -> Dimension {
        match self {
            Self::Changed(dim, _) | Self::Leaf(dim, _) => dim,
        }
    }

    pub(super) const fn pos(self) -> BlockPos {
        match self {
            Self::Changed(_, pos) | Self::Leaf(_, pos) => pos,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SupportQueue {
    pub(super) queue: VecDeque<SupportWork>,
    queued: Option<BTreeSet<SupportWork>>,
    deferred_leaves: BTreeMap<ChunkKey, BTreeSet<BlockPos>>,
}

impl SupportQueue {
    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty() && self.deferred_leaves.is_empty()
    }

    pub(crate) fn has_ready_work(&self) -> bool {
        !self.queue.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }

    fn push_work(&mut self, entry: SupportWork) {
        if let Some(set) = &mut self.queued {
            if set.insert(entry) {
                self.queue.push_back(entry);
            }
            return;
        }
        if self.queue.contains(&entry) {
            return;
        }
        if self.queue.len() >= SMALL_QUEUE_LINEAR_LIMIT {
            let mut set: BTreeSet<_> = self.queue.iter().copied().collect();
            set.insert(entry);
            self.queued = Some(set);
        }
        self.queue.push_back(entry);
    }

    pub(crate) fn push(&mut self, dim: Dimension, pos: BlockPos) {
        self.push_work(SupportWork::Changed(dim, pos));
    }

    pub(super) fn push_leaf(&mut self, dim: Dimension, pos: BlockPos) {
        self.push_work(SupportWork::Leaf(dim, pos));
    }

    pub(super) fn pop(&mut self) -> Option<SupportWork> {
        let entry = self.queue.pop_front()?;
        if self.queue.is_empty() {
            self.queued = None;
            self.queue = VecDeque::new();
        } else if let Some(set) = &mut self.queued {
            set.remove(&entry);
        }
        Some(entry)
    }

    pub(super) fn defer_leaf(&mut self, missing_chunk: ChunkKey, leaf_pos: BlockPos) {
        let leaf_chunk = ChunkKey {
            dimension: missing_chunk.dimension,
            pos: ChunkPos::new(leaf_pos.x() >> 4, leaf_pos.z() >> 4),
        };
        debug_assert!(
            cardinal_chunk_keys(leaf_chunk).any(|bucket| bucket == missing_chunk),
            "deferred leaf must wait on its own or an adjacent cardinal chunk"
        );
        self.deferred_leaves
            .entry(missing_chunk)
            .or_default()
            .insert(leaf_pos);
    }

    pub(crate) fn on_chunk_ready(&mut self, key: ChunkKey) {
        let Some(leaves) = self.deferred_leaves.remove(&key) else {
            return;
        };
        for pos in leaves {
            self.push_leaf(key.dimension, pos);
        }
    }

    pub(crate) fn retain_not_chunk(&mut self, key: ChunkKey) {
        if !self.queue.is_empty() {
            let keep = |entry: &SupportWork| {
                let pos = entry.pos();
                entry.dimension() != key.dimension
                    || ChunkPos::new(pos.x() >> 4, pos.z() >> 4) != key.pos
            };
            self.queue.retain(keep);
            if self.queue.is_empty() {
                self.queued = None;
                self.queue = VecDeque::new();
            } else if self.queue.len() < SMALL_QUEUE_LINEAR_LIMIT {
                self.queued = None;
            } else if let Some(set) = &mut self.queued {
                set.retain(keep);
            }
        }
        if self.deferred_leaves.is_empty() {
            return;
        }
        for bucket_key in cardinal_chunk_keys(key) {
            let remove_bucket = if let Some(leaves) = self.deferred_leaves.get_mut(&bucket_key) {
                leaves.retain(|pos| ChunkPos::new(pos.x() >> 4, pos.z() >> 4) != key.pos);
                leaves.is_empty()
            } else {
                false
            };
            if remove_bucket {
                self.deferred_leaves.remove(&bucket_key);
            }
        }
    }
}
