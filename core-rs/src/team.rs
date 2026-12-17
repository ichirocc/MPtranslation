//! A fixed team of threads for the models' parallel steps (PLaMo and the
//! speech models each have their own team).
//!
//! One PLaMo forward pass has about 80 short parallel steps per generated token.
//! A general thread pool puts its idle workers to sleep between them, and
//! waking them costs more than some steps take. Here the workers spin for a
//! short while between steps (so the next step starts at once), then park
//! until the next pass. Each step's work is cut into chunks that the threads
//! (the caller included) take in turn from a shared counter; which thread
//! computes a chunk never changes its result.
use std::cell::UnsafeCell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long an idle worker keeps polling for the next step before parking.
const SPIN: Duration = Duration::from_millis(2);

type Job = dyn Fn(usize) + Sync;

struct Shared {
    /// The current step (a borrowed closure, valid while `pending > 0`).
    job: UnsafeCell<Option<*const Job>>,
    /// Number of the current step; a change means "new work".
    step: AtomicU64,
    /// Workers that have not finished the current step.
    pending: AtomicUsize,
    /// A worker's step panicked.
    failed: AtomicBool,
    panic: Mutex<Option<Box<dyn std::any::Any + Send>>>,
    stop: AtomicBool,
    sleeping: AtomicUsize,
    lock: Mutex<()>,
    wake: Condvar,
}

// SAFETY: `job` is written only by the caller of `run` while no worker reads
// it (between steps), and read by workers only during the step.
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

pub struct Team {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    /// one step at a time (the team is shared by `&self`)
    busy: Mutex<()>,
}

impl Team {
    /// A team of `n` threads: the caller of `run` plus `n - 1` workers.
    pub fn new(n: usize, name: &str) -> std::io::Result<Team> {
        let shared = Arc::new(Shared {
            job: UnsafeCell::new(None),
            step: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            failed: AtomicBool::new(false),
            panic: Mutex::new(None),
            stop: AtomicBool::new(false),
            sleeping: AtomicUsize::new(0),
            lock: Mutex::new(()),
            wake: Condvar::new(),
        });
        let mut workers = Vec::new();
        for i in 1..n.max(1) {
            let s = shared.clone();
            let h = std::thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || worker(&s, i));
            match h {
                Ok(h) => workers.push(h),
                Err(e) => {
                    let t = Team {
                        shared,
                        workers,
                        busy: Mutex::new(()),
                    };
                    drop(t);
                    return Err(e);
                }
            }
        }
        Ok(Team {
            shared,
            workers,
            busy: Mutex::new(()),
        })
    }

    pub fn threads(&self) -> usize {
        self.workers.len() + 1
    }

    /// Runs `f(i)` once on every thread of the team (i = 0 on the caller) and
    /// returns when all have finished. A panic in any of them is passed on.
    pub fn run(&self, f: &(dyn Fn(usize) + Sync)) {
        let s = &*self.shared;
        if self.workers.is_empty() {
            f(0);
            return;
        }
        let _one = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        s.failed.store(false, Ordering::SeqCst);
        s.panic.lock().unwrap_or_else(|e| e.into_inner()).take();
        // SAFETY: no step is running (pending == 0), so no worker reads `job`.
        // The pointer's lifetime is erased; the guard below keeps `f` alive
        // until every worker has finished with it, even if `f(0)` panics.
        unsafe {
            let p: *const (dyn Fn(usize) + Sync + '_) = f;
            *s.job.get() = Some(std::mem::transmute::<
                *const (dyn Fn(usize) + Sync + '_),
                *const Job,
            >(p));
        }
        s.pending.store(self.workers.len(), Ordering::SeqCst);
        s.step.fetch_add(1, Ordering::SeqCst);
        if s.sleeping.load(Ordering::SeqCst) > 0 {
            let _g = s.lock.lock().unwrap_or_else(|e| e.into_inner());
            s.wake.notify_all();
        }
        struct Wait<'a>(&'a Shared);
        impl Drop for Wait<'_> {
            fn drop(&mut self) {
                while self.0.pending.load(Ordering::Acquire) != 0 {
                    std::hint::spin_loop();
                }
                // SAFETY: all workers are done with the step.
                unsafe { *self.0.job.get() = None };
            }
        }
        let wait = Wait(s);
        f(0);
        drop(wait);
        if s.failed.swap(false, Ordering::SeqCst) {
            let p = s.panic.lock().unwrap_or_else(|e| e.into_inner()).take();
            resume_unwind(p.unwrap_or_else(|| Box::new("model worker panicked")));
        }
    }

    /// Calls `f(c)` for every chunk c in 0..n, spread over the team.
    pub fn for_chunks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        if n == 0 {
            return;
        }
        if n == 1 || self.workers.is_empty() {
            (0..n).for_each(f);
            return;
        }
        let next = AtomicUsize::new(0);
        self.run(&|_| loop {
            let c = next.fetch_add(1, Ordering::Relaxed);
            if c >= n {
                break;
            }
            f(c);
        });
    }
}

fn worker(s: &Shared, i: usize) {
    let mut seen = 0u64;
    loop {
        // wait for a new step: poll for a while, then park
        let t0 = Instant::now();
        let mut polls = 0u32;
        loop {
            if s.stop.load(Ordering::Acquire) {
                return;
            }
            if s.step.load(Ordering::Acquire) != seen {
                break;
            }
            polls = polls.wrapping_add(1);
            if !polls.is_multiple_of(64) || t0.elapsed() < SPIN {
                std::hint::spin_loop();
                continue;
            }
            s.sleeping.fetch_add(1, Ordering::SeqCst);
            let mut g = s.lock.lock().unwrap_or_else(|e| e.into_inner());
            while s.step.load(Ordering::SeqCst) == seen && !s.stop.load(Ordering::SeqCst) {
                g = s.wake.wait(g).unwrap_or_else(|e| e.into_inner());
            }
            drop(g);
            s.sleeping.fetch_sub(1, Ordering::SeqCst);
        }
        seen = s.step.load(Ordering::Acquire);
        // SAFETY: set before `step` changed and kept until `pending` reaches 0.
        let job = unsafe { (*s.job.get()).expect("team step without work") };
        let r = catch_unwind(AssertUnwindSafe(|| unsafe { (*job)(i) }));
        if let Err(p) = r {
            *s.panic.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
            s.failed.store(true, Ordering::SeqCst);
        }
        s.pending.fetch_sub(1, Ordering::Release);
    }
}

impl Drop for Team {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        {
            let _g = self.shared.lock.lock().unwrap_or_else(|e| e.into_inner());
            self.shared.wake.notify_all();
        }
        for h in self.workers.drain(..) {
            let _ = h.join();
        }
    }
}

/// A raw view of a slice whose chunks are written by different threads.
#[derive(Clone, Copy)]
pub struct Parts<T> {
    ptr: *mut T,
    len: usize,
}

// SAFETY: users write disjoint ranges only (see `range`).
unsafe impl<T: Send> Send for Parts<T> {}
unsafe impl<T: Send> Sync for Parts<T> {}

impl<T> Parts<T> {
    pub fn new(v: &mut [T]) -> Parts<T> {
        Parts {
            ptr: v.as_mut_ptr(),
            len: v.len(),
        }
    }

    /// # Safety
    /// No two live results overlap, and the slice outlives them.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn range(&self, start: usize, len: usize) -> &mut [T] {
        assert!(start.checked_add(len).is_some_and(|e| e <= self.len));
        std::slice::from_raw_parts_mut(self.ptr.add(start), len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chunk_once_and_panics_pass_on() {
        let t = Team::new(4, "test").unwrap();
        for n in [0usize, 1, 3, 100, 1000] {
            let hits: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
            t.for_chunks(n, &|c| {
                hits[c].fetch_add(1, Ordering::Relaxed);
            });
            assert!(hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
        }
        // after an idle pause the workers are parked; they still come back
        std::thread::sleep(Duration::from_millis(20));
        let sum = AtomicUsize::new(0);
        t.for_chunks(64, &|c| {
            sum.fetch_add(c, Ordering::Relaxed);
        });
        assert_eq!(sum.load(Ordering::Relaxed), 64 * 63 / 2);
        let r = catch_unwind(AssertUnwindSafe(|| {
            t.for_chunks(64, &|c| {
                if c == 40 {
                    panic!("boom");
                }
            })
        }));
        assert!(r.is_err());
        // the team still works after a panic
        let n = AtomicUsize::new(0);
        t.run(&|_| {
            n.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(n.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn parts_write_disjoint_chunks() {
        let t = Team::new(3, "test").unwrap();
        let mut v = vec![0u32; 1000];
        let p = Parts::new(&mut v);
        t.for_chunks(10, &|c| {
            // SAFETY: chunk c owns elements 100c..100c+100
            let s = unsafe { p.range(c * 100, 100) };
            s.iter_mut().for_each(|x| *x = c as u32);
        });
        assert!(v.iter().enumerate().all(|(i, &x)| x == (i / 100) as u32));
    }
}
