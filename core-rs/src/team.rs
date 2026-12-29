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
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

/// How long an idle worker keeps polling for the next step before parking.
const SPIN: Duration = Duration::from_millis(2);

/// Sharing the cores between teams (the speech team and PLaMo's): each team
/// has as many threads as the machine has cores, and a step uses all of them
/// while no other team is working. While another team works too, a step uses
/// a share (half with two teams), as the fixed split did before. Which thread
/// computes a chunk never changes its result, so neither does the share.
const SLOTS: usize = 8;
/// A team counts as working for this long after its last step ended (the
/// pauses between the steps of one pass are shorter).
const GRACE: Duration = Duration::from_millis(5);
/// Teams that share cores. Per slot: until when (ns since the epoch) the
/// team counts as working, u64::MAX while a step runs, 0 when idle or free.
struct Pool {
    busy: [AtomicU64; SLOTS],
    taken: [AtomicBool; SLOTS],
    /// how much of the cores a team gets while others work too (HEARING_FIRST)
    weight: [AtomicUsize; SLOTS],
}

impl Pool {
    const fn new() -> Pool {
        Pool {
            busy: [const { AtomicU64::new(0) }; SLOTS],
            taken: [const { AtomicBool::new(false) }; SLOTS],
            weight: [const { AtomicUsize::new(1) }; SLOTS],
        }
    }

    fn take_slot(&self) -> Option<usize> {
        (0..SLOTS).find(|&i| {
            self.taken[i]
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        })
    }

    /// Teams other than `me` that are working now, and the sum of their weights.
    fn others_busy(&self, me: Option<usize>) -> (usize, usize) {
        let now = now_ns();
        (0..SLOTS)
            .filter(|&j| Some(j) != me && self.busy[j].load(Ordering::Relaxed) > now)
            .fold((0, 0), |(n, w), j| {
                (n + 1, w + self.weight[j].load(Ordering::Relaxed))
            })
    }
}

/// All teams of the program.
static ALL: Pool = Pool::new();
/// Off: every step uses all of its team's threads (the old fixed split,
/// for the speed check's comparison).
static SHARING: AtomicBool = AtomicBool::new(true);

/// On: while teams share, the cores go by the teams' weights (the hearing 2, the translation 1: the phone app's
/// "hearing first", its pool.rs WEIGHT) instead of evenly. Off until it has been measured on a PC (the speed check
/// prints both).
static HEARING_FIRST: AtomicBool = AtomicBool::new(false);

pub fn set_hearing_first(on: bool) {
    HEARING_FIRST.store(on, Ordering::SeqCst);
}

/// Turns the sharing of cores between teams on or off (speed comparisons).
pub fn set_sharing(on: bool) {
    SHARING.store(on, Ordering::SeqCst);
}

fn now_ns() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

type Job = dyn Fn(usize) + Sync;

struct Shared {
    /// The current step (a borrowed closure, valid while `pending > 0`).
    job: UnsafeCell<Option<*const Job>>,
    /// Number of the current step (high bits; a change means "new work")
    /// and how many threads take part in it (low 8 bits, caller included:
    /// workers 1..n run it).
    state: AtomicU64,
    /// Workers that have not finished the current step.
    pending: AtomicUsize,
    /// A worker's step panicked.
    failed: AtomicBool,
    panic: Mutex<Option<Box<dyn std::any::Any + Send>>>,
    stop: AtomicBool,
    /// per worker (index = worker number): parked, waiting for an unpark
    parked: Vec<AtomicBool>,
}

// SAFETY: `job` is written only by the caller of `run` while no worker reads
// it (between steps), and read by workers only during the step.
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

pub struct Team {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    /// the workers' threads (worker i at index i - 1), to unpark them
    handles: Vec<Thread>,
    /// one step at a time (the team is shared by `&self`); holds the number
    /// of the last step
    busy: Mutex<u64>,
    pool: &'static Pool,
    /// this team's place in the pool (None: all taken, the team then never
    /// makes others share, but still shares with them)
    slot: Option<usize>,
}

impl Team {
    /// A team of `n` threads: the caller of `run` plus `n - 1` workers.
    pub fn new(n: usize, name: &str) -> std::io::Result<Team> {
        Team::in_pool(n, name, &ALL)
    }

    fn in_pool(n: usize, name: &str, pool: &'static Pool) -> std::io::Result<Team> {
        let shared = Arc::new(Shared {
            job: UnsafeCell::new(None),
            state: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            failed: AtomicBool::new(false),
            panic: Mutex::new(None),
            stop: AtomicBool::new(false),
            parked: (0..n.clamp(1, 255))
                .map(|_| AtomicBool::new(false))
                .collect(),
        });
        let mut t = Team {
            shared,
            workers: Vec::new(),
            handles: Vec::new(),
            busy: Mutex::new(0),
            pool,
            slot: pool.take_slot(),
        };
        // a slot may have been another team's before
        t.set_weight(1);
        for i in 1..n.clamp(1, 255) {
            let s = t.shared.clone();
            let h = std::thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || worker(&s, i))?; // on error, dropping `t` stops the others
            t.handles.push(h.thread().clone());
            t.workers.push(h);
        }
        Ok(t)
    }

    pub fn threads(&self) -> usize {
        self.workers.len() + 1
    }

    /// Threads the next step uses: all while no other team works, else a share.
    fn width(&self) -> usize {
        let t = self.threads();
        if t == 1 || !SHARING.load(Ordering::Relaxed) {
            return t;
        }
        let (others, their_weight) = self.pool.others_busy(self.slot);
        if others == 0 {
            return t;
        }
        if !HEARING_FIRST.load(Ordering::Relaxed) {
            return (t / (others + 1)).max(1);
        }
        let mine = self
            .slot
            .map_or(1, |i| self.pool.weight[i].load(Ordering::Relaxed));
        // rounded: 4 threads, 2 against 1 -> 3 and 1
        ((2 * t * mine + mine + their_weight) / (2 * (mine + their_weight))).clamp(1, t)
    }

    /// This team's weight while cores are shared by weight (1 unless set).
    pub fn set_weight(&self, w: usize) {
        if let Some(i) = self.slot {
            self.pool.weight[i].store(w.max(1), Ordering::Relaxed);
        }
    }

    /// Runs `f(i)` once on every thread that takes part in this step (i = 0
    /// on the caller; all threads of the team while no other team works) and
    /// returns when all have finished. A panic in any of them is passed on.
    pub fn run(&self, f: &(dyn Fn(usize) + Sync)) {
        let s = &*self.shared;
        let mut last = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        struct Mark<'a>(Option<&'a AtomicU64>);
        impl Drop for Mark<'_> {
            fn drop(&mut self) {
                if let Some(b) = self.0 {
                    b.store(now_ns() + GRACE.as_nanos() as u64, Ordering::Relaxed);
                }
            }
        }
        let n = self.width();
        let mine = self.slot.map(|i| &self.pool.busy[i]);
        if let Some(b) = mine {
            b.store(u64::MAX, Ordering::Relaxed);
        }
        let _mark = Mark(mine);
        if n == 1 {
            f(0);
            return;
        }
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
        s.pending.store(n - 1, Ordering::SeqCst);
        *last += 1;
        s.state.store((*last << 8) | n as u64, Ordering::SeqCst);
        for w in 1..n {
            if s.parked[w].load(Ordering::SeqCst) {
                self.handles[w - 1].unpark();
            }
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
        // wait for a step this worker takes part in: poll for a while, then
        // park (at once after a step without it: the other team is working)
        let t0 = Instant::now();
        let mut polls = 0u32;
        let mut spin = true;
        let st = loop {
            if s.stop.load(Ordering::Acquire) {
                return;
            }
            let st = s.state.load(Ordering::Acquire);
            if st >> 8 != seen {
                if (st & 0xff) as usize > i {
                    break st;
                }
                seen = st >> 8;
                spin = false;
                continue;
            }
            polls = polls.wrapping_add(1);
            if spin && (!polls.is_multiple_of(64) || t0.elapsed() < SPIN) {
                std::hint::spin_loop();
                continue;
            }
            s.parked[i].store(true, Ordering::SeqCst);
            if s.state.load(Ordering::SeqCst) >> 8 == seen && !s.stop.load(Ordering::SeqCst) {
                std::thread::park();
            }
            s.parked[i].store(false, Ordering::SeqCst);
        };
        seen = st >> 8;
        // SAFETY: set before `state` changed and kept until `pending` reaches 0.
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
        for h in &self.handles {
            h.unpark();
        }
        for h in self.workers.drain(..) {
            let _ = h.join();
        }
        if let Some(i) = self.slot {
            self.pool.busy[i].store(0, Ordering::SeqCst);
            self.pool.taken[i].store(false, Ordering::SeqCst);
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
        // a pool of its own: a team of another test working at the same time takes half the
        // threads, and the last step then ran on 2 instead of 4
        static POOL: Pool = Pool::new();
        let t = Team::in_pool(4, "test", &POOL).unwrap();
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
    fn by_weight_the_hearing_gets_more() {
        static POOL: Pool = Pool::new();
        let a = Team::in_pool(4, "test-wa", &POOL).unwrap();
        let b = Team::in_pool(4, "test-wb", &POOL).unwrap();
        a.set_weight(2);
        std::thread::sleep(GRACE * 2);
        let count = |t: &Team| {
            let n = AtomicUsize::new(0);
            t.run(&|_| {
                n.fetch_add(1, Ordering::Relaxed);
            });
            n.load(Ordering::Relaxed)
        };
        // the switch is the program's; equal weights give 4 threads the same halves, so tests beside this one
        // count as before
        set_hearing_first(true);
        let (wa, wb) = (AtomicUsize::new(0), AtomicUsize::new(0));
        b.run(&|i| {
            if i == 0 {
                wa.store(count(&a), Ordering::Relaxed);
            }
        });
        std::thread::sleep(GRACE * 2);
        a.run(&|i| {
            if i == 0 {
                wb.store(count(&b), Ordering::Relaxed);
            }
        });
        set_hearing_first(false);
        let (wa, wb) = (wa.load(Ordering::Relaxed), wb.load(Ordering::Relaxed));
        assert_eq!((wa, wb), (3, 1));
    }

    #[test]
    fn a_working_team_takes_half() {
        // a pool of their own: other tests' teams run at the same time
        static POOL: Pool = Pool::new();
        let a = Team::in_pool(4, "test-a", &POOL).unwrap();
        let b = Team::in_pool(4, "test-b", &POOL).unwrap();
        // let both teams' last steps age out
        std::thread::sleep(GRACE * 2);
        let count = |t: &Team| {
            let n = AtomicUsize::new(0);
            t.run(&|_| {
                n.fetch_add(1, Ordering::Relaxed);
            });
            n.load(Ordering::Relaxed)
        };
        assert_eq!(count(&a), 4);
        // while a step of b runs, a step of a uses half the threads
        let inner = AtomicUsize::new(0);
        b.run(&|i| {
            if i == 0 {
                inner.store(count(&a), Ordering::Relaxed);
            }
        });
        assert_eq!(inner.load(Ordering::Relaxed), 2);
        // shortly after, b still counts as working: its mark lies GRACE after the end of its step. The
        // mark is looked at and then moved, not raced against: a slow machine (Miri) needs more than
        // GRACE to begin the next step
        let mark = &POOL.busy[b.slot.unwrap()];
        let begun = now_ns();
        b.run(&|_| {});
        let (grace, until) = (GRACE.as_nanos() as u64, mark.load(Ordering::Relaxed));
        assert!((begun + grace..=now_ns() + grace).contains(&until));
        mark.store(now_ns() + 3_600_000_000_000, Ordering::Relaxed);
        assert_eq!(count(&a), 2);
        mark.store(until, Ordering::Relaxed);
        std::thread::sleep(GRACE * 2);
        assert_eq!(count(&a), 4);
        // chunks are all done whatever the share
        let sum = AtomicUsize::new(0);
        b.run(&|i| {
            if i == 0 {
                a.for_chunks(1000, &|c| {
                    sum.fetch_add(c, Ordering::Relaxed);
                });
            }
        });
        assert_eq!(sum.load(Ordering::Relaxed), 1000 * 999 / 2);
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
