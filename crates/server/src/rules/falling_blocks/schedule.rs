use std::collections::{BTreeMap, BTreeSet};

use domain::{BlockPos, Dimension};

const MAX_GRAVITY_SCHEDULE: usize = 16_384;

/// Deduplicated min-ordered schedule for pending gravity block and pointed
/// dripstone checks. Earliest due tick wins per `(Dimension, BlockPos)`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GravitySchedule {
    queue: BTreeSet<(u64, Dimension, BlockPos)>,
    due_by_pos: BTreeMap<(Dimension, BlockPos), u64>,
}

impl GravitySchedule {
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
        if self.due_by_pos.len() >= MAX_GRAVITY_SCHEDULE {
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
}
