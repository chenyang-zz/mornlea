use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::bridge::ATLAS_LAYER_BYTES;

use super::scanline::{
    FogParams, PIXEL_BYTES, PreparedTriangle, RasterContext, linear_lut, log2_lut, rasterize_strip,
};

pub(super) const MAX_POOL_THREADS: usize = 4;

pub(super) struct StripJob {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) strip_rows: usize,
    pub(super) strip_count: usize,
    pub(super) fog: FogParams,
    pub(super) layers: Arc<[[u8; ATLAS_LAYER_BYTES]]>,
    pub(super) tris: Vec<PreparedTriangle>,
    pub(super) bins: Vec<Vec<u32>>,
    pub(super) strip_outputs: Vec<Mutex<Vec<u8>>>,
    pub(super) next_strip: AtomicUsize,
}

struct WakeState {
    generation: u64,
    active_workers: usize,
    job: Option<Arc<StripJob>>,
}

struct PoolShared {
    wake_lock: Mutex<WakeState>,
    wake_cv: Condvar,
    done_lock: Mutex<usize>,
    done_cv: Condvar,
}

struct StripPool {
    dispatch_lock: Mutex<()>,
    shared: Arc<PoolShared>,
    background_workers: usize,
}

static POOL: OnceLock<StripPool> = OnceLock::new();

impl StripPool {
    fn global() -> &'static Self {
        POOL.get_or_init(|| Self::new(MAX_POOL_THREADS - 1))
    }

    fn new(background_workers: usize) -> Self {
        let shared = Arc::new(PoolShared {
            wake_lock: Mutex::new(WakeState {
                generation: 0,
                active_workers: 0,
                job: None,
            }),
            wake_cv: Condvar::new(),
            done_lock: Mutex::new(0),
            done_cv: Condvar::new(),
        });
        for worker_idx in 1..=background_workers {
            let shared_ref = Arc::clone(&shared);
            std::thread::Builder::new()
                .name(format!("mornlea-raster-{worker_idx}"))
                .spawn(move || worker_loop(worker_idx, &shared_ref))
                .expect("spawn raster strip worker");
        }
        Self {
            dispatch_lock: Mutex::new(()),
            shared,
            background_workers,
        }
    }

    fn execute(&self, threads: usize, job: StripJob, caller_buf: &mut Vec<[f32; 4]>) -> StripJob {
        let workers = threads.saturating_sub(1).min(self.background_workers);
        if workers == 0 {
            process_strips(&job, caller_buf);
            return job;
        }
        let _dispatch_guard = self
            .dispatch_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let shared_job = Arc::new(job);
        {
            let mut remaining = self
                .shared
                .done_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *remaining = workers;
        }
        {
            let mut wake = self
                .shared
                .wake_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            wake.job = Some(Arc::clone(&shared_job));
            wake.active_workers = workers;
            wake.generation = wake.generation.wrapping_add(1);
            self.shared.wake_cv.notify_all();
        }
        process_strips(&shared_job, caller_buf);
        {
            let mut remaining = self
                .shared
                .done_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            while *remaining > 0 {
                remaining = self
                    .shared
                    .done_cv
                    .wait(remaining)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }
        {
            let mut wake = self
                .shared
                .wake_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            wake.job = None;
            wake.active_workers = 0;
        }
        Arc::try_unwrap(shared_job).unwrap_or_else(|_| unreachable!("all workers finished"))
    }
}

fn worker_loop(worker_idx: usize, shared: &PoolShared) {
    let mut seen_gen = 0u64;
    let mut strip_buf: Vec<[f32; 4]> = Vec::new();
    loop {
        let job = {
            let mut wake = shared
                .wake_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            while wake.generation == seen_gen {
                wake = shared
                    .wake_cv
                    .wait(wake)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            seen_gen = wake.generation;
            if worker_idx <= wake.active_workers {
                wake.job.clone()
            } else {
                None
            }
        };
        if let Some(job) = job {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                process_strips(&job, &mut strip_buf);
            }));
            drop(job);
            let mut remaining = shared
                .done_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *remaining -= 1;
            if *remaining == 0 {
                shared.done_cv.notify_one();
            }
        }
    }
}

fn process_strips(job: &StripJob, strip_buf: &mut Vec<[f32; 4]>) {
    let strip_pixels = job.strip_rows.min(job.height) * job.width;
    if strip_buf.len() < strip_pixels {
        strip_buf.resize(strip_pixels, [0.0; 4]);
    }
    let ctx = RasterContext {
        width: job.width,
        layers: &job.layers,
        linear: linear_lut(),
        log2_table: log2_lut(),
        fog: job.fog,
    };
    loop {
        let strip = job.next_strip.fetch_add(1, Ordering::Relaxed);
        if strip >= job.strip_count {
            break;
        }
        let bin = &job.bins[strip];
        if bin.is_empty() {
            continue;
        }
        let row_start = strip * job.strip_rows;
        let row_end = (row_start + job.strip_rows).min(job.height);
        let needed = (row_end - row_start) * job.width * PIXEL_BYTES;
        let mut out_guard = job.strip_outputs[strip]
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if out_guard.len() < needed {
            out_guard.resize(needed, 0);
        }
        rasterize_strip(
            strip_buf,
            &mut out_guard[..needed],
            row_start..row_end,
            bin,
            &job.tris,
            &ctx,
        );
    }
}

pub(super) fn run_parallel_strips(
    threads: usize,
    job: StripJob,
    caller_buf: &mut Vec<[f32; 4]>,
) -> StripJob {
    StripPool::global().execute(threads, job, caller_buf)
}
