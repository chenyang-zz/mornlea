use super::*;

/// The worker thread body: take one job, decode it under panic isolation,
/// publish or discard the result, repeat until closed. The single thread
/// keeps both queues FIFO, which is what makes submit order,
/// cancellation, and epoch-discard semantics decidable.
pub(super) fn serve(shared: Arc<Shared>, decode: DecodeFn) {
    loop {
        // Acquire the next job, parking while the pending queue is empty.
        let job = {
            let mut state = lock_shared(&shared);
            loop {
                if state.closed {
                    return;
                }
                if let Some(job) = state.pending.pop_front() {
                    state.pending_bytes -= cost_bytes(job.packed.len());
                    break job;
                }
                state = wait_while(&shared, state);
            }
        };
        // Decode outside every lock: callers never wait on worker math,
        // and no caller code runs under a mutex, so a panic here cannot
        // poison shared state. The panic becomes this job's stable
        // `STATUS_PANIC` result and the worker keeps serving, mirroring
        // the lifecycle module's boundary conversion. The elapsed measure
        // spans exactly this decode, so the result's prepare-duration
        // recording is the honest worker-side expansion time.
        let decode_started = Instant::now();
        let outcome = match catch_unwind(AssertUnwindSafe(|| decode(&job.packed))) {
            Ok(decoded) => decoded,
            Err(_) => Err(abi::STATUS_PANIC),
        };
        let prepare_duration = decode_started.elapsed();
        let mut state = lock_shared(&shared);
        if state.closed {
            return;
        }
        // The epoch filter — the single place old work is dropped: a
        // superseded epoch (a newer session epoch became current) and a
        // retired epoch (cancel_pending) both complete their decode but
        // never surface.
        let surfaced = state
            .current_epoch
            .is_some_and(|current| current == job.epoch)
            && state
                .retired_through
                .is_none_or(|retired| job.epoch > retired);
        if !surfaced {
            continue;
        }
        let cost = cost_bytes(job.packed.len());
        loop {
            if state.closed {
                return;
            }
            if state.completed_bytes + cost <= COMPLETED_BOUND_BYTES {
                state.completed_bytes += cost;
                state.completed.push_back(PreparedSection {
                    epoch: job.epoch,
                    id: job.id,
                    input_quads: job.packed.len(),
                    prepare_duration,
                    outcome,
                });
                break;
            }
            // Backpressure: the completed queue is at its bound, so the
            // worker parks until the consumer drains a result (or close
            // unblocks it); the main thread never pays this wait.
            state.result_waits += 1;
            state = wait_while(&shared, state);
        }
    }
}
