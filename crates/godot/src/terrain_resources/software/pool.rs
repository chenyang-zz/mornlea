use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

struct ActiveJob<W: Send + Sync + 'static> {
    epoch: u64,
    work: Arc<W>,
    strip_count: usize,
    next_strip: AtomicUsize,
    aborted: AtomicBool,
}

struct PoolShared<W: Send + Sync + 'static> {
    epoch: u64,
    shutdown: bool,
    active: Option<Arc<ActiveJob<W>>>,
    finished: usize,
    worker_count: usize,
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn wait_unpoisoned<'a, T>(cv: &Condvar, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    cv.wait(guard).unwrap_or_else(|err| err.into_inner())
}

pub(super) struct StripPool<W: Send + Sync + 'static> {
    shared: Arc<(Mutex<PoolShared<W>>, Condvar, Condvar)>,
    handles: Vec<JoinHandle<()>>,
}

impl<W: Send + Sync + 'static> StripPool<W> {
    pub(super) fn new<F>(workers: usize, runner: F) -> Self
    where
        F: Fn(&W, usize) + Send + Sync + 'static,
    {
        let worker_count = workers.clamp(1, 4);
        let bg_count = worker_count.saturating_sub(1);
        let shared = Arc::new((
            Mutex::new(PoolShared {
                epoch: 0,
                shutdown: false,
                active: None,
                finished: 0,
                worker_count: bg_count,
            }),
            Condvar::new(),
            Condvar::new(),
        ));
        let runner = Arc::new(runner);
        let mut handles = Vec::with_capacity(bg_count);
        for _ in 0..bg_count {
            let shared = Arc::clone(&shared);
            let runner = Arc::clone(&runner);
            handles.push(thread::spawn(move || {
                worker_loop(&shared, &*runner);
            }));
        }
        Self { shared, handles }
    }

    pub(super) fn run<F>(&self, work: W, strip_count: usize, mut run_local: F) -> Option<W>
    where
        F: FnMut(&W, usize),
    {
        let (lock, work_cv, done_cv) = &*self.shared;
        let bg_count = self.handles.len();
        if bg_count == 0 || strip_count <= 1 {
            for strip in 0..strip_count {
                if catch_unwind(AssertUnwindSafe(|| run_local(&work, strip))).is_err() {
                    return None;
                }
            }
            return Some(work);
        }

        let job = Arc::new(ActiveJob {
            epoch: {
                let mut guard = lock_unpoisoned(lock);
                guard.epoch = guard.epoch.wrapping_add(1);
                guard.epoch
            },
            work: Arc::new(work),
            strip_count,
            next_strip: AtomicUsize::new(0),
            aborted: AtomicBool::new(false),
        });
        {
            let mut guard = lock_unpoisoned(lock);
            guard.finished = 0;
            guard.active = Some(Arc::clone(&job));
            work_cv.notify_all();
        }

        loop {
            if job.aborted.load(Ordering::Relaxed) {
                break;
            }
            let strip = job.next_strip.fetch_add(1, Ordering::Relaxed);
            if strip >= strip_count {
                break;
            }
            if catch_unwind(AssertUnwindSafe(|| run_local(&job.work, strip))).is_err() {
                job.aborted.store(true, Ordering::Relaxed);
                break;
            }
        }

        {
            let mut guard = lock_unpoisoned(lock);
            while guard.finished < guard.worker_count {
                guard = wait_unpoisoned(done_cv, guard);
            }
            guard.active = None;
        }
        let inner = Arc::try_unwrap(job).ok()?;
        if inner.aborted.load(Ordering::Relaxed) {
            return None;
        }
        Arc::try_unwrap(inner.work).ok()
    }
}

impl<W: Send + Sync + 'static> Drop for StripPool<W> {
    fn drop(&mut self) {
        let (lock, work_cv, _) = &*self.shared;
        {
            let mut guard = lock_unpoisoned(lock);
            guard.shutdown = true;
            guard.active = None;
            work_cv.notify_all();
        }
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

fn worker_loop<W, F>(shared: &Arc<(Mutex<PoolShared<W>>, Condvar, Condvar)>, runner: &F)
where
    W: Send + Sync + 'static,
    F: Fn(&W, usize) + ?Sized,
{
    let (lock, work_cv, done_cv) = &**shared;
    let mut last_epoch = 0u64;
    loop {
        let job = {
            let mut guard = lock_unpoisoned(lock);
            loop {
                if guard.shutdown {
                    return;
                }
                if let Some(ref active) = guard.active
                    && active.epoch != last_epoch
                {
                    last_epoch = active.epoch;
                    break Arc::clone(active);
                }
                guard = wait_unpoisoned(work_cv, guard);
            }
        };
        loop {
            if job.aborted.load(Ordering::Relaxed) {
                break;
            }
            let strip = job.next_strip.fetch_add(1, Ordering::Relaxed);
            if strip >= job.strip_count {
                break;
            }
            if catch_unwind(AssertUnwindSafe(|| runner(&job.work, strip))).is_err() {
                job.aborted.store(true, Ordering::Relaxed);
                break;
            }
        }
        drop(job);
        let mut guard = lock_unpoisoned(lock);
        guard.finished += 1;
        if guard.finished >= guard.worker_count {
            done_cv.notify_all();
        }
    }
}
