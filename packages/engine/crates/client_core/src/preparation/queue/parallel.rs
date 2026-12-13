//! Independent near jobs borrow immutable inputs only until the batch joins.

use super::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

const HELPERS: usize = 2;
const DESTINATION_BYTES: usize =
    PreparedGeometry::MAX_SECTION_QUADS * std::mem::size_of::<MeshQuad>() + 1;

impl PreparationQueue {
    pub(crate) fn parallel_near(mut self, enabled: bool) -> Self {
        self.parallel_near = enabled;
        self
    }

    /// The queue stays the sole owner until the scope joins. No epoch change,
    /// invalidation or new admission can race a borrowed job.
    pub(super) fn work_near_batch(&mut self, budget: usize) -> usize {
        let count = budget.min(self.pending.len());
        if !self.parallel_near || count <= HELPERS {
            return 0;
        }
        // Every input remains charged while all destinations may be live.
        // Leave mixed, stale or tightly budgeted batches on the serial path.
        let available = self.limits.preparation_bytes().saturating_sub(self.charge);
        let peak = self.native.bytes()
            + (HELPERS + 1) * native::NEAR_SCRATCH_BYTES
            + count * DESTINATION_BYTES;
        if peak > available
            || self.pending.iter().take(count).any(|unit| {
                let key = unit.job.key();
                !matches!(unit.job.payload(), PreparationPayload::Near(_))
                    || self.is_retired(key.epoch())
                    || self.is_stale_delivery(key)
            })
        {
            return 0;
        }

        let jobs = &self.pending;
        let results: Vec<_> = (0..count).map(|_| OnceLock::new()).collect();
        // Keep job zero on the owner so its reusable scratch charge stays
        // identical to serial preparation. Helpers can take the rest in any order.
        let cursor = AtomicUsize::new(1);
        let run = |worker: &mut native::NativePreparation| loop {
            let index = cursor.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break;
            }
            results[index].get_or_init(|| worker.build(jobs[index].job.payload(), available));
        };
        thread::scope(|scope| {
            for _ in 0..HELPERS {
                // Spawn refusal leaves all unclaimed jobs to the owner.
                let _ = thread::Builder::new()
                    .spawn_scoped(scope, || run(&mut native::NativePreparation::default()));
            }
            results[0].get_or_init(|| self.native.build(jobs[0].job.payload(), available));
            run(&mut self.native);
        });

        for result in results {
            let unit = self.pending.pop_front().expect("checked batch length");
            let key = *unit.job.key();
            self.complete(unit, result.into_inner().expect("joined batch"));
            self.prune_high_water(&key);
        }
        count
    }
}
