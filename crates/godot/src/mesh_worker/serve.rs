use super::*;

pub(super) fn serve(shared: Arc<Shared>, decode: DecodeFn) {
    loop {
        let job = {
            let mut state = lock_shared(&shared);
            loop {
                if state.closed {
                    return;
                }
                if let Some(job) = state.pending.pop_front() {
                    state.pending_bytes -= batch_cost_bytes(&job.batch);
                    break job;
                }
                state = wait_while(&shared, state);
            }
        };
        let decode_started = Instant::now();
        let outcome = match catch_unwind(AssertUnwindSafe(|| decode(&job.batch))) {
            Ok(decoded) => decoded,
            Err(_) => Err(abi::STATUS_PANIC),
        };
        let prepare_duration = decode_started.elapsed();
        let mut state = lock_shared(&shared);
        if state.closed {
            return;
        }
        let cost = batch_cost_bytes(&job.batch);
        loop {
            if state.closed {
                return;
            }
            let surfaced = state
                .current_epoch
                .is_some_and(|current| current == job.epoch)
                && state
                    .retired_through
                    .is_none_or(|retired| job.epoch > retired);
            if !surfaced {
                break;
            }
            if state.completed_bytes + cost <= COMPLETED_BOUND_BYTES {
                state.completed_bytes += cost;
                state.completed.push_back(PreparedSection {
                    epoch: job.epoch,
                    id: job.id,
                    #[cfg(test)]
                    input_quads: job.batch.len(),
                    input_bytes: cost,
                    prepare_duration,
                    outcome,
                });
                break;
            }
            state.result_waits += 1;
            state = wait_while(&shared, state);
        }
    }
}
